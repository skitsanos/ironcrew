# Unreleased

## Breaking changes to task prompts

- **IC-075.** Flows upgrading from 5.0.5 that use `${env.NAME}` must set
  `IRONCREW_PROMPT_ENV_ALLOWLIST` explicitly. The default is empty.
  Review the names used in task descriptions, expected outputs and contexts.
  List only values suitable for every flow and model provider in the process.
  Keep Lua permissions in `IRONCREW_ENV_ALLOWLIST`. A name used by both
  features needs both grants. Provider credential discovery is unchanged.
- **IC-076.** Sequential and parallel foreach tasks now treat decoded items
  as literal data. Move intentional expressions into the original task
  description instead of embedding them in item strings. The processing
  line also preserves the literal value.

For example, to make a public region available in both places while keeping
a feature flag available only to Lua, set these process variables before
starting `run` or `serve`.

```sh
export IRONCREW_ENV_ALLOWLIST=APP_REGION,FEATURE_FLAGS
export IRONCREW_PROMPT_ENV_ALLOWLIST=APP_REGION
```

[Task expressions](../tasks.md) still apply to text assembled by Lua
before task registration. Review how flows handle external input there.
