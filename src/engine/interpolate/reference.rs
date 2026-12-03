use crate::engine::task::TaskResult;
use crate::usage::UsageCoverage;

use super::BoundedInterpolation;

pub(super) struct Reference<'a> {
    pub task: &'a str,
    pub field: Field,
}

pub(super) enum Field {
    Task,
    Agent,
    Output,
    Success,
    Duration,
    Reasoning,
    InputTokens,
    OutputTokens,
    TotalTokens,
    Coverage,
}

impl<'a> Reference<'a> {
    /// Returns None for unrelated namespaces and Err for unknown result paths.
    pub fn parse(expression: &'a str) -> Option<Result<Self, &'static str>> {
        let path = expression.trim().strip_prefix("results.")?;
        let Some((task, name)) = path.split_once('.') else {
            return Some(Err("malformed result reference"));
        };
        let field = match name {
            "task" => Field::Task,
            "agent" => Field::Agent,
            "output" => Field::Output,
            "success" => Field::Success,
            "duration_ms" => Field::Duration,
            "reasoning" => Field::Reasoning,
            "usage.settled.prompt_tokens.known" => Field::InputTokens,
            "usage.settled.completion_tokens.known" => Field::OutputTokens,
            "usage.settled.total_tokens.known" => Field::TotalTokens,
            "usage.coverage" => Field::Coverage,
            _ => return Some(Err("unknown result field")),
        };
        Some(Ok(Self { task, field }))
    }
}

impl Field {
    pub fn append(self, value: &TaskResult, out: &mut BoundedInterpolation) {
        let settled = &value.usage.settled;
        match self {
            Self::InputTokens => append_count(settled.prompt_tokens(), out),
            Self::OutputTokens => append_count(settled.completion_tokens(), out),
            Self::TotalTokens => append_count(settled.total_tokens(), out),
            Self::Task => out.push(&value.task),
            Self::Agent => out.push(&value.agent),
            Self::Output => out.push(&value.output),
            Self::Success => out.push(if value.success { "true" } else { "false" }),
            Self::Duration => out.push(&value.duration_ms.to_string()),
            Self::Reasoning => out.push(value.reasoning.as_deref().unwrap_or_default()),
            Self::Coverage => out.push(match value.usage.coverage {
                UsageCoverage::Complete => "complete",
                UsageCoverage::Partial => "partial",
                UsageCoverage::Unavailable => "unavailable",
            }),
        }
    }
}

fn append_count(count: &crate::usage::CountTotal, out: &mut BoundedInterpolation) {
    match count.known() {
        Some(value) => out.push(&value.to_string()),
        None => out.push("null"),
    }
}
