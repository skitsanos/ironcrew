# IronCrew

**Build AI agent teams that work together.** IronCrew is a lightweight, high-performance framework for orchestrating multi-agent AI workflows. Write your agents, tasks, and logic in Lua — IronCrew handles parallel execution, tool calling, memory, and inter-agent communication in a single self-contained binary.

Works with OpenAI (Chat Completions + Responses API), Anthropic Claude (native), Google Gemini, Groq, Kimi K3.1 Pro, DeepSeek, xAI/Grok, Ollama, and any OpenAI-compatible API. Supports reasoning/thinking capture across providers. No Python, no Node.js, no Docker required — just one binary and your Lua scripts.

IronCrew **5.0.5** updates Rust dependencies, Linux container images, and CI checks.
Read the [release and upgrade notes](docs/releases/v5.0.5.md) before upgrading.

Standard releases publish signed GitHub assets and promote the same OCI image
to Docker Hub's versioned tag and `latest` through the protected workflow.
See the [release process](docs/cloud-deployment.md#release-publication-and-docker-hub-promotion)
for approval, verification and recovery requirements.

```lua
local crew = Crew.new({
    goal = "Research and summarize a topic",
    provider = "openai",
    model = env("OPENAI_MODEL") or "gpt-6-luna",
})

crew:add_agent(Agent.new({
    name = "researcher",
    goal = "Find and analyze information",
    capabilities = {"research", "analysis"},
}))

crew:add_agent(Agent.new({
    name = "writer",
    goal = "Write clear summaries",
    capabilities = {"writing", "summarization"},
}))

crew:add_task({
    name = "research",
    description = "List 3 key benefits of Rust for systems programming",
})

crew:add_task({
    name = "summarize",
    description = "Summarize the research: ${results.research.output}",
    agent = "writer",
    depends_on = {"research"},
})

local results = crew:run()
```

## Key Features

- **Lua scripting** — agents, tasks, tools, and orchestration defined in Lua
- **Project defaults via `config.lua`** — set provider, model, limits, and routing once per project; `crew.lua` stays focused on workflow logic
- **Conversation & Dialog modes** — stateful multi-turn chat with one agent (`crew:conversation({})`) or perspective-flipped multi-agent dialogs (`crew:dialog({})`) for two-agent debates or N-agent roundtables
- **Mid-run Human-in-the-Loop** — `crew:ask_human({})` suspends a flow, while the built-in `ask_human` tool lets one or several named agents talk to the operator; answers arrive through a terminal prompt in CLI mode or `questions`/`answer` endpoints plus SSE in server mode, with encrypted cross-replica delivery on PostgreSQL
- **Tool approval gates** — `require_approval = {"http_request", "mcp__git__*"}` (or `IRONCREW_REQUIRE_APPROVAL`) pauses gated tool calls for a human allow/always/deny, with redacted args and fail-closed timeouts
- **Parallel execution** — independent tasks run concurrently within topological phases
- **Three provider types** — OpenAI Chat Completions, Anthropic native Messages API, OpenAI Responses API (also works with Gemini, Groq, Kimi, DeepSeek, xAI, Ollama via OpenAI compat)
- **Reasoning/thinking support** — captures chain-of-thought from Anthropic, DeepSeek, Kimi, and OpenAI Responses API; streams dim to stderr and persists to run records
- **Server-side tools** — built-in `web_search`, `code_execution`, `file_search`, `code_interpreter` via Anthropic and OpenAI Responses
- **Structured output** — JSON Schema `response_format` for validated LLM responses
- **9 built-in tools by default** — file I/O, HTTP, hashing, templates, schema validation, and human-input (`ask_human`), plus opt-in `shell`
- **Memory & MessageBus** — shared state and agent-to-agent communication
- **Collaborative tasks** — multi-agent discussions with automatic synthesis
- **REST API + SSE** — run crews via HTTP with real-time event streaming
- **Production-hardened** — CORS, SSRF protection, graceful shutdown, rate limiting, request/response size limits
- **Single binary** — no runtime dependencies, Lua vendored and compiled in

## Quick Start

> **Prerequisites:** Rust **1.100.1** or newer is the minimum supported toolchain
> (some dependencies require it to compile). Install via [rustup](https://rustup.rs)
> and run `rustup update stable`.

```bash
# Build and install the command
cargo install --path . --locked

# Create a new project
ironcrew init my-crew
cd my-crew

# Configure — the provider reads the API key directly from the environment
echo "OPENAI_API_KEY=sk-..." > .env

# Run
ironcrew run .
```

> **Reading env vars from `crew.lua`.** Flow scripts reach the process
> environment only through the sandboxed `env()` global, which is **fail-closed**:
> it returns `nil` for every name **not** listed in `IRONCREW_ENV_ALLOWLIST`.
> API keys are unaffected (the provider reads `OPENAI_API_KEY` etc. itself), but
> any config a script pulls via `env()` — e.g. `env("OPENAI_MODEL")` or a custom
> `env("OPENAI_BASE_URL")` — must be allowlisted, or it falls back to defaults:
> ```bash
> echo "IRONCREW_ENV_ALLOWLIST=OPENAI_MODEL,OPENAI_BASE_URL" >> .env
> ```
> See [Lua Sandbox → `env()`](docs/sandbox.md) for details.

**[Unreleased changes for upgrades from 5.0.5](docs/releases/unreleased.md).** Prompt expressions such as
`${env.APP_REGION}` now require `IRONCREW_PROMPT_ENV_ALLOWLIST=APP_REGION`.
Lua access alone leaves the expression empty. Only list provider-safe values.
Foreach items now remain literal in both execution modes.
See [environment permissions](docs/sandbox.md#environment-permissions).

## Documentation

| Guide | Description |
|-------|-------------|
| [Architecture](docs/architecture.md) | How IronCrew works — layers, execution model, project structure |
| [Agents](docs/agents.md) | Defining agents, capabilities, response formats, model overrides |
| [Tasks](docs/tasks.md) | Task options, dependencies, conditions, retries, foreach, collaborative |
| [Crews](docs/crews.md) | Crew configuration, memory, messaging, model router, prompt caching |
| [Tools](docs/tools.md) | Built-in tools, custom Lua tools, Lua globals and HTTP namespace |
| [CLI Reference](docs/cli.md) | All commands — run, validate, list, init, serve, inspect, clean |
| [Chat & Conversations](docs/chat.md) | `ironcrew chat`, HTTP conversation endpoints, and persistent transcripts |
| [REST API](docs/rest-api.md) | Endpoints, SSE events, input parameters, Docker deployment |
| [HTTP Scaling](docs/http-scaling.md) | Capacity planning, session limits, SSE/proxy tuning, horizontal scaling |
| [Multi-Replica Contract](docs/multi-replica.md) | Shared PostgreSQL guarantees, process-local control, platform constraints, and the scale-out roadmap |
| [Crew Effectiveness Evaluation](evaluations/crew-effectiveness/README.md) | Reproducible single-agent vs DAG vs collaborative quality, latency, and token comparison |
| [Storage](docs/storage.md) | JSON files, SQLite, PostgreSQL, configuration, and schemas |
| [Providers](docs/providers.md) | OpenAI, Anthropic, OpenAI Responses, Gemini, Groq, Kimi, DeepSeek, xAI, Ollama — configuration, reasoning, server-side tools |
| [Run Token Budgets](docs/token-budgets.md) | Opt-in shared input/output ceilings, conservative reservations, supported providers and scope boundaries |
| [Live Compatibility Smoke](evaluations/live-smoke/README.md) | Opt-in bounded Luna CLI/HTTP/HITL checks, offline regressions and protected owner dispatch |
| [Cloud Deployment](docs/cloud-deployment.md) | Kubernetes, OpenShift, Railway — graceful shutdown, resource limits, security posture |
| [Best Practices](docs/best-practices.md) | Prompt design, error handling, performance, security |

Construction can be checked before a paid run with `ironcrew validate --evaluate`.
It uses the real Lua constructors without provider, tool, or storage effects;
execution-dependent paths return an explicit nonzero incomplete result. See
[validation boundaries and exit codes](docs/cli.md#validate).

## Examples

See the [`examples` catalog](examples/README.md) for working demos. Most ship a `.env.example` —
copy it to `.env` in that directory, add your API key, and run:

```bash
cp examples/simple/.env.example examples/simple/.env   # then edit .env
ironcrew run examples/simple
```

The `.env.example` includes the `IRONCREW_ENV_ALLOWLIST` line each flow needs so
its `env()` config resolves (see the Quick Start note above).


**Start here:** [`simple`](examples/simple/) · [`research-crew`](examples/research-crew/) · [`ask-human`](examples/ask-human/) · [`human-approval`](examples/human-approval/) · [`shared-modules`](examples/shared-modules/)

**Providers:** [`examples/providers/`](examples/providers/) has runnable references for OpenAI Chat and Responses, Claude, Gemini, Groq, Kimi, and DeepSeek. The [provider guide](docs/providers.md) also covers Grok, Ollama, and custom endpoints.

**Anthropic:** [`examples/anthropic/`](examples/anthropic/) — native provider with extended thinking and server-side web_search.

**OpenAI Responses:** [`examples/responses/`](examples/responses/) — reasoning effort, streaming, built-in web search.

## License

MIT
