# Model capability policy

IronCrew uses one offline policy for built-in provider request builders and Lua
construction checks. The default model remains `gpt-6-luna`. Existing keys are
reused; capability checks do not use credentials or make provider requests.

## Defaults and explicit choices

| Official OpenAI Luna request | Omitted effort | Output-token field |
| --- | --- | --- |
| Chat Completions, no function tools | `low` | `max_completion_tokens` |
| Chat Completions, function tools | `none` | `max_completion_tokens` |
| Responses, with or without tools | `low` | `max_output_tokens` |

Luna accepts `none`, `low`, `medium`, `high`, `xhigh`, and `max`, not `minimal`.
An explicit incompatible effort is rejected, never downgraded. On Responses,
agent effort overrides crew effort; omission uses the policy default. Crew-level
`reasoning_effort` is a Responses option. For Chat Completions, configure the
agent instead. Setting that crew option on another adapter now fails explicitly.

For Luna, omit `temperature` or use `1`. IronCrew rejects other values
locally. It also checks GPT-6.2 Sol and Astra effort settings, leaving omitted
effort to the provider on those models.
Other model IDs retain provider-checked effort and temperature combinations.
All official Chat Completions requests use the current `max_completion_tokens`
field, independently of model spelling; custom endpoints retain `max_tokens`.

On the built-in Anthropic endpoint, current Claude models use adaptive
thinking. Agent `reasoning_effort` is sent as `output_config.effort`. The current
models also use native `output_config.format` for JSON Schema. IronCrew omits
the sampling temperature on these models and rejects explicit non-default
values. Manual `thinking_budget` remains available for models that support it,
with local validation of temperature, tool choice, and token limits.

## Where checks run

- `Crew.new`: effective provider configuration and preloaded agents.
- `crew:add_agent`: effective agent model (including its override and the
  task-execution model route), declared tools, effort, and temperature.
- Conversation/dialog construction: effective session model and registered tools.
- Every built-in provider call: final resolved model and actual tools, including
  task overrides, tool rounds, streaming, and direct Rust callers.

`Agent.new` alone cannot know its future provider; it checks option syntax.
Custom Rust providers can implement `LlmProvider::validate_request`; its default
is a no-op, and the metrics wrapper forwards it. The policy revision is included
in built-in provider execution fingerprints, preventing silent reuse of a
persistent conversation under changed defaults.

`ironcrew validate --evaluate` runs these checks during bounded, effect-free
construction. Plain `validate` only compiles the entrypoint and checks separate
declarations. See [construction validation](cli.md#validate) for exit statuses
and the limits of evaluating dynamic Lua.

## Unknown models and custom endpoints

Official OpenAI model rules apply only to HTTPS `api.openai.com`, port 443, with
the root or `/v1` base path. Similar hostnames, other ports, and proxy URLs do
not inherit those rules from the model name.
OpenAI aliases match exactly, or with a valid `YYYY-MM-DD` snapshot suffix;
Anthropic uses its compact `YYYYMMDD` snapshot format. An arbitrary
suffix or unknown ID is not treated as a known family or proof of availability.

A custom `base_url` explicitly selects a provider-compatible wire contract:
Chat Completions uses `max_tokens`, Responses uses `max_output_tokens`; explicit
effort is forwarded and omitted effort remains omitted. No Luna defaults or
model-specific restrictions are injected. Unknown official model IDs follow
the same provider-checked model policy, but use the official transport's
`max_completion_tokens` field on Chat Completions. Generic syntax and numeric
bounds still apply. A proxy requiring different semantics needs a custom Rust adapter or a
reviewed policy entry; there is no automatic model substitution.

## Sources and evidence boundary

Reviewed on **2026-12-03**:

- [GPT-6 Luna](https://developers.openai.com/api/docs/models/gpt-6-luna)
  and [GPT-6.2 Sol](https://developers.openai.com/api/docs/models/gpt-6.2-sol):
  model identities and supported effort values. IronCrew deliberately chooses
  `low`, rather than relying on the API's omitted-effort default.
- [OpenAI Chat Completions reference](https://developers.openai.com/api/reference/resources/chat/subresources/completions/methods/create)
  and [Responses reasoning guide](https://developers.openai.com/api/docs/guides/reasoning#controlling-costs):
  transport-specific output-token fields.
- [Anthropic thinking](https://platform.claude.com/docs/en/build-with-claude/extended-thinking):
  manual budget constraints and adaptive-only migration boundary.
- [Anthropic API primer](https://platform.claude.com/docs/en/claude_api_primer):
  temperature and forced-tool restrictions with thinking.

The Luna temperature restriction is an IronCrew policy. OpenAI documents the
Chat Completions tool restriction for GPT-6 Luna. The request regressions cover
both settings without a live provider call. Policy
coverage does not establish availability, output quality, billing, or future
provider compatibility. Opt-in live smoke is tracked by [IC-048](issues/IC-048.md).
