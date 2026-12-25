# IronCrew issue registry

This is the canonical registry for IronCrew engineering findings. Each finding
has a stable page whose frontmatter is the source of truth for status,
priority, area, and title. The registry is generated with
`bun run scripts/issues_registry.ts generate` and verified with
`bun run scripts/issues_registry.ts check`.

- Total findings: 76
- Active findings: 0
- Issued-through marker: [HIGH_WATER_MARK](./HIGH_WATER_MARK)
- Historical audit evidence: [AUDIT_EVIDENCE.md](./AUDIT_EVIDENCE.md)

| ID | Priority | Status | Area | Summary |
|---|---:|---|---|---|
| [IC-001](./IC-001.md) | P1 | Resolved | Replica safety | Owner death lacked a no-takeover replay acceptance gate |
| [IC-002](./IC-002.md) | P1 | Resolved | Replica availability | Replica maintenance database waits are not bounded |
| [IC-003](./IC-003.md) | P1 | Resolved | Run fencing | Local run fence can outlive the PostgreSQL lease deadline |
| [IC-004](./IC-004.md) | P1 | Resolved | Lease configuration | One-second run leases have no heartbeat safety margin |
| [IC-005](./IC-005.md) | P1 | Resolved | Replica cancellation | Owner death during durable cancellation lacks an acceptance gate |
| [IC-006](./IC-006.md) | P2 | Resolved | Replica diagnostics | Unkeyed wrong-owner control lacks a separate-process gate |
| [IC-007](./IC-007.md) | P1 | Resolved | Deployment validation | Railway and OpenShift replica routing lacks platform evidence |
| [IC-008](./IC-008.md) | P1 | Resolved | Distributed conversations | Live conversation control remains process-owned |
| [IC-009](./IC-009.md) | P1 | Resolved | Product evidence | Crew effectiveness evidence is too small for product claims |
| [IC-010](./IC-010.md) | P1 | Resolved | Observability | Execution and storage metrics are incomplete |
| [IC-011](./IC-011.md) | P2 | Resolved | Maintainability | Legacy oversized Rust modules lack a growth ratchet |
| [IC-012](./IC-012.md) | P2 | Resolved | Release governance | Accidental off-main release tags lacked a guard |
| [IC-013](./IC-013.md) | P1 | Resolved | Supply chain | Dependency audit allowed an unsound transitive warning |
| [IC-014](./IC-014.md) | P1 | Resolved | Release security | Release publication lacks a platform-enforced trusted control plane |
| [IC-015](./IC-015.md) | P1 | Resolved | Release automation | Release automation admitted ambiguous tags and non-cascading Docker triggers |
| [IC-016](./IC-016.md) | P1 | Resolved | Replica encryption | Staged HITL key rotation lacks a replica acceptance gate |
| [IC-017](./IC-017.md) | P2 | Resolved | Replica event replay | Durable SSE edge cases lack a separate-process gate |
| [IC-018](./IC-018.md) | P2 | Resolved | Replica capacity | Replica soak lacks retention-boundary steady-state evidence |
| [IC-019](./IC-019.md) | P1 | Resolved | Replica admission | Per-replica admission scope lacks a saturation acceptance gate |
| [IC-020](./IC-020.md) | P1 | Resolved | Replica lifecycle | Cluster-wide admission and drain lifecycle lack acceptance |
| [IC-021](./IC-021.md) | P1 | Resolved | Sandbox integrity | Hook and condition Lua evaluation escapes the crew sandbox |
| [IC-022](./IC-022.md) | P1 | Resolved | Secret handling | Shell tool leaks the process environment to model-controlled commands |
| [IC-023](./IC-023.md) | P1 | Resolved | Runtime limits | Default memory value cap rejects valid task output and fails the run |
| [IC-024](./IC-024.md) | P1 | Resolved | Documentation accuracy | Tool-sandbox documentation misstates http availability |
| [IC-025](./IC-025.md) | P2 | Resolved | Provider fidelity | Structured output is silently dropped by Anthropic and Responses providers |
| [IC-026](./IC-026.md) | P2 | Resolved | Provider fidelity | Image attachments are silently dropped by the Responses provider |
| [IC-027](./IC-027.md) | P2 | Resolved | Egress security | Secret-bearing custom headers survive cross-host redirects |
| [IC-028](./IC-028.md) | P2 | Resolved | Configuration safety | Unknown Lua configuration keys are silently ignored |
| [IC-029](./IC-029.md) | P2 | Resolved | Async discipline | Blocking filesystem and parse work runs on Tokio workers in several paths |
| [IC-030](./IC-030.md) | P2 | Resolved | Orchestration correctness | Foreach total failure does not gate dependent tasks |
| [IC-031](./IC-031.md) | P2 | Resolved | API contract | Store failures are reported as 404 on run read and delete |
| [IC-032](./IC-032.md) | P2 | Resolved | Release governance | Taskfile publish can overwrite signed release images |
| [IC-033](./IC-033.md) | P2 | Resolved | Provider robustness | Provider request timeout is a fixed 120s total deadline |
| [IC-034](./IC-034.md) | P3 | Resolved | Error hygiene | Error responses and provider error paths leak internals or lose status |
| [IC-035](./IC-035.md) | P3 | Resolved | Failure visibility | Silent degradation on malformed tool arguments and failed hooks |
| [IC-036](./IC-036.md) | P2 | Resolved | API hardening | Residual HTTP hardening gaps in proxy trust, timeouts, CORS, and audit coverage |
| [IC-037](./IC-037.md) | P3 | Resolved | Provider maintainability | Provider scaffolding is triplicated and RateLimiter::new can panic |
| [IC-038](./IC-038.md) | P3 | Resolved | Documentation accuracy | Documentation and example drift across nodes, endpoints, and model pins |
| [IC-039](./IC-039.md) | P3 | Resolved | Build hygiene | Build context, dev-dependency comment, and client material housekeeping |
| [IC-040](./IC-040.md) | P2 | Resolved | Maintainability | postgres_store.rs needs domain decomposition |
| [IC-041](./IC-041.md) | P2 | Resolved | Build hygiene | No-default-features build regressed after provider HTTP extraction |
| [IC-042](./IC-042.md) | P2 | Resolved | Dialog robustness | Dialog turns accept blank model replies and burn the turn budget |
| [IC-043](./IC-043.md) | P2 | Resolved | Provider robustness | Non-dialog execution accepts blank final model replies as success |
| [IC-044](./IC-044.md) | P2 | Resolved | Provider compatibility | Provider and model capability rules lack one shared policy |
| [IC-045](./IC-045.md) | P2 | Resolved | Configuration safety | Validate does not evaluate crew construction without effects |
| [IC-046](./IC-046.md) | P2 | Resolved | Usage observability | Token accounting omits reasoning detail and incomplete-attempt coverage |
| [IC-047](./IC-047.md) | P2 | Resolved | Execution budgets | Runs lack a shared token budget across provider requests |
| [IC-048](./IC-048.md) | P2 | Resolved | Provider acceptance | Current builds lack recurring bounded live-provider compatibility smoke |
| [IC-049](./IC-049.md) | P2 | Resolved | Replica acceptance | Replica SSE acceptance races the terminal journal append |
| [IC-050](./IC-050.md) | P2 | Resolved | Evidence integrity | Renovate rewrites receipt-bound canary assembly Dockerfiles |
| [IC-051](./IC-051.md) | P2 | Resolved | Release automation | Renovate refreshes the release base image without its receipt digest |
| [IC-052](./IC-052.md) | P1 | Resolved | Prompt data isolation | Provider error context executes runtime interpolation during recovery |
| [IC-053](./IC-053.md) | P2 | Resolved | Supply chain | Locked TLS dependencies fail the current security advisory gate |
| [IC-054](./IC-054.md) | P3 | Resolved | Toolchain and verification policy | Repository toolchain pins fail the required latest-stable gate |
| [IC-055](./IC-055.md) | P2 | Resolved | CLI scope | Withdrawn historical reader proposal |
| [IC-056](./IC-056.md) | P2 | Resolved | MCP verification | Shared discovery deadline races Python startup in semantic MCP capability acceptance |
| [IC-057](./IC-057.md) | P3 | Resolved | Supply chain | Dependency audit fails because chrono is unmaintained |
| [IC-058](./IC-058.md) | P3 | Resolved | Toolchain and verification policy | Repository toolchain pins fail the required latest-stable gate after Rust 1.100.0 |
| [IC-059](./IC-059.md) | P2 | Resolved | Toolchain and verification policy | Pre-push gate outlives the SSH push session, so a passing gate cannot complete the push |
| [IC-060](./IC-060.md) | P3 | Resolved | Toolchain and verification policy | Pre-push gate does not deny Rust warnings as CI does |
| [IC-061](./IC-061.md) | P2 | Resolved | MCP tool integrity | MCP discovery silently overwrites ambiguous tool identities |
| [IC-062](./IC-062.md) | P1 | Resolved | Outbound network policy | SSRF guard accepts bracketed IPv6 literals for private and loopback targets |
| [IC-063](./IC-063.md) | P1 | Resolved | Agent tool authorization | Tool dispatch does not enforce the per-agent tool grant |
| [IC-064](./IC-064.md) | P2 | Resolved | Orchestration conditions | Task JSON output overwrites engine fields in the condition context |
| [IC-065](./IC-065.md) | P2 | Resolved | Orchestration conditions | Task output is interpolated into condition Lua source |
| [IC-066](./IC-066.md) | P2 | Resolved | Agent filesystem policy | Agent write floor permits state, credential-named, and workflow paths |
| [IC-067](./IC-067.md) | P2 | Resolved | Lua sandbox | Lua sandboxes load precompiled bytecode |
| [IC-068](./IC-068.md) | P2 | Resolved | Lua resource limits | Lua time limits do not bound C library calls and conditions block Tokio workers |
| [IC-069](./IC-069.md) | P3 | Resolved | Provider HTTP bounds | Provider SSE line buffer rescans unterminated lines quadratically |
| [IC-070](./IC-070.md) | P3 | Resolved | Tool resource limits | Template rendering has no CPU or time bound |
| [IC-071](./IC-071.md) | P3 | Resolved | Task interpolation | Documented result interpolation paths resolve to empty strings |
| [IC-072](./IC-072.md) | P3 | Resolved | Run events | Recovered tasks and their error handlers emit no terminal task events |
| [IC-073](./IC-073.md) | P2 | Resolved | Tool resource limits | Template worker has no memory bound |
| [IC-074](./IC-074.md) | P3 | Resolved | Tool resource limits | Template rendering fails immediately when four renders are active |
| [IC-075](./IC-075.md) | P1 | Resolved | Prompt configuration | Lua environment access also grants prompt interpolation |
| [IC-076](./IC-076.md) | P1 | Resolved | Task execution | Foreach items are interpreted as prompt expressions |
