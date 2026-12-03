use super::{CrewEvent, TRUNCATION_MARKER, estimate_event_size};

fn truncate_event_field(value: &mut String, max_bytes: usize) {
    if value.len() <= max_bytes {
        return;
    }
    let marker_bytes = TRUNCATION_MARKER.len().min(max_bytes);
    let mut boundary = max_bytes.saturating_sub(marker_bytes);
    while boundary > 0 && !value.is_char_boundary(boundary) {
        boundary -= 1;
    }
    value.truncate(boundary);
    value.push_str(&TRUNCATION_MARKER[..marker_bytes]);
    value.shrink_to_fit();
}

/// Bound the live event as well as replay retention. If truncating the event's
/// payload fields cannot bring it below the cap (for example, thousands of
/// oversized labels), replace it with a small warning event.
pub(super) fn bound_event(mut event: CrewEvent, max_bytes: usize) -> CrewEvent {
    if estimate_event_size(&event) <= max_bytes {
        return event;
    }

    let field_budget = (max_bytes / 3).max(1);
    match &mut event {
        CrewEvent::CrewStarted { goal, .. } => truncate_event_field(goal, field_budget),
        CrewEvent::TaskCompleted {
            output, recovery, ..
        } => {
            truncate_event_field(output, field_budget);
            if let Some(recovery) = recovery {
                truncate_event_field(&mut recovery.original_error, field_budget);
            }
        }
        CrewEvent::TaskFailed { error, .. }
        | CrewEvent::TaskRetry { error, .. }
        | CrewEvent::TaskThinking { content: error, .. }
        | CrewEvent::CollaborationTurn { content: error, .. }
        | CrewEvent::ConversationThinking { content: error, .. }
        | CrewEvent::DialogTurn { content: error, .. }
        | CrewEvent::DialogThinking { content: error, .. }
        | CrewEvent::Log { message: error, .. } => truncate_event_field(error, field_budget),
        CrewEvent::TaskSkipped { reason, .. } => truncate_event_field(reason, field_budget),
        CrewEvent::AgentToolStarted { prompt, .. } => truncate_event_field(prompt, field_budget),
        CrewEvent::ConversationTurn {
            user_message,
            assistant_message,
            ..
        } => {
            truncate_event_field(user_message, field_budget);
            truncate_event_field(assistant_message, field_budget);
        }
        CrewEvent::DialogCompleted { stop_reason, .. } => {
            if let Some(reason) = stop_reason {
                truncate_event_field(reason, field_budget);
            }
        }
        CrewEvent::HumanInputRequested {
            prompt, choices, ..
        } => {
            truncate_event_field(prompt, field_budget);
            let per_choice_budget = field_budget / choices.len().max(1);
            for choice in choices.iter_mut() {
                truncate_event_field(choice, per_choice_budget);
            }
        }
        CrewEvent::PhaseStart { .. }
        | CrewEvent::TaskAssigned { .. }
        | CrewEvent::ToolCall { .. }
        | CrewEvent::ToolResult { .. }
        | CrewEvent::AgentToolCompleted { .. }
        | CrewEvent::MessageSent { .. }
        | CrewEvent::ConversationStarted { .. }
        | CrewEvent::DialogStarted { .. }
        | CrewEvent::MemorySet { .. }
        | CrewEvent::HumanInputReceived { .. }
        | CrewEvent::RunComplete { .. } => {}
    }

    if estimate_event_size(&event) > max_bytes {
        CrewEvent::Log {
            level: "warn".into(),
            message: format!(
                "Event omitted because it exceeded IRONCREW_EVENT_MAX_BYTES ({max_bytes})"
            ),
        }
    } else {
        event
    }
}
