use std::sync::Arc;

use async_trait::async_trait;
use ironcrew::engine::agent::Agent;
use ironcrew::engine::crew::{Crew, ProviderConfig, run_crew};
use ironcrew::engine::memory::MemoryStore;
use ironcrew::engine::task::Task;
use ironcrew::llm::provider::{ChatRequest, ChatResponse, LlmProvider, ToolSchema};
use ironcrew::tools::registry::ToolRegistry;
use ironcrew::utils::error::Result;

struct ConditionProvider<'a>(&'a str);

#[async_trait]
impl LlmProvider for ConditionProvider<'_> {
    async fn chat(&self, request: ChatRequest) -> Result<ChatResponse> {
        let condition_passed = request
            .messages
            .iter()
            .filter_map(|message| message.content.as_deref())
            .any(|content| content.contains("DEPENDENT-TASK"));
        let output = if condition_passed {
            "dependent ran"
        } else {
            self.0
        };
        Ok(ChatResponse {
            content: Some(output.into()),
            ..Default::default()
        })
    }

    async fn chat_with_tools(
        &self,
        request: ChatRequest,
        _tools: &[ToolSchema],
    ) -> Result<ChatResponse> {
        self.chat(request).await
    }
}

async fn passes_condition(output: &'static str, condition: &str) -> bool {
    let mut crew = Crew::new(
        "Evaluate dependent gates".into(),
        ProviderConfig {
            provider: "openai".into(),
            model: "test-model".into(),
            base_url: None,
            api_key: None,
        },
        MemoryStore::ephemeral(),
    );
    crew.add_agent(Agent {
        name: "fixture-agent".into(),
        goal: "Complete the fixture task".into(),
        ..Default::default()
    })
    .unwrap();
    crew.add_task(Task {
        name: "review".into(),
        description: "Produce the review".into(),
        agent: Some("fixture-agent".into()),
        ..Default::default()
    })
    .unwrap();
    crew.add_task(Task {
        name: "dependent".into(),
        description: "DEPENDENT-TASK".into(),
        depends_on: vec!["review".into()],
        condition: Some(condition.into()),
        agent: Some("fixture-agent".into()),
        ..Default::default()
    })
    .unwrap();

    let results = run_crew(
        &crew,
        Arc::new(ConditionProvider(output)),
        &ToolRegistry::new(),
    )
    .await
    .unwrap();
    let review = results
        .iter()
        .find(|result| result.task == "review")
        .unwrap();
    assert!(review.success);
    assert_eq!(review.output, output);
    let dependent = results
        .iter()
        .find(|result| result.task == "dependent")
        .unwrap();
    assert!(dependent.success);
    dependent.output == "dependent ran"
}

#[tokio::test]
async fn condition_reads_source_output_as_data() {
    assert!(passes_condition("approved", "results.review.output == 'approved'").await);
    for output in [
        "reviewer's note",
        "pending\nsecond line",
        "pending -- comment",
    ] {
        assert!(!passes_condition(output, "results.review.output == 'approved'").await);
        assert!(passes_condition(output, "results.review.output ~= 'approved'").await);
    }
}

#[tokio::test]
async fn legacy_placeholder_in_condition_is_never_substituted() {
    assert!(!passes_condition("approved", "'${results.review.output}' == 'approved'").await);
}

#[tokio::test]
async fn condition_uses_engine_fields_and_a_separate_parsed_object() {
    assert!(
        passes_condition(
            r#"{"success":false,"agent":"fixture-data","output":"nested","json":"ordinary key","tag":"ready"}"#,
            "results.review.success and results.review.agent == 'fixture-agent' and results.review.output ~= 'nested' \
              and results.review.tag == 'ready' and results.review.json.success == false \
              and results.review.json.agent == 'fixture-data' and results.review.json.output == 'nested' \
              and results.review.json.json == 'ordinary key'",
        )
        .await
    );
}

#[test]
fn condition_success_field_retains_a_failed_engine_result() {
    use ironcrew::engine::condition::evaluate_condition;
    use ironcrew::engine::task::TaskResult;
    use std::collections::HashMap;

    let output = r#"{"success":true,"agent":"fixture-data","output":"nested"}"#;
    let results = HashMap::from([(
        "review".into(),
        TaskResult {
            task: "review".into(),
            agent: "fixture-agent".into(),
            output: output.into(),
            success: false,
            duration_ms: 0,
            usage: Default::default(),
            reasoning: None,
        },
    )]);
    for condition in [
        "results.review.success == false",
        "results.review.agent == 'fixture-agent'",
        "results.review.output ~= 'nested'",
        "results.review.json.success == true",
    ] {
        assert!(evaluate_condition(condition, &results), "{condition}");
    }
}
