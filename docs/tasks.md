# Tasks

Tasks define what your crew actually does. Each task is a prompt sent to an agent, with options for dependencies, retries, conditions, error
handling, and more.

## Basic Task

```lua
crew:add_task({
    name = "answer",
    description = "Explain what ownership means in Rust in 2-3 sentences.",
    expected_output = "A clear, concise explanation of Rust ownership",
})
```

The `name` and `description` fields are required. Everything else is optional.

## Task Fields

| Field                | Type            | Required | Default     | Description                                              |
|----------------------|-----------------|----------|-------------|----------------------------------------------------------|
| `name`               | string          | yes      | --          | Unique identifier for the task                           |
| `description`        | string          | yes      | --          | Prompt sent to the LLM                                   |
| `agent`              | string          | no       | auto-select | Name of the agent to execute this task                   |
| `expected_output`    | string          | no       | nil         | Describes what the response should look like             |
| `context`            | string          | no       | nil         | Additional context injected into the prompt              |
| `depends_on`         | list of strings | no       | `{}`        | Task names this task depends on                          |
| `model`              | string          | no       | nil         | Per-task model override                                  |
| `max_retries`        | integer         | no       | 0           | Number of retry attempts on failure                      |
| `retry_backoff_secs` | number          | no       | 1.0         | Base backoff in seconds (doubles each attempt)           |
| `timeout_secs`       | integer         | no       | 300         | Maximum seconds before the task times out                |
| `condition`          | string          | no       | nil         | Lua expression; task runs only if truthy                 |
| `on_error`           | string          | no       | nil         | Name of an error handler task                            |
| `stream`             | boolean         | no       | false       | Stream LLM response to stderr in real-time               |
| `foreach`            | string          | no       | nil         | Key in results/memory to iterate over (JSON array)       |
| `foreach_as`         | string          | no       | `"item"`    | Variable name for the current iteration item             |
| `foreach_parallel`   | boolean         | no       | false       | Process foreach items concurrently instead of sequentially |
| `task_type`          | string          | no       | `"standard"` | Set to `"collaborative"` for multi-agent discussion     |
| `agents`             | list of strings | no       | `{}`        | Agent names for collaborative tasks (min 2)              |
| `max_turns`          | integer         | no       | 3           | Max conversation turns for collaborative tasks           |

## Dependencies and Topological Ordering

Tasks declare dependencies with `depends_on`. The engine groups tasks into phases
using Kahn's algorithm: tasks with no unmet dependencies form a phase and run
concurrently. The next phase begins after all tasks in the current phase complete.

```lua
-- Phase 0: task_a, task_b, task_c run in parallel
crew:add_task({ name = "task_a", description = "..." })
crew:add_task({ name = "task_b", description = "..." })
crew:add_task({ name = "task_c", description = "..." })

-- Phase 1: summary waits for all three
crew:add_task({
    name = "summary",
    description = "Compare the three languages...",
    depends_on = {"task_a", "task_b", "task_c"},
})
```

The engine validates the graph before execution:

- References to nonexistent tasks produce an error
- Duplicate task names produce an error
- Circular dependencies produce an error with the names of tasks in the cycle

When a dependency fails, all downstream tasks are automatically skipped.

