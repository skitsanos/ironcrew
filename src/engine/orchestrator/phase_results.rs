use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::engine::crew::Crew;
use crate::engine::eventbus::{CrewEvent, TaskRecovery};
use crate::engine::task::TaskResult;
use crate::engine::task_runner::handle_task_error;
use crate::llm::provider::LlmProvider;
use crate::tools::registry::ToolRegistry;
use crate::utils::error::Result;

use super::RetainedResultBudget;

/// The result type from each concurrent task future.
/// Fields: task_name, agent_name, output_result, duration_ms, usage, reasoning
pub(super) type TaskFutureResult = (
    String,
    String,
    Result<String>,
    u64,
    crate::usage::UsageSnapshot,
    Option<String>,
);

/// Process one completed concurrent task future immediately. Avoid retaining a
/// second phase-sized vector of outputs while all results are already complete.
pub(super) async fn process_phase_result(
    (phase, phase_result): (usize, TaskFutureResult),
    crew: &Crew,
    provider: &Arc<dyn LlmProvider>,
    tool_registry: &ToolRegistry,
    results: &mut HashMap<String, TaskResult>,
    result_budget: &mut RetainedResultBudget,
    failed_tasks: &mut HashSet<String>,
) -> Result<()> {
    let (task_name, agent_name, output, duration_ms, usage, reasoning) = phase_result;
    match output {
        Ok(out) => {
            let result = TaskResult {
                task: task_name.clone(),
                agent: agent_name.clone(),
                output: out,
                success: true,
                duration_ms,
                usage,
                reasoning,
            };
            result_budget.insert(results, task_name.clone(), result)?;
            let retained = results
                .get(&task_name)
                .expect("result was inserted immediately above");
            if let Some(ref reasoning) = retained.reasoning {
                crew.eventbus.emit(CrewEvent::TaskThinking {
                    task: task_name.clone(),
                    agent: agent_name.clone(),
                    content: reasoning.clone(),
                });
            }
            crew.eventbus.emit(CrewEvent::TaskCompleted {
                task: task_name.clone(),
                agent: agent_name,
                duration_ms,
                success: true,
                output: retained.output.clone(),
                usage: retained.usage.clone(),
                recovery: None,
            });
            tracing::info!("Task '{}' completed in {}ms", task_name, duration_ms);
        }
        Err(e) => {
            let error_msg = e.to_string();

            // Check if this task has an on_error handler
            let task_def = crew.tasks.iter().find(|t| t.name == task_name);
            if let Some(task_def) = task_def
                && task_def.on_error.is_some()
                && let Some(handler_result) = handle_task_error(
                    task_def,
                    &agent_name,
                    &error_msg,
                    &crew.tasks,
                    &crew.agents,
                    provider.clone(),
                    tool_registry,
                    results,
                    &crew.memory,
                    &crew
                        .model_router
                        .resolve("task_execution", &crew.provider_config.model),
                    crew.max_tool_rounds,
                    Some((&crew.eventbus, phase)),
                )
                .await
            {
                let recovered = handler_result.success.then(|| TaskResult {
                    task: task_name.clone(),
                    agent: agent_name.clone(),
                    output: format!(
                        "Recovered via '{}': {}",
                        handler_result.task, handler_result.output
                    ),
                    success: true,
                    duration_ms,
                    usage: usage.clone(),
                    reasoning: None,
                });
                if !handler_result.success {
                    failed_tasks.insert(handler_result.task.clone());
                }
                let handler_name = handler_result.task.clone();
                result_budget.insert(results, handler_name.clone(), handler_result)?;
                if let Some(recovered) = recovered {
                    let recovery = TaskRecovery {
                        handler: handler_name,
                        original_error: error_msg,
                    };
                    let event = CrewEvent::task_terminal(
                        &recovered,
                        recovered.usage.clone(),
                        Some(recovery),
                    );
                    result_budget.insert(results, task_name, recovered)?;
                    crew.eventbus.emit(event);
                    return Ok(());
                }
            }

            // Original failure path (no handler or handler failed)
            crew.eventbus.emit(CrewEvent::TaskFailed {
                task: task_name.clone(),
                agent: agent_name.clone(),
                error: error_msg.clone(),
                duration_ms,
                usage: usage.clone(),
            });
            let result = TaskResult {
                task: task_name.clone(),
                agent: agent_name,
                output: error_msg,
                success: false,
                duration_ms,
                usage,
                reasoning: None,
            };
            tracing::error!("Task '{}' failed: {}", task_name, e);
            failed_tasks.insert(task_name.clone());
            result_budget.insert(results, task_name, result)?;
        }
    }

    Ok(())
}
