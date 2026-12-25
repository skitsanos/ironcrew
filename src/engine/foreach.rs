use std::collections::HashMap;
use std::time::Instant;

use crate::engine::agent::Agent;
use crate::engine::executor::{PromptInput, TaskExecutionContext};
use crate::engine::memory::MemoryStore;
use crate::engine::messagebus::MessageBus;
use crate::engine::task::{Task, TaskResult};
use crate::llm::provider::LlmProvider;
use crate::tools::registry::ToolRegistry;
use crate::utils::error::Result;

mod output_budget;
use output_budget::reserve_foreach_output;

const DEFAULT_FOREACH_MAX_ITEMS: usize = 100;
const HARD_FOREACH_MAX_ITEMS: usize = 1_000;
const DEFAULT_FOREACH_MAX_OUTPUT_BYTES: usize = 8 * 1024 * 1024;
const HARD_FOREACH_MAX_OUTPUT_BYTES: usize = 64 * 1024 * 1024;
const DEFAULT_FOREACH_MAX_FIELD_CHARS: usize = 100 * 1024;
const HARD_FOREACH_MAX_FIELD_CHARS: usize = 1024 * 1024;
const HARD_FOREACH_ITEM_VAR_BYTES: usize = 256;
const FOREACH_TRUNCATION_MARKER: &str = "\n[... foreach expansion truncated]";

fn positive_env_usize(name: &str, default: usize, hard_max: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|value| *value > 0)
        .map(|value| value.min(hard_max))
        .unwrap_or(default)
}

fn char_prefix(value: &str, max_chars: usize) -> (&str, bool) {
    match value.char_indices().nth(max_chars) {
        Some((boundary, _)) => (&value[..boundary], true),
        None => (value, false),
    }
}

struct BoundedText {
    text: String,
    chars: usize,
    max_chars: usize,
    truncated: bool,
}

impl BoundedText {
    fn new(max_chars: usize) -> Self {
        Self {
            text: String::with_capacity(max_chars.min(16 * 1024)),
            chars: 0,
            max_chars,
            truncated: false,
        }
    }

    fn push(&mut self, value: &str) {
        if self.truncated || value.is_empty() {
            return;
        }

        let remaining = self.max_chars.saturating_sub(self.chars);
        let (prefix, truncated) = char_prefix(value, remaining);
        self.text.push_str(prefix);
        self.chars = self.chars.saturating_add(prefix.chars().count());
        self.truncated = truncated;
    }

    fn mark_truncated(&mut self) {
        self.truncated = true;
    }

    fn finish(mut self) -> (String, bool) {
        let truncated = self.truncated;
        if !truncated {
            return (self.text, false);
        }

        let marker_chars = FOREACH_TRUNCATION_MARKER.chars().count();
        let keep_chars = self.max_chars.saturating_sub(marker_chars);
        if self.chars > keep_chars {
            let (prefix, _) = char_prefix(&self.text, keep_chars);
            self.text.truncate(prefix.len());
            self.chars = keep_chars;
        }

        let remaining = self.max_chars.saturating_sub(self.chars);
        let (marker, _) = char_prefix(FOREACH_TRUNCATION_MARKER, remaining);
        self.text.push_str(marker);
        (self.text, true)
    }
}

struct BoundedJsonWriter {
    bytes: Vec<u8>,
    max_bytes: usize,
    truncated: bool,
}

impl BoundedJsonWriter {
    fn new(max_bytes: usize) -> Self {
        Self {
            bytes: Vec::with_capacity(max_bytes.min(16 * 1024)),
            max_bytes,
            truncated: false,
        }
    }
}

impl std::io::Write for BoundedJsonWriter {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        let remaining = self.max_bytes.saturating_sub(self.bytes.len());
        if buffer.len() <= remaining {
            self.bytes.extend_from_slice(buffer);
            return Ok(buffer.len());
        }

        self.bytes.extend_from_slice(&buffer[..remaining]);
        self.truncated = true;
        Err(std::io::Error::other(
            "foreach item exceeds expansion budget",
        ))
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn bounded_item_text(item: &serde_json::Value, max_chars: usize) -> (String, bool) {
    if let serde_json::Value::String(value) = item {
        let mut text = BoundedText::new(max_chars);
        text.push(value);
        return text.finish();
    }

    // A JSON value can contain a very large string. Stream it into a bounded
    // writer so serializing one foreach item cannot allocate an equally large
    // temporary before the prompt builder gets a chance to truncate it.
    let mut writer = BoundedJsonWriter::new(max_chars);
    let serialization = serde_json::to_writer(&mut writer, item);
    let mut bytes = writer.bytes;
    let valid_bytes = std::str::from_utf8(&bytes)
        .map(|_| bytes.len())
        .unwrap_or_else(|error| error.valid_up_to());
    bytes.truncate(valid_bytes);

    let mut text = BoundedText::new(max_chars);
    // The serializer only emits UTF-8 and the incomplete suffix was removed.
    text.push(std::str::from_utf8(&bytes).unwrap_or_default());
    if writer.truncated || serialization.is_err() {
        text.mark_truncated();
    }
    text.finish()
}

fn replace_bounded(
    template: &str,
    placeholder: &str,
    replacement: &str,
    max_chars: usize,
) -> (String, bool) {
    let mut output = BoundedText::new(max_chars);
    let mut remainder = template;

    while let Some(position) = remainder.find(placeholder) {
        output.push(&remainder[..position]);
        output.push(replacement);
        if output.truncated {
            break;
        }
        remainder = &remainder[position + placeholder.len()..];
    }
    if !output.truncated {
        output.push(remainder);
    }
    output.finish()
}

fn validate_item_var(task: &Task, item_var: &str) -> Result<()> {
    if item_var.is_empty() || item_var.len() > HARD_FOREACH_ITEM_VAR_BYTES {
        return Err(crate::utils::error::IronCrewError::Task {
            task: task.name.clone(),
            message: format!(
                "foreach_as must be between 1 and {HARD_FOREACH_ITEM_VAR_BYTES} UTF-8 bytes"
            ),
        });
    }
    Ok(())
}

/// A decoded value stays separate from authored fields throughout execution.
pub(crate) struct LoopItem<'a> {
    pub variable: &'a str,
    pub text: &'a str,
    pub limit: usize,
    position: usize,
    total: usize,
}

