use serde::Serialize;

use crate::engine::task::TaskResult;
use crate::usage::UsageSnapshot;

use super::CrewEvent;

#[derive(Debug, Clone, Serialize)]
pub struct TaskRecovery {
    pub handler: String,
    pub original_error: String,
}

impl CrewEvent {
    pub(crate) fn task_terminal(
        result: &TaskResult,
        usage: UsageSnapshot,
        recovery: Option<TaskRecovery>,
    ) -> Self {
        if result.success {
            Self::TaskCompleted {
                task: result.task.clone(),
                agent: result.agent.clone(),
                duration_ms: result.duration_ms,
                success: true,
                output: result.output.clone(),
                usage,
                recovery,
            }
        } else {
            Self::TaskFailed {
                task: result.task.clone(),
                agent: result.agent.clone(),
                duration_ms: result.duration_ms,
                error: result.output.clone(),
                usage,
            }
        }
    }
}
