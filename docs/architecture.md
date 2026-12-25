# Architecture

IronCrew separates the heavy lifting (LLM calls, HTTP, parallel scheduling, tool execution) from your workflow logic (agents, tasks, orchestration). You write Lua - IronCrew compiles to a single native binary that runs it. This page explains how the pieces fit together.

## Three-Layer Design

```
+--------------------------+
|   Lua Scripts            |  crew.lua, agents/*.lua, tools/*.lua
|   (workflow definition)  |
+--------------------------+
|   Lua Bridge             |  Crew.new(), Agent.new(), crew:add_task(), etc.
|   (API surface)          |
+--------------------------+
|   Rust Core              |  Orchestrator, executor, LLM provider, tool registry
|   (engine)               |
+--------------------------+
```

**Rust Core** (`src/engine/`, `src/llm/`, `src/tools/`) -- Handles orchestration, LLM communication, tool execution, dependency resolution, retry logic, and memory. All concurrency and I/O lives here.

**Lua Bridge** (`src/lua/`) -- Exposes Rust functionality to Lua as globals (`Crew`, `Agent`) and methods (`crew:add_task()`, `crew:run()`). Parses Lua tables into Rust structs, registers constructors, and manages the sandboxed Lua environment.

**Lua Scripts** -- User-authored workflow definitions. The entrypoint is `crew.lua`, with optional `agents/` and `tools/` directories for declarative definitions.

### Sandbox Primitives

Every Lua VM IronCrew creates has a small set of sandbox-level globals and
helpers that live alongside `Crew.new` / `Agent.new`:

- **`run_flow(path, input)`** — sandbox-level async Lua function
  (`src/lua/subflow.rs`) that runs another Lua flow in a freshly-constructed
  child VM. The path is resolved relative to the calling VM's project
  directory and must not escape it; `input` is an optional table passed as
  the `input` global of the child VM. Returns the child's final Lua
  expression bridged through JSON. Available from any VM — `crew.lua`,
  `tools/*.lua` custom tools, conversational agents' tool-call handlers —
  without going through a `Crew` instance.
- **`IRONCREW_MODE`** — Lua global set to `"run"` by `ironcrew run` and
  `"chat"` by `ironcrew chat`, and `"validate"` by `validate --evaluate`
  before the entrypoint script executes. Flows
  that mix task-based and conversational use should guard their top-level
  `crew:run()` with `if IRONCREW_MODE == "run" then crew:run() end` so
  chat boot-up and construction validation do not trigger task execution.
- **`IRONCREW_MAX_FLOW_DEPTH`** — environment variable (default `5`) that
  caps recursive `run_flow`/`crew:subworkflow` nesting. Each child VM
  inherits `depth + 1`; exceeding the cap fails fast with a validation
  error.

## Project Structure

IronCrew supports two modes: **directory mode** and **single-file mode**.

### Directory Mode

```
my-project/
  crew.lua          # Entrypoint (required)
  config.lua        # Project-wide defaults (optional)
  agents/           # Declarative agent definitions (optional)
    researcher.lua
    writer.lua
  tools/            # Custom tool definitions (optional)
    my_tool.lua
  _lib/             # Shared Lua modules, loaded via require() (optional)
    textutil.lua
```

When you run `ironcrew my-project/`, the loader:

1. Loads `config.lua` if present (its return table becomes the default for `Crew.new()`)
2. Discovers and loads all `agents/*.lua` files (auto-injected into every `Crew.new()`)
3. Discovers and loads all `tools/*.lua` files (registered in the tool registry)
4. Executes `crew.lua` as the entrypoint

Modules under `_lib/` are **not** loaded eagerly — they are resolved on demand
when a flow (or sub-flow) calls `require("name")`, which maps to
`_lib/name.lua`. See [`docs/tools.md`](tools.md) (Shared Modules) for details.

### Project Defaults: `config.lua`

If a `config.lua` file exists at the project root, it is auto-loaded before
`crew.lua` runs. It must return a Lua table whose keys are shallow-merged into
`Crew.new()` — fields explicitly set in `crew.lua` always win.

```lua
-- config.lua
return {
    provider = "anthropic",
    model = "claude-haiku-5-5",
    max_concurrent = 4,
}
```

This keeps `crew.lua` focused on workflow logic (agents, tasks) while
provider/model/limits live in a single project-wide file. All `Crew.new()`
options are supported. See [Crews](crews.md) for details.

### Single-File Mode

```
ironcrew my-script.lua
```

When given a single `.lua` file, agents, tools, and `config.lua` are discovered
from sibling directories/files relative to the script's parent directory.

