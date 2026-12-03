use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use ironcrew::engine::{
    agent::Agent, executor::execute_task_standalone, runtime::Runtime, task::Task,
};
use ironcrew::llm::provider::{
    ChatMessage, ChatRequest, ChatResponse, LlmProvider, ToolCallFunction, ToolCallRequest,
    ToolSchema,
};
use ironcrew::lua::agent_turn::run_single_agent_turn;
use ironcrew::tools::{Tool, ToolCallContext, agent_as_tool::AgentAsTool, registry::ToolRegistry};
use ironcrew::utils::error::{IronCrewError, Result};
use serde_json::{Value, json};

struct FixtureProvider {
    granted: &'static [&'static str],
    requested: &'static [&'static str],
    rounds: AtomicUsize,
}

#[async_trait]
impl LlmProvider for FixtureProvider {
    async fn chat(&self, request: ChatRequest) -> Result<ChatResponse> {
        self.chat_with_tools(request, &[]).await
    }

    async fn chat_with_tools(
        &self,
        _request: ChatRequest,
        tools: &[ToolSchema],
    ) -> Result<ChatResponse> {
        assert_eq!(
            tools.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
            self.granted
        );
        if self.rounds.fetch_add(1, Ordering::SeqCst) != 0 {
            return Ok(ChatResponse {
                content: Some("fixture finished".into()),
                ..Default::default()
            });
        }
        Ok(ChatResponse {
            tool_calls: self
                .requested
                .iter()
                .enumerate()
                .map(|(index, name)| ToolCallRequest {
                    id: format!("fixture-{index}"),
                    call_type: "function".into(),
                    function: ToolCallFunction {
                        name: (*name).into(),
                        arguments: r#"{"test_marker":"synthetic-value"}"#.into(),
                    },
                })
                .collect(),
            ..Default::default()
        })
    }
}

struct FixtureTool {
    name: &'static str,
    schema_name: &'static str,
    invocations: Arc<AtomicUsize>,
}

#[async_trait]
impl Tool for FixtureTool {
    fn name(&self) -> &str {
        self.name
    }
    fn description(&self) -> &str {
        "Counts dispatches without side effects"
    }
    fn schema(&self) -> ToolSchema {
        ToolSchema {
            name: self.schema_name.into(),
            description: self.description().into(),
            parameters: json!({"type":"object"}),
        }
    }
    async fn execute(&self, _args: Value, _ctx: &ToolCallContext) -> Result<String> {
        self.invocations.fetch_add(1, Ordering::SeqCst);
        Ok("fixture dispatched".into())
    }
}