> For nested sub-crew invocation from within a task's agent tools (or from
> `crew.lua` itself), see [`run_flow()`](tools.md#run_flow-sub-crew-delegation).

## Context Interpolation

Task descriptions, expected output, and context support `${...}` expressions.
Use `${results.task_name.field}` for a completed task listed in `depends_on`.
Task graph validation rejects unknown fields and references outside that list.
If a referenced result is still missing at execution, IronCrew substitutes
an empty string and emits a warning in the logs and run event stream.

| Expression                            | Returns                                  |
|---------------------------------------|------------------------------------------|
| `${results.task_name.output}`         | The output text of the completed task    |
| `${results.task_name.success}`        | `"true"` or `"false"`                    |
| `${results.task_name.agent}`          | Name of the agent that handled the task  |
| `${results.task_name.task}`           | Name of the completed task               |
| `${results.task_name.duration_ms}`    | Execution time in milliseconds           |
| `${results.task_name.reasoning}`      | Reasoning/thinking captured from the model (if available) |
| `${results.task_name.usage.settled.prompt_tokens.known}` | Known prompt-token subtotal (decimal string or null) |
| `${results.task_name.usage.settled.completion_tokens.known}` | Known completion-token subtotal |
| `${results.task_name.usage.settled.total_tokens.known}` | Known total-token subtotal |
| `${results.task_name.usage.coverage}` | `complete`, `partial` or `unavailable`; inspect field completeness too |

Task expressions such as `${env.APP_REGION}` read only names in
`IRONCREW_PROMPT_ENV_ALLOWLIST`. An unset list or missing name produces empty
text. Lua `env()` has its [own permissions](sandbox.md#environment-permissions).

The engine expands expressions once. Result values and decoded loop items
stay literal. Lua concatenation and `template()` happen **before** the engine
receives a task. Text inserted that way becomes part of the template. Escape
or reject expression delimiters in untrusted input before composing these
fields, including when the prompt environment list is empty. Result references
remain active independently of that list.

**Reasoning field:** When using reasoning-capable providers (Anthropic with
adaptive thinking, OpenAI Responses with `reasoning_effort`, DeepSeek Flash,
Kimi K3.1 Pro thinking), the model's chain-of-thought is captured in the `reasoning`
field and persisted to the run record. This can be inspected via `ironcrew inspect`
or rendered in a custom UI via the `task_thinking` SSE event.

**Automatic dependency injection:** In addition to explicit interpolation, the engine
automatically appends dependency outputs to the prompt (`Result from 'task_name': <output>`).
You do not need `${results...}` for simple chaining -- dependencies are always visible.

## Conditional Tasks

### The `condition` field

A Lua expression evaluated at runtime. The task only executes if it returns a truthy
value. The expression has access to a `results` table where each completed task entry
has `output` (raw string), `success` (boolean), and `agent` (string) fields.

Conditions read task data through `results`. IronCrew evaluates the Lua
source as written. Placeholders such as `${results.parse.output}` are available
in task descriptions. In a condition, use `results.parse.output` as a Lua
value. `ironcrew validate --evaluate` warns when a constructed condition still
contains a result placeholder.

If the output is a JSON object within the Lua JSON conversion limits, its
fields are available under `results.<task>.json`. Top-level fields are also
available directly on the task entry, except for the reserved names `output`,
`success`, `agent`, and `json`. For example, an output object with its own
`success` field exposes that value through `results.<task>.json.success`.

```lua
-- Task "parse" returned: {"hasUnknowns": true, "speakers": [...]}
condition = "results.parse.success"           -- engine field
condition = "results.parse.json.hasUnknowns"  -- parsed JSON field
condition = "results.parse.hasUnknowns"        -- shorthand for a non-reserved field

crew:add_task({
    name = "resolve_unknowns",
    description = "Resolve unknown speakers",
    condition = "results.parse.hasUnknowns",  -- skips if no unknowns
    depends_on = {"parse"},
})
```

### `crew:add_task_if()`

A convenience method that sets the `condition` field for you:

```lua
crew:add_task_if("results.analyze and results.analyze.success", {
    name = "summarize",
    description = "Write a one-sentence summary based on the analysis rating",
    depends_on = {"analyze"},
})
```

This is equivalent to setting `condition` directly in `crew:add_task()`. Skipped
tasks are marked as successful with output `"Skipped: condition '...' evaluated to false"`.

## Error Recovery

The `on_error` field names another task that acts as a fallback. Error handler tasks
are not executed during normal flow -- they only run when the referencing task fails.

```lua
crew:add_task({
    name = "risky_task",
    description = "Attempt something that might fail",
    on_error = "fallback",
    depends_on = {"analyze"},
})

crew:add_task({
    name = "fallback",
    description = "Provide a safe default response",
    agent = "handler",
})
```

When `risky_task` fails:

1. The engine finds the `fallback` task definition
2. The fallback's configured description, expected output and context keep their normal trusted-template interpolation
3. The engine appends `"Error from task 'risky_task' (agent: ...): <error>"` as a separately labelled, literal diagnostic after declared dependency evidence
4. The fallback task executes
5. If the fallback succeeds, `risky_task` is marked as recovered: `"Recovered via 'fallback': <output>"`
6. If the fallback also fails, `risky_task` remains failed

The handler emits an assignment and its own terminal event. On recovery the
original task then emits `task_completed` with the handler name and original
error under `recovery`. If recovery fails, both tasks emit `task_failed`.
Usage in each event belongs to that invocation, including when a handler runs
more than once.

Provider error text is untrusted data: `${env.NAME}` and `${results.task.output}`
inside diagnostics remain literal. Diagnostics bypass interpolation and task hooks,
using only the remaining aggregate prompt-character budget. A large diagnostic can
be truncated or omitted without removing already-admitted dependency evidence.
This does not increase the configured prompt limit or change normal task templates.

The handler is still invoked once directly, using its selected agent/model and the
provider request deadline. Its task-level retry/timeout fields are not applied to
that direct recovery call; enclosing run cancellation and lifetime limits remain.
No new environment setting is required for literal diagnostic handling.

Error handlers that are never triggered are marked as skipped at the end of the run.

## Foreach Tasks

Foreach tasks iterate over a JSON array, executing the task once per item.
Use `crew:add_foreach_task()`:

```lua
-- Store a list in memory
crew:memory_set("topics", json_stringify({"Rust", "Python", "Go"}))

crew:add_foreach_task({
    name = "analyze_topics",
    description = "Describe the main strength of ${item} as a programming language.",
    foreach = "topics",
    foreach_as = "item",
    agent = "analyst",
})
```

**How it works:**

- `foreach` names a key in results or memory that contains a JSON array
- `foreach_as` (default: `"item"`) sets the variable name used in `${item}` substitution
- The description substitutes the decoded item as literal text wherever the
  configured placeholder occurs. The generated processing line uses the same
  literal value. Both modes preserve expression-like text in items, including
  JSON escapes decoded to `$`. Authored environment and result expressions
  still resolve in the description, expected output and context.
- Additional context is injected: `"Processing item 1/3: Rust"`
- Items are processed sequentially by default
- Set `foreach_parallel = true` to process items concurrently (bounded by `max_concurrent`)
- The final output is a JSON array of individual results
- If any item fails, the overall task still completes but with `success = false`

The source can be a task output (if the output is a JSON array) or a memory key.

### Parallel Foreach

Add `foreach_parallel = true` to process items concurrently instead of one
at a time. This can significantly speed up foreach tasks when items are
independent:

```lua
crew:add_foreach_task({
    name = "analyze_topics",
    description = "Describe the main strength of ${item} as a programming language.",
    foreach = "topics",
    foreach_as = "item",
    foreach_parallel = true,
    agent = "analyst",
})
```

Concurrency is **bounded**: at most `max_concurrent` items run at once (the
crew's `max_concurrent` setting, else `IRONCREW_DEFAULT_MAX_CONCURRENT`, else
4). A foreach over a large array therefore won't fire one LLM request per item
simultaneously — items beyond the cap queue and start as slots free up, while
result order is preserved.

## Collaborative Tasks

Collaborative tasks create a multi-turn discussion between two or more agents,
followed by a synthesis step. Use `crew:add_collaborative_task()`:

```lua
crew:add_collaborative_task({
    name = "debate",
    description = "Should teams adopt AI agents for code generation?",
    agents = {"optimist", "critic", "pragmatist"},
    max_turns = 2,
    depends_on = {"research_benefits", "research_risks"},
})
```

**How it works:**

1. Each agent takes a turn responding to the growing conversation, for `max_turns` rounds
2. The first agent in the list performs a final synthesis of the entire discussion
3. Dependency results and memory context are included in the initial prompt
4. Each agent uses its own `system_prompt`, `temperature`, and `model` settings

Requirements:

- The `agents` field must list at least 2 agent names
- All named agents must exist in the crew

## Retry with Exponential Backoff

```lua
crew:add_task({
    name = "answer",
    description = "...",
    max_retries = 2,
    retry_backoff_secs = 1.0,
})
```

The backoff formula is `retry_backoff_secs * 2^attempt` (1s, 2s, 4s, ...).
LLM errors and timeouts normally trigger retries, up to `max_retries + 1`
attempts (the initial attempt plus retries).

A missing, empty, or whitespace-only final model reply is a task failure, not
a successful empty result. This also applies to collaborative participant and
synthesis replies. Reasoning text alone does not count as a final answer;
intermediate tool-call messages may legitimately have no text.

These empty-final-response failures are **not automatically retried**, even
when `max_retries` is set: completed tool effects cannot be rolled back, and
restarting the task could repeat them. An explicit `on_error` handler may
recover the failure; otherwise dependent tasks are skipped. This guard checks
model replies, not intentionally empty values returned by a Lua task or hook.

## Per-Task Timeout

```lua
crew:add_task({ name = "extract", description = "...", timeout_secs = 60 })
```

If the LLM does not respond within the timeout, the task fails (and may be retried
if `max_retries > 0`). The default timeout is 300 seconds (5 minutes).

## Streaming

When streaming is enabled, LLM response chunks are printed to stderr in real-time.
The complete response is still collected and returned normally. Enable per-task with
`stream = true` or crew-wide via `Crew.new({ stream = true })`.

Streaming is disabled when an agent has tools configured, because tool-calling
requires the full response to process tool invocations. This applies to **any**
tool the agent can invoke — built-in tools, custom Lua tools, and MCP client
tools (names starting with `mcp__`).

## Per-Task Model Override

```lua
crew:add_task({ name = "complex", description = "...", model = "gpt-6.2-sol" })
```

The model resolution priority is: agent model > task model > model router > crew default.
See [Architecture](architecture.md) for details.