## Execution Model

### Phases and Topological Sort

Tasks are organized into **execution phases** based on their dependency graph.
The engine uses Kahn's algorithm to:

1. **Validate** the dependency graph (detect missing references, duplicate names, cycles)
2. **Group** tasks into phases -- tasks in the same phase have no dependencies on each other
3. **Execute** each phase, running all tasks within a phase concurrently

```
Phase 0: [task_a, task_b, task_c]    -- no dependencies, run in parallel
Phase 1: [summary]                   -- depends on a, b, c
```

Example from `examples/parallel/crew.lua`:

```lua
crew:add_task({ name = "task_a", description = "..." })
crew:add_task({ name = "task_b", description = "..." })
crew:add_task({ name = "task_c", description = "..." })

crew:add_task({
    name = "summary",
    description = "Compare the three languages...",
    depends_on = {"task_a", "task_b", "task_c"},
})
```

Tasks a, b, and c land in Phase 0 (parallel). The summary task lands in Phase 1.

### Parallel Execution

Within each phase, standard tasks run concurrently using `FuturesUnordered`. This keeps all futures on the current Tokio task (no `tokio::spawn`), so when the orchestrator is cancelled, all in-flight work is dropped immediately.

A Tokio semaphore always limits how many tasks execute at once. The limit is
resolved as: crew `max_concurrent` > `IRONCREW_DEFAULT_MAX_CONCURRENT` env var
> default of 4.

```lua
local crew = Crew.new({
    goal = "...",
    max_concurrent = 3,  -- at most 3 tasks running simultaneously
})
```

### Foreach and Collaborative Tasks

**Foreach tasks** and **collaborative tasks** are handled before the parallel
dispatch within each phase:

- Foreach tasks iterate over a JSON array sequentially, running the LLM once per item
- Collaborative tasks orchestrate a multi-turn discussion between agents, then synthesize

See [Tasks](tasks.md) for full details on these task types.

### Conversation and Dialog Modes

Beyond task-based execution, IronCrew exposes two stateful interaction
primitives that live alongside tasks within a single `crew:run()`:

**`LuaConversation`** (`crew:conversation({})`) — single-agent multi-turn chat.
Maintains its own message history across `send()` / `ask()` calls. Supports
tool calling via the crew's tool registry, streaming to stderr (with dim
reasoning), and reasoning capture from compatible providers.

**`AgentDialog`** (`crew:dialog({})`) — two-agent **perspective-flipped**
conversation. The engine builds a fresh message list per turn from the active
speaker's viewpoint: that agent's previous turns become `assistant` messages,
the opponent's turns become `user` messages prefixed with `[opponent_name]:`.
This gives each agent a coherent first-person view of the dialog without
maintaining separate histories.

Both primitives:
- Share the crew's provider, model, and tool registry
- Generate a stable `conversation_id` / `dialog_id` UUID included in every event
- Emit dedicated SSE events through the EventBus
  (`conversation_started`/`conversation_turn`/`conversation_thinking` and
  `dialog_started`/`dialog_turn`/`dialog_thinking`/`dialog_completed`) so REST
  API subscribers can stream them in real time alongside task events
- Also stream to stderr in the Lua process for CLI visibility

See [Crews](crews.md) for the Lua API and the **debate + moderator pattern**
(two adversarial agents + a structured moderator synthesis) which is the
most useful application of these primitives.

## Agent Selection

When a task does not specify an `agent` field, the engine auto-selects the best
agent using heuristic scoring. The `AgentSelector` computes a weighted score:

| Component        | Weight | How it works                                                         |
|------------------|--------|----------------------------------------------------------------------|
| Capability match | 0.4    | Fraction of agent's capabilities found as words in the task description |
| Tool match       | 0.3    | Whether agent's tools match tool-related keywords in the description |
| Goal alignment   | 0.3    | Word overlap between agent's goal and the task description           |

Final score: `0.4 * capability + 0.3 * tool + 0.3 * goal`

On a tie, the agent defined earlier wins. If a task explicitly sets `agent = "name"`,
selection is skipped and the named agent is used directly.

See [Agents](agents.md) for agent definition details.

## Context Flow

Context flows between tasks through three mechanisms:

### 1. Interpolation

Task fields (`description`, `expected_output`, `context`) support `${...}` expressions
that resolve at execution time:

- `${results.task_name.output}` -- output text of a completed task
- `${results.task_name.success}` -- `"true"` or `"false"`
- `${results.task_name.agent}` -- agent that handled the task
- `${results.task_name.duration_ms}` -- execution time in milliseconds
- `${env.VAR_NAME}` -- variable permitted by `IRONCREW_PROMPT_ENV_ALLOWLIST`