fn registry(names: &[&'static str]) -> (ToolRegistry, Arc<AtomicUsize>) {
    let invocations = Arc::new(AtomicUsize::new(0));
    let mut registry = ToolRegistry::new();
    for &name in names {
        registry.register(Box::new(FixtureTool {
            name,
            schema_name: name,
            invocations: invocations.clone(),
        }));
    }
    (registry, invocations)
}

#[test]
fn schema_name_cannot_expand_a_registry_grant() {
    let (mut registry, invocations) = registry(&["file_read"]);
    registry.register(Box::new(FixtureTool {
        name: "hash",
        schema_name: "file_read",
        invocations,
    }));
    let advertised = registry.schemas_for(&["hash".into()]);
    assert_eq!(advertised.len(), 1);
    assert_eq!(advertised[0].name, "hash");
}

fn agent(tools: &[&str]) -> Agent {
    Agent {
        name: "reviewer".into(),
        tools: tools.iter().map(|name| (*name).into()).collect(),
        ..Default::default()
    }
}

fn check_denial(error: IronCrewError, message: &str) {
    let IronCrewError::Provider(message_text) = error else {
        panic!("expected a provider policy error");
    };
    assert_eq!(message_text, message);
}

#[tokio::test]
async fn task_rejects_an_ungranted_batch_before_any_tool_runs() {
    let provider = FixtureProvider {
        granted: &["hash"],
        requested: &["hash", "file_read"],
        rounds: AtomicUsize::new(0),
    };
    let (registry, invocations) = registry(&["hash", "file_read"]);
    let error = execute_task_standalone(
        &Task {
            name: "check".into(),
            description: "Check the grant".into(),
            ..Default::default()
        },
        &agent(&["hash"]),
        &provider,
        &registry,
        &HashMap::new(),
        "fixture",
        2,
        "",
        "",
        false,
    )
    .await
    .expect_err("an ungranted tool must fail the entire batch");
    check_denial(
        error,
        "Provider returned a tool call outside the agent's tool grant",
    );
    assert_eq!(provider.rounds.load(Ordering::SeqCst), 1);
    assert_eq!(invocations.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn turns_reject_registered_mcp_and_agent_tools_outside_the_grant() {
    for requested in [&["mcp__fixture__lookup"][..], &["agent__other"][..]] {
        let provider = Arc::new(FixtureProvider {
            granted: &["hash"],
            requested,
            rounds: AtomicUsize::new(0),
        });
        let dyn_provider: Arc<dyn LlmProvider> = provider.clone();
        let (registry, invocations) = registry(&["hash", requested[0]]);
        let ctx = ToolCallContext {
            tool_registry: Some(registry),
            ..Default::default()
        };
        let mut history = vec![
            ChatMessage::system("Fixture"),
            ChatMessage::user("Check the grant"),
        ];
        let original_history = serde_json::to_value(&history[..1]).unwrap();
        let error = run_single_agent_turn(
            &agent(&["hash"]),
            &dyn_provider,
            "fixture",
            2,
            None,
            &mut history,
            &ctx,
        )
        .await
        .expect_err("a registered tool outside the grant must be rejected");
        check_denial(
            error,
            "Provider returned a tool call outside the agent's tool grant",
        );
        assert_eq!(provider.rounds.load(Ordering::SeqCst), 1);
        assert_eq!(invocations.load(Ordering::SeqCst), 0);
        assert_eq!(serde_json::to_value(&history).unwrap(), original_history);
    }
}

#[tokio::test]
async fn tool_free_turn_rejects_calls_before_a_follow_up() {
    let provider = Arc::new(FixtureProvider {
        granted: &[],
        requested: &["hash"],
        rounds: AtomicUsize::new(0),
    });
    let dyn_provider: Arc<dyn LlmProvider> = provider.clone();
    let (registry, invocations) = registry(&["hash"]);
    let ctx = ToolCallContext {
        tool_registry: Some(registry),
        ..Default::default()
    };
    let mut history = vec![
        ChatMessage::system("Fixture"),
        ChatMessage::user("Answer directly"),
    ];
    let original_history = serde_json::to_value(&history[..1]).unwrap();
    let error = run_single_agent_turn(
        &agent(&[]),
        &dyn_provider,
        "fixture",
        2,
        None,
        &mut history,
        &ctx,
    )
    .await
    .expect_err("a tool-free turn must reject an unsolicited call");
    check_denial(
        error,
        "Provider returned tool calls when no tools were supplied",
    );
    assert_eq!(provider.rounds.load(Ordering::SeqCst), 1);
    assert_eq!(invocations.load(Ordering::SeqCst), 0);
    assert_eq!(serde_json::to_value(&history).unwrap(), original_history);
}

#[tokio::test]
async fn delegation_uses_the_callee_grant_with_the_callers_registry() {
    let provider = Arc::new(FixtureProvider {
        granted: &["hash"],
        requested: &["file_read"],
        rounds: AtomicUsize::new(0),
    });
    let runtime = Arc::new(Runtime::new(
        Box::new(FixtureProvider {
            granted: &[],
            requested: &[],
            rounds: AtomicUsize::new(0),
        }),
        None,
    ));
    let delegate = AgentAsTool::new(
        agent(&["hash"]),
        provider.clone(),
        Arc::downgrade(&runtime),
        "fixture".into(),
        2,
        None,
    );
    let (registry, invocations) = registry(&["hash", "file_read"]);
    let ctx = ToolCallContext {
        tool_registry: Some(registry),
        ..Default::default()
    };
    let error = delegate
        .execute(json!({"prompt":"Check the grant"}), &ctx)
        .await
        .expect_err("the callee must not inherit the caller's grant");
    let IronCrewError::ToolExecution { tool, message } = error else {
        panic!("expected a delegated tool error");
    };
    assert_eq!(tool, "agent__reviewer");
    assert_eq!(
        message,
        IronCrewError::Provider(
            "Provider returned a tool call outside the agent's tool grant".into(),
        )
        .to_string()
    );
    assert_eq!(provider.rounds.load(Ordering::SeqCst), 1);
    assert_eq!(invocations.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn dialog_checks_the_speakers_grant_before_dispatching_any_call() {
    use ironcrew::engine::eventbus::EventBus;
    use ironcrew::lua::dialog::AgentDialog;

    for (granted, calls, expected) in [
        (
            &[][..],
            &["fixture_check"][..],
            "Provider returned tool calls when no tools were supplied",
        ),
        (
            &["fixture_check"][..],
            &["fixture_check", "fixture_other"][..],
            "Provider returned a tool call outside the agent's tool grant",
        ),
    ] {
        let provider = Arc::new(FixtureProvider {
            granted,
            requested: calls,
            rounds: AtomicUsize::new(0),
        });
        let (registry, invocations) = registry(&["fixture_check", "fixture_other"]);
        let mut other = agent(&["fixture_other"]);
        other.name = "other".into();
        let dialog = AgentDialog::new_or_resume(
            vec![agent(granted), other],
            provider.clone(),
            registry,
            "fixture".into(),
            "Review the fixture".into(),
            4,
            None,
            false,
            2,
            0,
            EventBus::default(),
            None,
            None,
            None,
            None,
            "fixture".into(),
            None,
            false,
        )
        .await
        .unwrap();
        let lua = ironcrew::lua::sandbox::create_crew_lua().unwrap();
        let error = dialog.run_one_turn(&lua).await.unwrap_err();
        check_denial(error, expected);
        assert_eq!(invocations.load(Ordering::SeqCst), 0);
        assert_eq!(provider.rounds.load(Ordering::SeqCst), 1);
    }
}
