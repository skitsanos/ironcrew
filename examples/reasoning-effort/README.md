# Reasoning Effort

Demonstrates the per-agent `reasoning_effort` override: three agents solve the
same logic puzzle at `low`, `medium`, and `high` effort inside one crew, and the
flow prints a side-by-side comparison of duration, token usage, and answer
length. See [docs/agents.md](../../docs/agents.md) for the provider matrix.

## What it does

1. Constructs an `openai-responses` crew whose default effort is `low` and whose
   reasoning summaries are captured (`reasoning_summary = "auto"`).
2. Adds `solver_low`, `solver_medium`, and `solver_high`, each overriding the
   crew default with its own `reasoning_effort`.
3. Runs three independent tasks (they execute in parallel) and prints one row per
   effort level.

## Accepted values

`none`, `minimal`, `low`, `medium`, `high`, `xhigh`, `max` — validated when the
agent is parsed, so a typo fails at `Crew.new`/`Agent.new` rather than on the
first request. Which values a given model honours is up to the provider:
`gpt-6-luna` accepts every value except `minimal` (documented by OpenAI).

## Provider behaviour

| Provider | Agent `reasoning_effort` |
|---|---|
| `openai-responses` | Sent as `reasoning.effort`; agent value beats the crew value |
| `openai` (Chat Completions) | Forwarded as `reasoning_effort`; a tool-using agent on `gpt-6-luna` may only set `"none"` (anything else fails the request with a pointer to `openai-responses`) |
| `anthropic` | Sent as `output_config.effort` for current adaptive-thinking Claude models |

## Interpreting a run

Completion-token totals include reasoning tokens. The example prints the
answer from each effort level so you can compare correctness, latency, and
token use on the same input. Reasoning summaries may appear in the run record,
depending on what the provider returns.

## Run it

```bash
cp examples/reasoning-effort/.env.example examples/reasoning-effort/.env
# Fill in OPENAI_API_KEY in the copied file.

ironcrew validate examples/reasoning-effort
ironcrew run examples/reasoning-effort
# Reasoning summaries per task:
ironcrew run examples/reasoning-effort --json
```
