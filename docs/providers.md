# LLM Providers


IronCrew supports three provider types:

1. **`openai`** — OpenAI Chat Completions API (and any OpenAI-compatible endpoint: Gemini, Groq, Kimi, DeepSeek, Ollama, Azure, OpenRouter)
2. **`anthropic`** — Native Anthropic Messages API with extended thinking, server-side tools, and prompt caching
3. **`openai-responses`** — OpenAI Responses API with first-class reasoning, built-in server-side tools, and cleaner streaming (OpenAI, Azure, xAI/Grok, OpenRouter)

See the [runnable provider examples](../examples/providers/) and the current
model selections below. Availability depends on your provider account.

| Provider | Current examples |
|---|---|
| OpenAI | [GPT-6 Luna](https://developers.openai.com/api/docs/models/gpt-6-luna), [GPT-6.2 Sol](https://developers.openai.com/api/docs/models/gpt-6.2-sol) |
| Anthropic | [Claude Haiku 5.5](https://platform.claude.com/docs/en/models/haiku-5-5), [Claude Sonnet 5.5](https://platform.claude.com/docs/en/models/sonnet-5-5) |
| Google | [Gemini 4 Hydrogen](https://aistudio.google.com/docs/whats-new-gemini-4-hydrogen) |
| Groq | [Qwen 3.8 27B](https://console.groq.com/docs/models) |
| Kimi | [Kimi K3.1 Pro](https://platform.kimi.ai/docs/models) |
| DeepSeek | [DeepSeek Flash](https://api-docs.deepseek.com/quick_start/pricing/) |
| xAI | [Grok 4.7](https://docs.grok.com/developers/models) |
| Ollama | [Qwen 3.8](https://ollama.com/library/qwen3.8) |

## Default Configuration

By default, IronCrew connects to the OpenAI API:

| Environment Variable | Default                     | Description   |
| -------------------- | --------------------------- | ------------- |
| `OPENAI_API_KEY`     | (required)                  | API key       |
| `OPENAI_BASE_URL`    | `https://api.openai.com/v1` | API base URL  |
| `OPENAI_MODEL`       | `gpt-6-luna`              | Default model |

Set these in a `.env` file in your project directory or export them in your shell.

## OpenAI Chat Completions (`provider = "openai"`)

The default provider. Also works with any OpenAI-compatible endpoint.

### OpenAI

No extra configuration needed beyond setting `OPENAI_API_KEY`.

```lua
local crew = Crew.new({
    goal = "My crew",
    provider = "openai",
    model = "gpt-6-luna",
})
```

GPT-6 Luna accepts only its provider-default temperature. Omit explicit
`temperature` values (or use `1`) when Luna is effective; IronCrew rejects
unsupported non-default settings during construction and request building.
IronCrew uses `low` when you omit effort for Luna.
For Chat Completions requests with function tools, IronCrew explicitly sends
`reasoning_effort = "none"` because Luna rejects that combination under its
default reasoning mode. Use `provider = "openai-responses"` when explicit
reasoning is required.

These defaults apply to the official OpenAI endpoint. See the
[model capability policy](model-capabilities.md) for custom endpoints,
unknown model IDs, validation boundaries, and evidence sources.

### Google Gemini

Gemini exposes an OpenAI-compatible endpoint. Its exact built-in HTTPS host
maps to `GEMINI_API_KEY` on the Rust side, without exposing the key to Lua.

```lua
local crew = Crew.new({
    goal = "My crew",
    provider = "openai",
    model = "gemini-4-hydrogen",
    base_url = "https://generativelanguage.googleapis.com/v1beta/openai",
})
```

Gemini supports JSON Schema structured output via `response_format` on agents.
On Google's built-in HTTPS endpoint, IronCrew preserves opaque thought
signatures on assistant messages and on the individual calls that carry them.
It restores them when sending tool results. The
[agent delegation example](../examples/agent-as-tool/) uses this path.

### Groq

Set `GROQ_API_KEY`; the exact `api.groq.com` HTTPS host is recognized Rust-side.

```lua
local crew = Crew.new({
    goal = "My crew",
    provider = "openai",
    model = "qwen/qwen3.8-27b",
    base_url = "https://api.groq.com/openai/v1",
})
```

### Kimi / Moonshot AI

Set `MOONSHOT_API_KEY`; the exact Moonshot HTTPS hosts are recognized
Rust-side. Kimi returns `reasoning_content` in responses which IronCrew captures
automatically into the `reasoning` field.

```lua
local crew = Crew.new({
    goal = "My crew",
    provider = "openai",
    model = "kimi-k3.1-pro",
    base_url = "https://api.moonshot.ai/v1",
})
```

Kimi's current model IDs are documented in the [Kimi model list](https://platform.kimi.ai/docs/models).

### DeepSeek

Set `DEEPSEEK_API_KEY`; the exact `api.deepseek.com` HTTPS host is recognized
Rust-side. The `deepseek-flash` model returns `reasoning_content` which
IronCrew captures automatically into the `reasoning` field.

```lua
local crew = Crew.new({
    goal = "My crew",
    provider = "openai",
    model = "deepseek-flash",
    base_url = "https://api.deepseek.com/v1",
})
```

### Ollama (Local)

Run models locally with no API key required. Private and loopback provider
destinations are blocked by the production-safe network policy, so explicitly
opt in for this trusted local endpoint:

```bash
ollama pull qwen3.8
export IRONCREW_ALLOW_PRIVATE_IPS=1
```

```lua
local crew = Crew.new({
    goal = "My crew",
    provider = "openai",
    model = "qwen3.8",
    base_url = "http://localhost:11434/v1",
    api_key = "ollama",
})
```

### Azure OpenAI

Use your Azure deployment endpoint as the base URL. The Lua sandbox's `env()`
is fail-closed, so explicitly add `AZURE_OPENAI_API_KEY` to
`IRONCREW_ENV_ALLOWLIST` and pair it with the custom URL.

```lua
local crew = Crew.new({
    goal = "My crew",
    provider = "openai",
    model = "YOUR-DEPLOYMENT-MODEL",
    base_url = "https://YOUR-RESOURCE.openai.azure.com/openai/deployments/YOUR-DEPLOYMENT/v1",
    api_key = env("AZURE_OPENAI_API_KEY"),
})
```

## Anthropic Native (`provider = "anthropic"`)

IronCrew has a native Anthropic Messages API provider that unlocks features
unavailable via the OpenAI compat shim: **server-side web_search**,
**extended thinking**, prompt caching via `cache_control`, and block-based
streaming. Set `ANTHROPIC_API_KEY` in your environment.

### Basic usage

```lua
local crew = Crew.new({
    goal = "My crew",
    provider = "anthropic",
    model = "claude-haiku-5-5",
})
```

### Server-side tools

Anthropic executes `web_search` and `code_execution` on its own servers — no
custom tool or HTTP calls needed.

```lua
local crew = Crew.new({
    goal = "Research crew",
    provider = "anthropic",
    model = "claude-haiku-5-5",
    server_tools = { "web_search" },
    web_search_max_uses = 3,
})
```

Supported server tools:

| Tool | Config field | Description |
|------|-------------|-------------|
| `"web_search"` | `web_search_max_uses` (optional) | Server-side web search with cited sources |
| `"code_execution"` | — | Sandboxed Python execution |

### Adaptive thinking

```lua
local crew = Crew.new({
    goal = "Reasoning crew",
    provider = "anthropic",
    model = "claude-sonnet-5-5",
    stream = true,
})

crew:add_agent(Agent.new({
    name = "analyst",
    goal = "Explain your conclusions",
    reasoning_effort = "medium",
}))
```

Thinking blocks are:
- **Streamed dim on stderr** during execution (visually distinct from output)
- **Persisted to the run record** under `task_results[].reasoning`
- **Emitted as `task_thinking` SSE events** for API subscribers

The current Claude models select thinking budgets adaptively. Use agent
`reasoning_effort` to control depth. Their JSON Schema outputs use native
`output_config.format` with the supplied schema. See
[Anthropic's schema requirements](https://platform.claude.com/docs/en/build-with-claude/structured-outputs).

## OpenAI Responses API (`provider = "openai-responses"`)

The Responses API is OpenAI's newer endpoint with first-class reasoning items,
built-in server-side tools, and cleaner streaming semantics. Also supported by
**Azure OpenAI**, **xAI/Grok**, and **OpenRouter**.

Custom function tools send `strict = false`, preserving the shared tool schema's
optional arguments. IronCrew does not silently rewrite those schemas to require
every field or accept `null` in place of omission. Runtime tool validation and
approval still apply. This setting is identical in native token-count preflights
and generation requests; it does not change strict JSON-schema **response**
formats. See OpenAI's [strict-mode requirements](https://developers.openai.com/api/docs/guides/function-calling#strict-mode).

### Basic usage

```lua
local crew = Crew.new({
    goal = "My crew",
    provider = "openai-responses",
    model = "gpt-6-luna",
})
```

### Reasoning

```lua
local crew = Crew.new({
    goal = "Reasoning crew",
    provider = "openai-responses",
    model = "gpt-6-luna",
    reasoning_effort = "low",         -- Luna: "none" | "low" | "medium" | "high" | "xhigh" | "max"
    reasoning_summary = "auto",       -- "auto" | "concise" | "detailed"
    stream = true,
})
```

Both values (and `web_search_context_size`) are validated when the crew is
constructed. Effort is also checked against the effective model policy;
Luna rejects `minimal`. Omitted Luna effort defaults to `low`.

Individual agents can override the effort for their own requests with
`reasoning_effort` on the agent table (syntax checked at parse time, effective
model checked when added to the crew); a complex-analysis agent can run at
`"high"` while a formatter runs
at `"low"` inside one crew. See [docs/agents.md](agents.md) for the provider
matrix.

Reasoning summaries are streamed dim to stderr and persisted to the run record.

### Built-in server-side tools

```lua
local crew = Crew.new({
    goal = "Research crew",
    provider = "openai-responses",
    model = "gpt-6-luna",
    server_tools = { "web_search", "file_search", "code_interpreter" },
    web_search_context_size = "medium",           -- "low" | "medium" | "high"
    file_search_vector_store_ids = { "vs_abc" },  -- required for file_search
    file_search_max_results = 10,
})
```

Supported server tools:

| Tool | Config | Description |
|------|--------|-------------|
| `"web_search"` | `web_search_context_size` | Built-in web search with citations |
| `"file_search"` | `file_search_vector_store_ids`, `file_search_max_results` | Semantic search over uploaded documents |
| `"code_interpreter"` | — | Python sandbox with file generation |

### xAI / Grok

```lua
local crew = Crew.new({
    goal = "My crew",
    provider = "openai-responses",
    model = "grok-4.7",
    base_url = "https://api.x.ai/v1",
})
```

Set `XAI_API_KEY`; exact `api.x.ai` HTTPS URLs resolve it Rust-side. IronCrew
sends system instructions as a system-role message in `input` on this endpoint.

## API Key Resolution and Custom Endpoints

Provider secrets are never selected from a caller-controlled hostname. This
prevents a custom public endpoint from receiving Railway/OpenShift process
credentials.

- With no `base_url` or `api_key` in `Crew.new`, the default runtime reads
  `OPENAI_BASE_URL` and `OPENAI_API_KEY` directly on the Rust side. The secret
  is not exposed to Lua.
- Exact built-in HTTPS provider hosts may select their matching provider key
  Rust-side. Matching is by parsed hostname, never substring; lookalike domains
  and plain HTTP receive no process secret.
- Every other custom `base_url` must supply `api_key` in the same `Crew.new`
  table, for `openai`, `openai-responses`, and `anthropic` alike.
- Lua `env()` is fail-closed. To provide a custom endpoint key from an
  environment variable, list that exact name in `IRONCREW_ENV_ALLOWLIST`.
- A native `anthropic` or `openai-responses` crew with no custom URL may use
  `ANTHROPIC_API_KEY` or `OPENAI_API_KEY`, respectively, from the Rust process.

For an Azure, self-hosted, or other non-built-in endpoint, export an explicit
allowlist such as `IRONCREW_ENV_ALLOWLIST=AZURE_OPENAI_API_KEY`, then place
`api_key = env("AZURE_OPENAI_API_KEY")` beside its URL. An HTTP-input URL that
is not one of the exact built-in hosts must carry the caller's matching key;
Railway/OpenShift process credentials are intentionally unavailable.

## Reasoning & Thinking Support

IronCrew captures reasoning/thinking output from all compatible providers into
a unified interface:

| Provider | Source | Config |
|----------|--------|--------|
| Anthropic | `thinking` content blocks | Agent `reasoning_effort` |
| OpenAI Responses | `reasoning` output items | `reasoning_effort = "medium"` |
| DeepSeek Flash | `reasoning_content` field | Default thinking mode |
| Kimi K3.1 Pro | `reasoning_content` field | Default thinking mode |

**Where reasoning appears:**

- **Stderr:** During streaming, reasoning deltas appear in dim color, visually
  distinct from regular output
- **Run record:** `task_results[].reasoning` field, persisted to the store
  (JSON/SQLite/PostgreSQL) and visible via `ironcrew inspect`
- **SSE events:** `task_thinking` event type with `{task, agent, content}` payload
- **Lua interpolation:** `${results.task_name.reasoning}` (available but rarely
  useful — agents should use `output` for chained reasoning)

## Model Router

The model router lets you assign different models to different purposes within
the same crew, optimizing cost and performance.

```lua
local crew = Crew.new({
    goal = "Cost-optimized crew",
    provider = "openai",
    model = "gpt-6-luna",           -- default fallback
    models = {
        task_execution = "gpt-6-luna",
        collaboration = "gpt-6-luna",
        collaboration_synthesis = "gpt-6.2-sol",
    },
})
```

Supported routing purposes:

| Purpose                    | When used                                  |
|----------------------------|--------------------------------------------|
| `task_execution`           | Main task execution (default purpose)      |
| `tool_synthesis`           | Synthesizing tool outputs back to text     |
| `final_response`           | Final crew goal summary                    |
| `collaboration`            | Collaborative task discussion turns        |
| `collaboration_synthesis`  | Synthesizing collaborative results         |

Resolution order: route for purpose → default model → crew model.

Individual agents and tasks can also override the model with a `model` field.

## Token Usage and Prompt Caching

Task and run results expose checked `usage` snapshots, including failed/retried
attempts, reasoning/cache detail and explicit unknowns. Counts are decimal strings
or null; inspect coverage before treating a subtotal as complete. These are not
invoices. See [usage accounting](usage-accounting.md) for scope boundaries,
provider semantics, Lua accessors and durable storage. Direct Rust
`ChatResponse.usage` returns a checked receipt; sessions restore their checked
checkpoint without charging prior usage to a new run.

For providers that support prompt caching, enable it at the crew level:

```lua
local crew = Crew.new({
    goal = "My crew",
    prompt_cache_key = "my-cache-key",
    prompt_cache_retention = "1h",
})
```

Anthropic's prompt caching uses `cache_control` blocks — enabled automatically
when `prompt_cache_key` is set on the crew.

## Tips

- Use `gpt-6-luna`, `gemini-4-hydrogen`, or `claude-haiku-5-5` for simple
  tasks. Reserve stronger models for tasks requiring deep reasoning.
- Set model overrides at the task level when a single task needs more capability
  than the rest of the crew.
- For reasoning-heavy tasks, use `provider = "openai-responses"` with
  `reasoning_effort = "medium"`, or set agent `reasoning_effort` with Claude.
  Both capture available reasoning for later inspection.
- For research tasks, use server-side `web_search` — no custom HTTP calls, no
  SSRF concerns, and responses include proper citations.
- For local development, Ollama avoids API costs entirely. Switch providers in
  production by changing only the `.env` file.
- Remote providers should use HTTPS. Provider clients validate DNS answers,
  actual connection addresses, and redirects, and ignore environment proxy
  settings. Private endpoints (including local Ollama) require the explicit
  `IRONCREW_ALLOW_PRIVATE_IPS=1` trust override.
- Serialized JSON requests default to a 32 MiB cap and are rejected before any
  network send when oversized. Non-streaming responses default to a 16 MiB cap,
  raw SSE streams to 32 MiB, accumulated output to 16 MiB, and error bodies to
  256 KiB. Tune these with the `IRONCREW_PROVIDER_MAX_*` variables in
  [CLI](cli.md#environment-variables).

## See also: MCP servers

Model capability is only half the picture — crews can also attach
**Model Context Protocol (MCP) servers** to expose external tools to every
agent. Pass `mcp_servers = {...}` to `Crew.new({...})` with either a stdio
spawn spec or a Streamable HTTP URL for a server implementing MCP
`2026-07-28` discovery. This is the latest published MCP revision for v5.0.1;
each later IronCrew release targets the then-current official revision only and
removes the superseded protocol. IronCrew does not support legacy initialize/SSE
lifecycle fallback. Registered tools show up alongside built-ins. See the MCP
section of [docs/crews.md](crews.md) for the full config schema, transport
details, and examples.
## Opt-in run budgets

[The live compatibility smoke](../evaluations/live-smoke/README.md) checks the
current Luna Responses path through CLI, streaming dialogs and HTTP human input.
Its default mode is provider-free; paid and scheduled execution are opt-in.

[`IRONCREW_MAX_RUN_TOKENS`](token-budgets.md) enables shared pre-dispatch
admission. The initial bounded transport is native OpenAI Responses without
provider-hosted tools; unsupported transports fail closed only when enabled.
