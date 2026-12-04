# Best Practices

Patterns and tips for building crews that are reliable, fast, and cost-effective in production.

## Project Structure

A well-organized flow directory makes agents, tools, and the entrypoint easy to find.

```
my-flow/
  agents/
    researcher.lua
    writer.lua
  tools/
    summarize.lua
  config.lua          # project-wide defaults (optional)
  crew.lua            # entrypoint
  .env                # API keys (never commit this)
```

**Use `config.lua` for project defaults.** Put provider, model, concurrency,
and routing settings in a `config.lua` file at the project root so `crew.lua`
stays focused on workflow logic:

```lua
-- config.lua
return {
    provider = "anthropic",
    model = "claude-haiku-5-5",
    max_concurrent = 4,
    models = {
        task_execution = "claude-haiku-5-5",
        collaboration_synthesis = "claude-sonnet-5-5",
    },
}
```

Fields explicitly set in `Crew.new()` always win, so per-crew overrides still
work. This is the cleanest way to switch providers between dev and prod —
swap `config.lua` only.

For simple single-file flows, a standalone `crew.lua` works fine with inline
agent definitions. Use the directory structure when you have multiple agents,
custom tools, or want to share agent definitions across flows.

The `.ironcrew/` subdirectory is created automatically for run history and
persistent memory. Add it to `.gitignore`.

## Agent Design

**Focused roles.** Each agent should have a single, clear responsibility. An agent
named `researcher` with the goal "Find and summarize information from the web" is
better than a generic "do everything" agent.

**Clear goals.** Write goals as directives: "Analyze data and produce concise
summaries" rather than "This agent analyzes data."

**Specific capabilities.** List keywords in `capabilities` that match task
description vocabulary. The agent selector scores capability match (0.4),
tool match (0.3), and goal alignment (0.3).

**System prompts.** Use `system_prompt` for persistent instructions that apply to
every task the agent handles (output format, tone, constraints). Keep it concise --
long system prompts increase token costs on every request.

**Temperature.** Set `temperature` low (0.1-0.3) for deterministic extraction tasks
and higher (0.5-0.8) for creative generation. The default is provider-dependent.
For `gpt-6-luna`, omit `temperature` and use the provider default.

## Task Design

**Small, focused tasks.** Break work into the smallest meaningful units. A task
that does one thing well is easier to debug, retry, and parallelize.

**Clear dependencies.** Use `depends_on` to define execution order. Tasks without
mutual dependencies run concurrently in the same phase (topologically sorted).

**Good descriptions.** The `description` is the primary LLM prompt. Be specific
about format: "in 2-3 sentences" or "as a JSON array."

**Expected output and context.** Set `expected_output` on agents for format hints.
Use `context` on tasks to inject additional information into the prompt.

## Stateful Conversations and Dialogs

Beyond single-shot tasks, IronCrew offers two stateful interaction primitives.
Choose the right shape for the work:

| Use case | Primitive | Why |
|----------|-----------|-----|
| Workflow with clear DAG | **Tasks** | Parallel execution, dependency phases, persisted to run records |
| Multi-turn chat with one agent | **`crew:conversation({})`** | Maintains message history, supports tool calls, captures reasoning |
| Two committed perspectives debating | **`crew:dialog({})`** | Perspective-flipped histories, each agent sees the other as "user" |
| Adversarial decision-making | **`crew:dialog()` + moderator** | Two debaters + a third agent that synthesizes structured output |

**The debate + moderator pattern** is the most productive use of dialogs:

1. Two agents with **opposing committed views** debate via `crew:dialog()`
2. Force each side to provide a **falsification criterion** per turn (use system prompts that mandate an `INVALIDATION:` line)
3. A third **moderator** agent reads the transcript via `crew:conversation()` and produces structured output
4. Give the moderator a `response_format` table with `type = "json_schema"`,
   a schema name, and a JSON Schema so the synthesis is machine-readable