The renderer reads expressions from the original field once. In foreach
descriptions the item is a literal binding. The executor adds the processing
line after rendering the authored context. Lua environment access has a
separate allowlist.

Unresolved expressions are replaced with an empty string.

### 2. Dependency Injection

When a task declares `depends_on`, the outputs of those dependencies are automatically
injected into the LLM prompt:

```
Result from 'task_a': <output of task_a>
Result from 'task_b': <output of task_b>
```

This happens in addition to any explicit interpolation in the description or context.

### 3. Memory

The `MemoryStore` provides key-value storage that persists across tasks within a run.
After each phase, successful task results are stored as `task:<name>` keys. Memory
supports two backends:

- **Ephemeral** (default) -- in-memory, lost when the process exits
- **Persistent** -- saved to `.ironcrew/memory.json` on disk

Memory items include metadata (timestamps, access counts, tags, TTL) and are used
for context building via keyword-based relevance scoring. The system evicts items
when limits are exceeded (default: 500 items, 50,000 estimated tokens). Configure
with `memory = "persistent"`, `max_memory_items`, and `max_memory_tokens` in `Crew.new()`.

## Model Resolution

When executing a task, the model is resolved through a priority chain:

1. **Agent's model override** (`agent.model`)
2. **Task's model override** (`task.model`)
3. **Model Router** (purpose-based mapping via `models` table in `Crew.new()`)
4. **Crew's default model** (the `model` field in `Crew.new()`)

```lua
local crew = Crew.new({
    model = "gpt-6-luna",        -- default fallback
    models = {
        task_execution = "gpt-6.2-sol",
        collaboration = "gpt-6-luna",
    },
})
```

## Event System and Run History

The orchestrator and Lua primitives emit events throughout execution
(`CrewStarted`, `PhaseStart`, `TaskAssigned`, `TaskCompleted`, `TaskFailed`,
`TaskSkipped`, `TaskThinking`, `CollaborationTurn`, plus
`ConversationStarted`/`ConversationTurn`/`ConversationThinking` and
`DialogStarted`/`DialogTurn`/`DialogThinking`/`DialogCompleted` from
`crew:conversation()` / `crew:dialog()`). These power the REST API's
Server-Sent Events stream and structured logging. `TaskThinking`,
`ConversationThinking`, and `DialogThinking` carry model reasoning content for
reasoning-capable providers (Anthropic, OpenAI Responses, DeepSeek, Kimi).

Each `crew:run()` saves a `RunRecord` with task results, token usage, timing,
tags, reasoning (when captured), and status (success, partial failure, or failed).

### Sub-flow Events

`run_flow()` and `crew:subworkflow()` emit `log` events through the caller's
EventBus so nested execution is visible in the same SSE stream as the parent
run:

- `run_flow: <path>` — emitted when a sub-flow starts
- `run_flow done: <path> (<ms>ms)` — emitted when it finishes

Sub-flow execution reuses the parent's `Runtime` (tool registry, provider
configuration) but runs in a fresh VM with its own `Crew`, memory, and
message bus. JSON is the only transfer medium between VMs.

### Server-wide Store Singleton

`ironcrew serve` bootstraps a single `Arc<dyn StateStore>` at startup
(`cmd_serve` in `src/cli/server.rs`) and hands the same handle to every
request via `AppState.store`. This keeps Postgres migrations and table
checks one-shot, shares a single connection pool across conversations and
runs, and ensures all handlers see a consistent view of persisted state.

## Cross-Flow Isolation

Starting with the multi-flow server, `ConversationRecord` and `DialogRecord`
are keyed by `(flow_path, id)` rather than `id` alone. This lets different
flows reuse the same conversation ids (e.g. `"default"`) without colliding
on the store.

**On-disk layout (JSON backend):**

```
.ironcrew/
  conversations/
    <flow>/<id>.json        # scoped records
    <id>.json               # legacy flat records (flow_path = None)
  dialogs/
    <flow>/<id>.json
    <id>.json               # legacy flat records
```

The flow segment is a sanitized last path component of the flow directory.
SQL backends store the same `(flow_path, id)` pair as a composite unique
key.

Scoped lookups (`get_conversation`, `list_conversations` with a flow
filter) never see legacy flat records whose `flow_path` is `None`; those
remain reachable only via global / admin queries (`flow_path = None` on
the lookup side). This is deliberate: legacy records predate multi-flow
isolation and are intentionally invisible to per-flow callers to avoid
cross-flow leakage.

