use std::collections::HashMap;

use ironcrew::engine::interpolate::{interpolate, interpolate_bounded};
use ironcrew::engine::task::{Task, TaskResult, validate_dependency_graph};
use ironcrew::usage::{UsageCounts, UsageReceipt, UsageSnapshot};

#[test]
fn documented_fields_interpolate_from_checked_results() {
    let usage = UsageSnapshot::from_receipt(UsageReceipt::from_counts(
        UsageCounts {
            prompt_tokens: Some(12),
            completion_tokens: Some(6),
            total_tokens: Some(18),
            ..Default::default()
        },
        true,
    ));
    let results = HashMap::from([(
        "review".into(),
        TaskResult {
            task: "review".into(),
            agent: "fixture-agent".into(),
            output: "ready".into(),
            success: true,
            duration_ms: 21,
            usage,
            reasoning: Some("two checks passed".into()),
        },
    )]);
    for (field, expected) in [
        ("output", "ready"),
        ("success", "true"),
        ("agent", "fixture-agent"),
        ("duration_ms", "21"),
        ("task", "review"),
        ("reasoning", "two checks passed"),
        ("usage.settled.prompt_tokens.known", "12"),
        ("usage.settled.completion_tokens.known", "6"),
        ("usage.settled.total_tokens.known", "18"),
        ("usage.coverage", "complete"),
    ] {
        let template = format!("${{results.review.{field}}}");
        assert_eq!(interpolate(&template, &results), expected, "{field}");
    }
    assert_eq!(
        interpolate_bounded("${results.review.reasoning}", &results, 3),
        ("two".into(), true)
    );
}

#[test]
fn validation_rejects_unknown_fields_and_undeclared_dependencies() {
    let source = Task {
        name: "source".into(),
        description: "Produce evidence".into(),
        ..Default::default()
    };
    let mut dependent = Task {
        name: "dependent".into(),
        description: "Summarize".into(),
        context: Some("${results.source.missing}".into()),
        depends_on: vec!["source".into()],
        ..Default::default()
    };
    let error = validate_dependency_graph(&[source.clone(), dependent.clone()]).unwrap_err();
    assert!(
        error.to_string().contains("unknown result field"),
        "{error}"
    );

    dependent.context = None;
    dependent.expected_output = Some("${results.source.output}".into());
    dependent.depends_on.clear();
    let error = validate_dependency_graph(&[source.clone(), dependent.clone()]).unwrap_err();
    assert!(error.to_string().contains("depends_on"), "{error}");

    dependent.depends_on.push("source".into());
    assert!(validate_dependency_graph(&[source, dependent]).is_ok());
}