This pattern works for any binary decision under uncertainty: investment
analysis, code review (ship-it vs critic), architectural choices (microservices
vs monolith), hiring (hire vs pass), product decisions (build now vs wait).
See [`examples/stock-debate/`](../examples/stock-debate/) for a complete
implementation.

### Persistent conversations

`crew:conversation({id = ...})` and `crew:dialog({id = ...})` persist
across runs via the configured `StateStore`. Passing a stable `id` is
what turns an ephemeral session into a resumable one:

- `crew:conversation({ id = "alice-support" })` resumes from the prior
  message history if a record with that id already exists; otherwise it
  starts fresh and writes on each turn.
- Cross-run persistence is scoped by `(flow_path, id)` — two different
  flows can reuse the same id without collision. See
  [`docs/storage.md`](storage.md#conversation-scoping-flow_path) for the
  full scoping rules.
- HTTP flows can list the sessions visible to a flow via
  `GET /flows/{flow}/conversations` (paginated; tuned by
  `IRONCREW_CONVERSATIONS_DEFAULT_LIMIT` / `IRONCREW_CONVERSATIONS_MAX_LIMIT`).

What does **not** carry across calls is the live, in-memory conversation
handle returned from `crew:conversation({})` (no id) within a single Lua
script execution — that handle is scratch state and disappears when the
script returns.

Dialogs accept two or more distinct agents and rotate speakers in round-robin
order. For a two-sided debate with a separate synthesis step, keep the moderator
outside the dialog as shown above. Put the moderator inside `agents = {...}` only
when it should participate in the live roundtable.

Both primitives emit dedicated SSE events (`conversation_*`, `dialog_*`)
through the EventBus, so REST API subscribers can stream conversation messages
and dialog turns in real time alongside task events.

## Error Handling

**`on_error` routing.** Set `on_error` on a task to name another task that should
run when the primary task fails. This lets you build fallback chains.

Keep recovery instructions in the handler's configured template. Provider errors
are appended as literal, untrusted diagnostics after dependency evidence; runtime
environment/result expressions inside those errors are never expanded. Diagnostics
use the remaining prompt budget and can be truncated. See
[Error Recovery](tasks.md#error-recovery) for invocation and cancellation boundaries.

**Retries.** Set `max_retries` and `retry_backoff_secs` on tasks that may fail
due to transient issues (rate limits, network errors). The engine emits
`task_retry` events so you can monitor retry behavior.

**Timeouts.** Set `timeout_secs` on long-running tasks to prevent them from
blocking the entire crew. The server enforces a 30-minute maximum run lifetime
(`IRONCREW_MAX_RUN_LIFETIME`). `SIGUSR1` explicitly withdraws one Unix replica:
readiness fails, owned keyed attempts are fenced, and new mutations are
rejected while already accepted work and observation endpoints remain
available. `SIGTERM` and Ctrl+C start the bounded routing deadline
(`IRONCREW_SHUTDOWN_ROUTING_GRACE_SECS`) and stop by cancelling active work and
closing SSE only after the durable fence has committed and any remaining
routing interval has elapsed. A fence that commits after the deadline leaves
no remaining routing wait. Fence failures keep the replica non-accepting and
retry rather than falsely advance to stopping. A hard deadline
(`IRONCREW_SHUTDOWN_TIMEOUT_SECS`) forces the process to exit if shutdown
overruns. See
[Cloud Deployment – Graceful shutdown](cloud-deployment.md#graceful-shutdown)
for the full sequence.

**Conditions.** Use `condition` to skip tasks based on previous results. A task
with a false condition emits a `task_skipped` event and does not count as failed.

## Performance

**Parallel execution.** Structure tasks so that independent work runs concurrently.
Tasks in the same dependency phase execute in parallel. A concurrency semaphore
always applies — crew `max_concurrent` > `IRONCREW_DEFAULT_MAX_CONCURRENT` env
var > default of 4. This prevents resource exhaustion in phases with many tasks.

**Model routing.** Use efficient models (`gpt-6-luna`, `gemini-4-hydrogen`) for simple
tasks and reserve capable models for reasoning. Set `models` on the crew or
`model` on individual agents and tasks.

When `gpt-6-luna` is effective, omit explicit `temperature` values. Luna
accepts only its provider default, and IronCrew forwards configured values
rather than silently discarding an unsupported non-default setting.

When Luna uses Chat Completions with function tools (including agent-facing
`ask_human`), IronCrew explicitly sends `reasoning_effort = "none"`. Luna's
default reasoning mode rejects function tools on that endpoint. Use the
`openai-responses` provider when the task needs both explicit reasoning and
server-side tools; do not work around the endpoint contract by hiding tool
failures or retrying without the requested tool.

**Streaming.** Enable `stream = true` on the crew or individual tasks to get
LLM output as it arrives. When reasoning-capable providers are used
(Anthropic thinking, OpenAI Responses reasoning, DeepSeek/Kimi reasoning), the
reasoning deltas stream dim to stderr so you can watch the model's thought
process unfold.

**Reasoning/thinking.** For complex reasoning tasks, set agent
`reasoning_effort = "medium"` with the Anthropic or OpenAI Responses provider.
Both capture
the reasoning in the run record for later inspection. Reasoning tokens count as
output tokens and add cost, so reserve these for tasks that actually benefit
from deeper thinking.

**Server-side tools.** For research tasks, prefer built-in `web_search` via
Anthropic or OpenAI Responses over custom HTTP tools — no SSRF concerns, proper
citations, and one configuration flag instead of a whole tool implementation.

**Server-wide operational caps.** Size these to your pod and traffic:

- `IRONCREW_MAX_ACTIVE_CONVERSATIONS` (default `8`) — hard cap on
  concurrent in-memory chat sessions. Exceeding returns `503`.
- `IRONCREW_CHAT_SESSION_IDLE_SECS` (default `1800`) — idle window after
  which a chat session handle is evicted from memory. The underlying
  `ConversationRecord` in the store is untouched, so clients can resume
  the session by hitting `/start` again with the same id.
- `IRONCREW_CONVERSATION_MAX_HISTORY` (default `50`) — per-session message
  cap (hard ceiling 4096; zero is rejected). Older messages are trimmed from
  the in-memory history on each turn.
- `IRONCREW_CHAT_HISTORY_MAX_BYTES` (default `32 MiB`) — aggregate estimated
  byte cap for one provider history, including images/native reasoning blocks.
- `IRONCREW_MAX_REASONING_BYTES` (default `1 MiB`) — retained thinking text
  cap across one provider tool loop.
- `IRONCREW_MAX_FLOW_DEPTH` (default `5`) — recursion cap for `run_flow`
  sub-flow invocation. Raise only when you intentionally chain deeply.

## Security

**CORS.** The API server denies cross-origin requests by default. Set
`IRONCREW_CORS_ORIGINS` to a comma-separated list of allowed origins, or `*`
to allow every origin while retaining the API's restricted methods and headers
(development only). In production, always list specific origins.

**SSRF protection.** The `http_request` tool and all Lua `http.*` globals block
requests to private/internal IP addresses (loopback, RFC1918, link-local, CGNAT)
by default. This prevents Lua scripts from probing internal networks. Override
with `IRONCREW_ALLOW_PRIVATE_IPS=1` if your agents legitimately need to reach
internal services.

**Environment variable security.** Lua `env()` and `${env.NAME}` interpolation
are fail-closed: they read
**only** the variables whose exact names appear in `IRONCREW_ENV_ALLOWLIST`
(comma-separated, case-insensitive); every other name returns `nil`. Opt in
the specific non-secret vars your crew needs and nothing else. See
[docs/sandbox.md](sandbox.md) for details and the migration note.

**Audit log.** State-changing API actions (flow run start/abort/delete,
conversation start/delete) are recorded in an append-only audit log
served via `GET /audit`. Callers can self-label by sending an
`X-Audit-Actor: alice@example.com` header — the value is voluntary,
validated for length and control characters, and replaced by the JWT
`sub` claim when JWT auth lands. Behind a reverse proxy, set
`IRONCREW_TRUST_PROXY=1` only when that trusted proxy appends its observed
client address to `X-Forwarded-For`. The recorder uses the rightmost IP and
ignores client-supplied prefixes. See `docs/rest-api.md`.

**MCP hardening.** When MCP servers are in the mix, tighten the defaults:

- `IRONCREW_MCP_ALLOWED_COMMANDS` — comma-separated allowlist of exact command
  strings for stdio MCP servers (e.g. `uvx,npx`). Leaving this unset allows
  any command; setting it to an empty value refuses all commands.
  **Recommended in production.**
- `IRONCREW_MCP_ALLOW_LOCALHOST` — by default IronCrew refuses `http://`
  MCP URLs pointing at loopback. Set to `1` only when the MCP server runs
  as a trusted sidecar in the same pod.
- `IRONCREW_MCP_DISCOVERY_TIMEOUT_SECS` — default `10`. Raise only when a
  trusted MCP `2026-07-28` server has a known slow cold start. IronCrew uses
  strict `server/discover`; it does not fall back to `initialize`.
- `IRONCREW_MCP_MAX_MRTR_ROUNDS` and
  `IRONCREW_MCP_MAX_REQUEST_STATE_BYTES` — defaults `10` total attempts and
  `65536` bytes. Keep state-only retries bounded; IronCrew rejects
  `inputRequests` and Tasks-extension responses because it advertises neither.
- `IRONCREW_MCP_MAX_INBOUND_MESSAGE_BYTES` — default `1048576` (1 MiB).
  Bounds each assembled stdio JSON line, HTTP JSON message, or SSE event before
  JSON decoding; keep the limit close to the largest trusted tool definition or
  result rather than raising it for an untrusted peer.
- `IRONCREW_MCP_TOOL_RESULT_MAX_BYTES` — default `262144` (256 KB). Caps
  the result size returned from any MCP tool call; oversized results are
  truncated with a marker.

**Provider deadlines.** Keep the provider connection deadline short with
`IRONCREW_PROVIDER_CONNECT_TIMEOUT_SECS` (default `10`, maximum `120`), while
allowing legitimate extended-thinking streams enough total time through
`IRONCREW_PROVIDER_REQUEST_TIMEOUT_SECS` (default `900`, maximum `86400`). Both
values are captured with the provider byte limits and bound into the durable
conversation fingerprint, so replicas or resumed conversations fail closed if
their effective request policy differs.

**Request/response size limits.** The server enforces a max request body size
(`IRONCREW_MAX_BODY_SIZE`, default 10MB). HTTP tools and Lua `http.*` enforce
a max response body size (`IRONCREW_HTTP_MAX_RESPONSE_BYTES`, default 8 MiB;
the older `IRONCREW_MAX_RESPONSE_SIZE` is a deprecated fallback). Outbound
`http_request` bodies and headers are separately bounded by
`IRONCREW_HTTP_MAX_REQUEST_BODY_BYTES` and
`IRONCREW_HTTP_MAX_REQUEST_HEADER_BYTES`. These prevent memory exhaustion
from oversized payloads.

**Prompt size limit.** User prompts (task description + context + dependency
results) are capped at `IRONCREW_MAX_PROMPT_CHARS` (default 102400 Unicode characters). Large
prompts are truncated with a warning to prevent OOM from large intermediate
outputs.

**Retained result limits.** Completed-task output, reasoning, and the aggregate
serialized result map are bounded by `IRONCREW_TASK_RESULT_MAX_OUTPUT_BYTES`,
`IRONCREW_TASK_RESULT_MAX_REASONING_BYTES`, and
`IRONCREW_RUN_RESULTS_MAX_BYTES`. Keep the aggregate ceiling comfortably below
the JSON-store record limit: all task results remain resident until the run is
persisted, so task concurrency and result size multiply peak RAM use.

**Error sanitization.** API error responses do not expose filesystem paths or
internal server structure. Full details are logged server-side.

**Path validation.** The API server rejects flow identifiers with path traversal
components (`..`, absolute paths, multi-component paths). Only single directory
names within `--flows-dir` are accepted.

**Sandbox restrictions.** The Lua runtime operates in a sandboxed environment.
`io`, `debug`, `loadfile`, and `dofile` are removed. Custom tools define their
own parameter schemas, and built-in tools like `file_read` and `file_write` can
be scoped to specific directories.

**API keys in environment variables.** Store API keys in `.env` files or
environment variables, never in Lua scripts or HTTP bodies. Use `env("KEY")`
in Lua. Add `.env` to `.gitignore` and `.dockerignore`.

Agent-facing `file_read`, `file_read_glob`, and custom-tool `fs.read` hard-deny
`.env`/`.env.*`, `.ironcrew`, VCS/credential directories, common credential
filenames, and private-key extensions. This prevents prompt injection from
bypassing `IRONCREW_ENV_ALLOWLIST`. In Railway/OpenShift, prefer platform
environment secrets and keep secret files outside the flow tree entirely.

**Directory permissions.** The `.ironcrew/` directory is created with `0o700`
permissions on Unix, preventing other users from reading run history that may
contain sensitive task output.

## Storage Backends

**Default (JSON files).** Run records are stored as individual JSON files under
`runs/` in the state directory. For `serve`, this is `<flows-dir>/.ironcrew`
unless `IRONCREW_STATE_DIR` is set. The container uses `/data/state`. One-shot
CLI commands use `<flow>/.ironcrew`. JSON storage requires no extra dependencies
and works well for development and moderate workloads. The asynchronous store
adapter moves directory access, JSON parsing, atomic writes, and fsyncs onto
owned blocking workers; its process-wide file lock never parks a Tokio worker.
Persistent crew-memory load/save uses the same blocking-worker boundary.

**SQLite backend.** Set `IRONCREW_STORE=sqlite` to store run records in a SQLite
database. The database file defaults to `ironcrew.db` in the state directory
and can be overridden with `IRONCREW_STORE_PATH`. SQLite is a good choice when
you have many runs and want faster queries or a single-file store.

**PostgreSQL backend.** Set `IRONCREW_STORE=postgres` with `DATABASE_URL` for
durable cloud records and restart recovery. PostgreSQL coordinates
idempotency-keyed cancellation and, with the shared HITL encryption keyring,
encrypted cross-replica question listing/answer delivery. Its bounded run-event
journal also supports cross-replica run SSE replay with `Last-Event-ID`;
JSON/SQLite run and conversation SSE remain process-local, while PostgreSQL
conversation SSE returns `409` unsupported. The committed IC-008
implementation lets a keyed PostgreSQL conversation message cold-rehydrate
from its incarnation/revision-fenced transcript on either replica. Its local two-process
gate and affinity-free OpenShift canary pass; Railway remains unrun, and the
tested dirty artifact was unpublished and removed. PostgreSQL still does not
distribute an in-flight Lua/provider/tool turn, and shared conversation SSE is
unsupported. Keep one replica until a published release contains the behavior,
on Railway until its own IC-008 canary passes, or whenever clients require the
remaining owner-local surfaces through arbitrary routing. Pool size is configurable via
`IRONCREW_DB_POOL_SIZE` (default 10). Table prefix (`IRONCREW_PG_TABLE_PREFIX`)
allows sharing a database across projects — at most 37 lowercase ASCII letters,
digits, and underscores are allowed.

**Store lifecycle.** The lifetime of the store depends on how IronCrew is
launched:

- **`ironcrew run` (CLI one-shot).** Each invocation creates its own store
  instance rooted at the flow's `.ironcrew/` directory and tears it down
  when the process exits. Flows are naturally isolated.
- **`ironcrew serve`.** A **single store instance is bootstrapped once at
  server startup** and shared across every request handler and every
  flow under `--flows-dir`. Postgres migrations run exactly once at boot;
  the connection pool is shared. Conversation and dialog records keep
  per-flow isolation through the `(flow_path, id)` composite key — see
  [`docs/storage.md`](storage.md#conversation-scoping-flow_path).

**Switching backends.** Changing `IRONCREW_STORE` does not migrate existing data.
If you switch from `json` to `sqlite`, previously stored JSON runs remain in the
`runs/` directory but will not appear in queries against the SQLite store.

## Memory Management

**Default limits.** The memory store defaults to 500 items and 50,000 estimated
tokens. These limits prevent unbounded memory growth during long-running crews.

**Eviction.** When limits are exceeded, the store evicts items with the lowest
access count first, then by least recent update. Expired items (with TTL) are
removed before eviction runs.

**Persistent vs. ephemeral.** Use `memory = "persistent"` when you need memory
to survive across runs (stored in `.ironcrew/memory.json`). Use the default
`"ephemeral"` mode for throwaway scratch space.

**Custom limits.** Override defaults in the crew config:

```lua
local crew = Crew.new({
    goal = "My crew",
    memory = "persistent",
    max_memory_items = 1000,
    max_memory_tokens = 100000,
})
```

## Testing and Validation

**Validate command.** Use `ironcrew validate <flow>` or the
`GET /flows/{flow}/validate` endpoint to check syntax, agent definitions, and
tool references without running the flow.

**Verbose logging.** Set `IRONCREW_LOG=debug` for detailed output including full
LLM request/response bodies. Use `IRONCREW_LOG=info` for production.

**Incremental development.** Start with a single agent and one task. Verify it
works, then add agents and tasks incrementally. Check SSE events to understand
execution flow.

## Docker Deployment

**`.dockerignore`.** The project includes a `.dockerignore` that excludes `target/`,
`.git/`, `.env`, `docs/`, and other non-essential files from the build context.

**Multi-arch builds.** The Dockerfile pins Rust `1.100.1`, builds with
`--locked`, and uses `debian:13-slim` for the runtime. Build for multiple
architectures with:

```bash
docker buildx build --platform linux/amd64,linux/arm64 -t ironcrew .
```

**Environment file.** Pass API keys via `--env-file` rather than `-e` flags to
avoid leaking secrets in shell history:

```bash
docker run -p 3000:3000 \
  --env-file .env \
  -e IRONCREW_CORS_ORIGINS=https://app.example.com \
  -v ironcrew-data:/data \
  -v ./flows:/flows:ro \
  ironcrew
```

The image binds to `0.0.0.0` and stores JSON state in the `/data` volume. Set
`IRONCREW_API_TOKEN` in `.env`. Configure `IRONCREW_CORS_ORIGINS` for browser
clients that access the API from another origin.

**Kubernetes.** Endpoint removal and the pod's `SIGTERM` lifecycle overlap;
readiness failure is not proof that every ingress path has already stopped
routing. Configure the routing-drain interval and
`terminationGracePeriodSeconds` together. Termination eventually cancels
active work within IronCrew's shutdown bound, so do not size the grace period
as a promise that every long-running crew execution will finish.

## Cost Optimization

**Prompt caching.** Enable `prompt_cache_key` on crews with repetitive system
prompts. Cached tokens are tracked in run records.

**Token tracking.** Monitor `usage.coverage` and `usage.settled` in run records.
Token subtotals have decimal-string `known` values (or null) and a `complete`
flag. Unknown usage is not zero cost; see [usage accounting](usage-accounting.md).
Use the SSE `task_completed` and `task_failed` events for per-task usage. Each
event contains the usage of one invocation, including recovery handlers.

**Model routing.** Route cheap tasks to fast models and expensive tasks to
capable models. This is the highest-impact optimization for multi-task crews.

**Small prompts.** Keep system prompts and descriptions concise -- every token
in the system prompt is repeated on every LLM call for that agent.
