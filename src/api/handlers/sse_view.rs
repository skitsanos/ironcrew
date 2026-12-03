use crate::engine::eventbus::CrewEvent;

/// Truncate a string at the nearest UTF-8 char boundary at or below `max` bytes.
/// Returns a slice that is never in the middle of a multi-byte codepoint.
pub(super) fn truncate_utf8(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut boundary = max;
    while boundary > 0 && !s.is_char_boundary(boundary) {
        boundary -= 1;
    }
    &s[..boundary]
}

/// Optionally truncate output fields in SSE events.
/// Works with Arc<CrewEvent> — returns a new owned event only when truncation is needed.
pub(super) fn maybe_truncate_event(
    event: &CrewEvent,
    max_chars: Option<usize>,
) -> Option<CrewEvent> {
    let max = max_chars?;
    match event {
        CrewEvent::TaskCompleted {
            task,
            agent,
            duration_ms,
            success,
            output,
            usage,
            recovery,
        } if output.len() > max => Some(CrewEvent::TaskCompleted {
            task: task.clone(),
            agent: agent.clone(),
            duration_ms: *duration_ms,
            success: *success,
            output: format!(
                "{}... [truncated, {} total bytes]",
                truncate_utf8(output, max),
                output.len()
            ),
            usage: usage.clone(),
            recovery: recovery.clone(),
        }),
        CrewEvent::CollaborationTurn {
            task,
            agent,
            turn,
            content,
        } if content.len() > max => Some(CrewEvent::CollaborationTurn {
            task: task.clone(),
            agent: agent.clone(),
            turn: *turn,
            content: format!(
                "{}... [truncated, {} total bytes]",
                truncate_utf8(content, max),
                content.len()
            ),
        }),
        _ => None,
    }
}
