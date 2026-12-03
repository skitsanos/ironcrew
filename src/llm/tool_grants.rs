use std::collections::HashSet;

use super::provider::{ToolCallRequest, ToolSchema};
use crate::utils::error::{IronCrewError, Result};

/// Treat the advertised schema names as the dispatch grant for this turn.
/// Validate the whole response before any call can have side effects.
pub(crate) fn validate_tool_batch(schemas: &[ToolSchema], calls: &[ToolCallRequest]) -> Result<()> {
    if calls.is_empty() {
        return Ok(());
    }
    if schemas.is_empty() {
        return Err(IronCrewError::Provider(
            "Provider returned tool calls when no tools were supplied".into(),
        ));
    }
    let granted: HashSet<_> = schemas.iter().map(|schema| schema.name.as_str()).collect();
    if calls
        .iter()
        .any(|call| !granted.contains(call.function.name.as_str()))
    {
        return Err(IronCrewError::Provider(
            "Provider returned a tool call outside the agent's tool grant".into(),
        ));
    }
    Ok(())
}