impl LoopItem<'_> {
    /// Append the literal processing line only after the parent context has
    /// been rendered. Keep the existing per-field budget and UTF-8 marker.
    pub(super) fn context(&self, rendered: Option<&str>) -> String {
        let mut context = BoundedText::new(self.limit);
        if let Some(existing) = rendered {
            context.push(existing);
            context.push("\n\n");
        }
        context.push(&format!(
            "Processing {} {}/{}: ",
            self.variable, self.position, self.total
        ));
        context.push(self.text);
        let (text, truncated) = context.finish();
        if truncated {
            tracing::warn!(item = self.position, "foreach context was truncated");
        }
        text
    }
}

/// Result of a foreach task plus the per-item accounting the orchestrator
/// needs to tell a wholly failed foreach (every item errored, so dependents
/// would run on nothing) from a partial one (some items produced output).
pub struct ForeachOutcome {
    pub result: TaskResult,
    pub executed_items: usize,
    pub failed_items: usize,
}

impl ForeachOutcome {
    /// A foreach that ran items and had every one of them fail.
    pub fn is_wholly_failed(&self) -> bool {
        self.executed_items > 0 && self.failed_items == self.executed_items
    }

    fn skipped(result: TaskResult) -> Self {
        Self {
            result,
            executed_items: 0,
            failed_items: 0,
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn execute_foreach_task(
    task: &Task,
    agent: &Agent,
    provider: &dyn LlmProvider,
    tool_registry: &ToolRegistry,
    results: &HashMap<String, TaskResult>,
    memory: &MemoryStore,
    messagebus: &MessageBus,
    model: &str,
    max_tool_rounds: usize,
    stream: bool,
    max_concurrent: usize,
    before_task_hook: Option<&crate::engine::executor::TaskHook>,
    after_task_hook: Option<&crate::engine::executor::TaskHook>,
    ask_human: Option<&crate::engine::input_bridge::AskHumanContext>,
    eventbus: &crate::engine::eventbus::EventBus,
) -> Result<ForeachOutcome> {
    let tracker = crate::llm::scope::child_scope(provider)?;
    let scoped = crate::llm::scope::borrow_with_usage_tracker(provider, tracker.clone());
    let provider: &dyn LlmProvider = &scoped;
    let item_var = task.foreach_as.as_deref().unwrap_or("item");
    validate_item_var(task, item_var)?;

    let source_key = task.foreach_source.as_deref().unwrap_or("");

    // Find the source data: check results first, then memory
    let source_data = if let Some(result) = results.get(source_key) {
        // Try to parse the output as a JSON value
        serde_json::from_str::<serde_json::Value>(&result.output).ok()
    } else {
        // Try memory
        memory.get(source_key).await
    };

    let items = match source_data {
        Some(serde_json::Value::Array(arr)) => arr,
        Some(serde_json::Value::String(ref s)) => {
            // Try parsing string as JSON array
            serde_json::from_str::<Vec<serde_json::Value>>(s).unwrap_or_default()
        }
        _ => {
            return Ok(ForeachOutcome::skipped(TaskResult {
                task: task.name.clone(),
                agent: String::new(),
                output: format!("Skipped: foreach source '{}' is not an array", source_key),
                success: false,
                duration_ms: 0,
                usage: Default::default(),
                reasoning: None,
            }));
        }
    };

    if items.is_empty() {
        return Ok(ForeachOutcome::skipped(TaskResult {
            task: task.name.clone(),
            agent: String::new(),
            output: "Skipped: foreach source is empty".into(),
            success: true,
            duration_ms: 0,
            usage: Default::default(),
            reasoning: None,
        }));
    }

    let max_items = positive_env_usize(
        "IRONCREW_FOREACH_MAX_ITEMS",
        DEFAULT_FOREACH_MAX_ITEMS,
        HARD_FOREACH_MAX_ITEMS,
    );
    if items.len() > max_items {
        return Err(crate::utils::error::IronCrewError::Task {
            task: task.name.clone(),
            message: format!(
                "foreach source has {} items, exceeding IRONCREW_FOREACH_MAX_ITEMS ({})",
                items.len(),
                max_items
            ),
        });
    }

    let max_output_bytes = positive_env_usize(
        "IRONCREW_FOREACH_MAX_OUTPUT_BYTES",
        DEFAULT_FOREACH_MAX_OUTPUT_BYTES,
        HARD_FOREACH_MAX_OUTPUT_BYTES,
    );
    let max_field_chars = positive_env_usize(
        "IRONCREW_MAX_PROMPT_CHARS",
        DEFAULT_FOREACH_MAX_FIELD_CHARS,
        HARD_FOREACH_MAX_FIELD_CHARS,
    );

    tracing::info!(
        "Running foreach task '{}' with {} items{}",
        task.name,
        items.len(),
        if task.foreach_parallel {
            " (parallel)"
        } else {
            ""
        }
    );

    let mut foreach_outputs: Vec<String> = Vec::new();
    // JSON array delimiters. Each encoded string and comma is counted before
    // retaining the raw output, keeping the final serialized result bounded.
    let mut encoded_output_bytes = 2usize;
    let mut all_success = true;
    let mut failed_items = 0usize;
    let start = Instant::now();
    let item_count = items.len();

    // A single lazy path keeps sequential and parallel prompts identical.
    // buffered(1) polls one item at a time; larger windows retain input order.
    use futures::stream::StreamExt;
    let concurrency = if task.foreach_parallel {
        max_concurrent.max(1)
    } else {
        1
    };
    let placeholder = format!("${{{item_var}}}");
    let placeholder = placeholder.as_str();
    let item_futures = items.into_iter().enumerate().map(|(idx, item)| async move {
        let (text, truncated) = bounded_item_text(&item, max_field_chars);
        if truncated {
            tracing::warn!(task = %task.name, item = idx + 1, "foreach item was truncated");
        }
        // Preserve the existing memory search terms. The search string is
        // never used as a prompt template.
        let memory_context = {
            let (query, _) =
                replace_bounded(&task.description, placeholder, &text, max_field_chars);
            memory.build_context(&query, 3).await
        };
        let msgs = messagebus.receive(&agent.name).await;
        let messages_context = if msgs.is_empty() {
            String::new()
        } else {
            let strs: Vec<String> = msgs
                .iter()
                .map(|m| {
                    format!(
                        "[Message from {} ({:?})]: {}",
                        m.from, m.message_type, m.content
                    )
                })
                .collect();
            format!("Messages from other agents:\n{}", strs.join("\n"))
        };
        TaskExecutionContext {
            task,
            agent,
            provider,
            tool_registry,
            completed_results: results,
            model: model.to_owned(),
            max_tool_rounds,
            memory_context,
            messages_context,
            should_stream: task.stream || stream,
            prompt_cache_key: None,
            prompt_cache_retention: None,
            before_task_hook,
            after_task_hook,
            ask_human,
            eventbus: Some(eventbus),
        }
        .execute_with_input(PromptInput::Foreach(LoopItem {
            variable: item_var,
            text: &text,
            limit: max_field_chars,
            position: idx + 1,
            total: item_count,
        }))
        .await
    });
    let results = futures::stream::iter(item_futures).buffered(concurrency);
    tokio::pin!(results);
    while let Some(result) = results.next().await {
        let output = match result {
            Ok((output, _, _)) => output,
            Err(e) => {
                tracing::warn!(
                    "foreach item {}/{} failed: {}",
                    foreach_outputs.len() + 1,
                    item_count,
                    e
                );
                all_success = false;
                failed_items += 1;
                format!("Error: {e}")
            }
        };
        reserve_foreach_output(
            &task.name,
            &output,
            &mut encoded_output_bytes,
            max_output_bytes,
        )?;
        foreach_outputs.push(output);
    }

    // Combine all outputs into a JSON array result
    let combined = serde_json::to_string_pretty(&foreach_outputs).unwrap_or_default();

    let duration_ms = start.elapsed().as_millis() as u64;

    if !all_success {
        tracing::warn!("foreach task '{}' had some failures", task.name);
    }

    // Store in memory. Best-effort: the items already ran, so a value that
    // exceeds the memory cap must not discard the completed work.
    if let Err(e) = memory
        .set(
            format!("task:{}", task.name),
            serde_json::json!({
                "output": &foreach_outputs,
                "agent": agent.name,
                "count": item_count,
            }),
        )
        .await
    {
        tracing::warn!(
            "foreach task '{}' result was not stored in memory: {}",
            task.name,
            e
        );
    }

    Ok(ForeachOutcome {
        result: TaskResult {
            task: task.name.clone(),
            agent: agent.name.clone(),
            output: combined,
            success: all_success,
            duration_ms,
            usage: crate::llm::scope::snapshot(&tracker)?,
            reasoning: None,
        },
        executed_items: foreach_outputs.len(),
        failed_items,
    })
}

#[cfg(test)]
mod resource_limit_tests;