## Provider Architecture

IronCrew supports three provider types via the `LlmProvider` trait:

- **`OpenAiProvider`** (`provider = "openai"`) — Chat Completions API, works with
  OpenAI, Gemini, Groq, Kimi, DeepSeek, Ollama, Azure, OpenRouter
- **`AnthropicProvider`** (`provider = "anthropic"`) — native Messages API with
  extended thinking, server-side web_search, prompt caching
- **`OpenAiResponsesProvider`** (`provider = "openai-responses"`) — OpenAI
  Responses API with first-class reasoning, built-in tools (web_search,
  file_search, code_interpreter); also supports Azure, xAI/Grok, OpenRouter

All three providers return a unified `ChatResponse` with optional `reasoning`
content that flows through the executor into run records and `task_thinking`
events. See [Providers](providers.md) for configuration details.

Run records are persisted via a pluggable `StateStore` trait:

- **JSON files** (default) — individual `.json` files in `.ironcrew/runs/`
- **SQLite** — single database file at `.ironcrew/ironcrew.db`
- **PostgreSQL** — durable cloud records and restart recovery, with JSONB
  columns for native SQL queries. It coordinates idempotency-keyed cancellation,
  encrypted HITL, bounded run SSE replay, leases, and exact drain fences across
  replicas. The committed IC-008 implementation also rehydrates a keyed
  conversation turn from a committed incarnation/revision on either replica;
  its local two-process PostgreSQL gate and affinity-free OpenShift canary pass.
  Railway
  was not run, and the tested dirty artifact was unpublished and removed. The
  result does not transfer in-flight Lua/provider/tool execution, and
  PostgreSQL conversation SSE is unsupported, so the general-purpose
  `ironcrew serve` baseline remains one replica until a published release
  contains the behavior and whenever clients need an owner-local surface;
  horizontal serving is limited to the documented PostgreSQL slice.

Set `IRONCREW_STORE` to `sqlite` or `postgres` to switch backends. See
[Storage](storage.md) for full configuration and [CLI Reference](cli.md) for
all env vars.

### Tool Trait Signature

The `Tool::execute` trait signature now accepts a `&ToolCallContext`
instead of no context object:

```rust
async fn execute(
    &self,
    args: serde_json::Value,
    ctx: &ToolCallContext,
) -> Result<String>;
```

`ToolCallContext` carries the shared `StateStore`, the caller's `EventBus`,
and the current sub-flow nesting `depth`. Built-in tools ignore every
field, but `LuaScriptTool` uses it to seed the per-call Lua VM's app-data
so `run_flow()` called from inside a custom Lua tool reaches the right
runtime and respects the depth cap. **This is a breaking change for
anyone implementing the `Tool` trait in Rust** — add the parameter (usually
as `_ctx`) to every `execute` implementation.

## Graceful Shutdown

The API server (`ironcrew serve`) has an explicit monotonic process lifecycle:

```text
Accepting -> Fencing -> Draining -> Stopping
```

- **Accepting** serves readiness and admits protected mutations.
- **Fencing** first fails readiness and records an exact durable drain fence
  for each in-flight PostgreSQL idempotency attempt owned by this process.
  The lifecycle middleware phase read is the mutation-admission linearization
  point: checks after the transition reject new mutations, while a request
  admitted just before it remains a pre-fence request and can still lose an
  inner race. A failed store fence leaves the process in Fencing rather than
  reopening or falsely advancing.
- **Draining** keeps observation endpoints available and lets already accepted
  work continue, but rejects new work and owner-directed controls. A peer can
  use the durable fence to reject control for the draining owner truthfully;
  the fence does not transfer or resume execution.
- **Stopping** is entered only for process termination. Active runs and chat
  turns are cancelled and terminalized within a bounded shutdown budget, SSE
  connections close, and MCP stdio children are reaped.

On Unix, `SIGUSR1` performs the Accepting -> Fencing -> Draining transition
without exiting, which lets an operator withdraw one replica before a later
termination. `SIGTERM` and Ctrl+C start the
`IRONCREW_SHUTDOWN_ROUTING_GRACE_SECS` deadline, retry the durable fence until
it commits, wait any remaining routing interval, and only then enter Stopping.
The shutdown hard deadline and final background-cleanup window bound process
exit after a successful fence. A termination-time fence failure is retried
past the routing deadline while readiness stays down; the platform may
ultimately use `SIGKILL` rather than let an unfenced owner claim a clean stop.
See
[Cloud Deployment](cloud-deployment.md#graceful-shutdown) for the exact timing
knobs and Railway/OpenShift rollout constraints.
