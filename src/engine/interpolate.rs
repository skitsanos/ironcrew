use std::collections::HashMap;

use crate::engine::eventbus::{CrewEvent, EventBus};
use crate::engine::task::{Task, TaskResult};
use crate::utils::error::{IronCrewError, Result};

mod parts;
mod reference;
use parts::{Part, parts};
use reference::Reference;

const DEFAULT_MAX_PROMPT_CHARS: usize = 100 * 1024;
const HARD_MAX_PROMPT_CHARS: usize = 4 * 1024 * 1024;

pub fn prompt_char_limit() -> usize {
    std::env::var("IRONCREW_MAX_PROMPT_CHARS")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|value| *value > 0)
        .map(|value| value.min(HARD_MAX_PROMPT_CHARS))
        .unwrap_or(DEFAULT_MAX_PROMPT_CHARS)
}

struct BoundedInterpolation {
    output: String,
    max_chars: usize,
    chars: usize,
    truncated: bool,
}

impl BoundedInterpolation {
    fn new(max_chars: usize, template_bytes: usize) -> Self {
        Self {
            output: String::with_capacity(template_bytes.min(max_chars).min(16 * 1024)),
            max_chars,
            chars: 0,
            truncated: false,
        }
    }

    fn push(&mut self, value: &str) {
        if value.is_empty() {
            return;
        }
        if self.chars >= self.max_chars {
            self.truncated = true;
            return;
        }
        let remaining = self.max_chars - self.chars;
        let mut included = 0usize;
        let mut boundary = value.len();
        for (byte_index, _) in value.char_indices() {
            if included == remaining {
                boundary = byte_index;
                self.truncated = true;
                break;
            }
            included += 1;
        }
        self.output.push_str(&value[..boundary]);
        self.chars += included.min(remaining);
    }

    fn finish(self) -> (String, bool) {
        (self.output, self.truncated)
    }
}

/// Interpolate task results and allowlisted environment variables.
#[allow(dead_code)] // Standalone Rust embedders do not have a run event bus.
pub fn interpolate(template: &str, results: &HashMap<String, TaskResult>) -> String {
    interpolate_bounded(template, results, prompt_char_limit()).0
}

/// Expand into a character-bounded buffer without cloning retained outputs.
pub fn interpolate_bounded(
    template: &str,
    results: &HashMap<String, TaskResult>,
    max_chars: usize,
) -> (String, bool) {
    expand(template, results, max_chars, None, || {
        tracing::warn!("Unresolved task result interpolation");
    })
}

pub(crate) fn interpolate_for_task(
    template: &str,
    results: &HashMap<String, TaskResult>,
    max_chars: usize,
    task: &str,
    eventbus: Option<&EventBus>,
) -> (String, bool) {
    interpolate_with_binding(template, results, max_chars, task, eventbus, None)
}

/// Only the original description is parsed. The binding is appended directly
/// to the bounded output, like a result field, even when it contains braces.
pub(super) fn interpolate_with_binding(
    template: &str,
    results: &HashMap<String, TaskResult>,
    max_chars: usize,
    task: &str,
    eventbus: Option<&EventBus>,
    binding: Option<(&str, &str)>,
) -> (String, bool) {
    expand(template, results, max_chars, binding, || {
        tracing::warn!(task, "Unresolved task result interpolation");
        if let Some(bus) = eventbus {
            bus.emit(CrewEvent::Log {
                level: "warn".into(),
                message: format!("Task '{task}' has an unresolved result reference"),
            });
        }
    })
}

fn expand(
    template: &str,
    results: &HashMap<String, TaskResult>,
    max_chars: usize,
    binding: Option<(&str, &str)>,
    report_unresolved: impl FnOnce(),
) -> (String, bool) {
    let mut output = BoundedInterpolation::new(max_chars, template.len());
    let mut unresolved = false;
    for part in parts(template) {
        match part {
            Part::Literal(text) => output.push(text),
            Part::Expression(expression) => {
                if let Some((name, value)) = binding
                    && expression == name
                {
                    output.push(value);
                    continue;
                }
                let expression = expression.trim();
                if let Some(reference) = Reference::parse(expression) {
                    if let Ok(reference) = reference
                        && let Some(result) = results.get(reference.task)
                    {
                        reference.field.append(result, &mut output);
                    } else {
                        unresolved = true;
                    }
                } else if let Some(var_name) = expression.strip_prefix("env.")
                    && !var_name.contains('.')
                    && let Some(value) = crate::utils::env::read_for_prompt(var_name)
                {
                    output.push(&value);
                }
            }
        }
    }
    if unresolved {
        report_unresolved();
    }
    output.finish()
}

pub(crate) fn validate_task_references(task: &Task) -> Result<()> {
    for template in [
        Some(task.description.as_str()),
        task.expected_output.as_deref(),
        task.context.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        for part in parts(template) {
            let Part::Expression(expression) = part else {
                continue;
            };
            let Some(reference) = Reference::parse(expression) else {
                continue;
            };
            let reference = reference.map_err(|reason| {
                IronCrewError::Validation(format!("Task '{}' has an {reason}", task.name))
            })?;
            if !task.depends_on.iter().any(|name| name == reference.task) {
                return Err(IronCrewError::Validation(format!(
                    "Task '{}' must list each result reference in depends_on",
                    task.name
                )));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod bounded_tests {
    use super::*;

    #[test]
    fn loop_binding_obeys_the_character_limit_without_recursive_expansion() {
        let template = "${topic}".repeat(10_000);
        let value = "🦀${topic}";
        let (text, truncated) = interpolate_with_binding(
            &template,
            &HashMap::new(),
            10,
            "test",
            None,
            Some(("topic", value)),
        );
        assert!(truncated);
        assert_eq!(text, "🦀${topic}🦀");
    }

    #[test]
    fn repeated_large_result_never_exceeds_expansion_budget() {
        let mut results = HashMap::new();
        results.insert(
            "large".into(),
            TaskResult {
                task: "large".into(),
                agent: "agent".into(),
                output: "é".repeat(1024 * 1024),
                success: true,
                duration_ms: 1,
                usage: Default::default(),
                reasoning: None,
            },
        );
        let template = "${results.large.output}".repeat(10_000);
        let (expanded, truncated) = interpolate_bounded(&template, &results, 4096);
        assert!(truncated);
        assert_eq!(expanded.chars().count(), 4096);
        assert_eq!(expanded.len(), 8192);
    }
}
