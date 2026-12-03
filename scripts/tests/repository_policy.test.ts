import { describe, expect, test } from "bun:test";
import { mkdtemp, rm, stat, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { validatePlainMappingKeys } from "../validate_skills";

const repository = join(import.meta.dir, "../..");

function isolatedGitEnvironment(excluded: string[] = []) {
  const excludedKeys = new Set(excluded);
  return Object.fromEntries(
    Object.entries(process.env).filter(
      ([key]) => !key.startsWith("GIT_") && !excludedKeys.has(key),
    ),
  );
}

const trustedReleaseActions = new Set([
  "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1",
  "actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9",
  "actions/download-artifact@9000827ccba6bdab643e8b6fd33ac0654aef8333",
  "anchore/sbom-action@dfcb83b97731532d72be422cbc51ee64adb6fd56",
  "docker/login-action@8aa5831fb8d48d8f76594c7ddde61ae58019f550",
  "docker/setup-buildx-action@f87e5991a6d7451dcb8d9637bfbc97413f497069",
  "docker/setup-qemu-action@99012661954931238ded8c8b007157a8430204e1",
  "dtolnay/rust-toolchain@df2a88e9fe4098bad09cb42c3dec7187f15861fc",
  "sigstore/cosign-installer@881c63bd87e38389154debd8331404ce7ca8a3ab",
  "Swatinem/rust-cache@d1527c8f67ef9af357290475d4af4b0fab8f12e0",
]);

describe("repository integration policy", () => {
  test("skill metadata rejects duplicate mapping keys before YAML parsing", () => {
    const source = "name: first\ndescription: valid\nname: shadowed\n";
    expect(validatePlainMappingKeys(source, 0)).toEqual([
      "line 3 duplicates mapping key 'name'",
    ]);
  });

  test("CI retains pull-request coverage and least privilege", async () => {
    const source = await Bun.file(join(repository, ".github/workflows/ci.yml")).text();
    const workflow = Bun.YAML.parse(source) as {
      on: {
        push: { branches: string[] };
        pull_request: { branches: string[] };
      };
      permissions: Record<string, string>;
    };

    expect(workflow.on.push.branches).toEqual(["main", "develop"]);
    expect(workflow.on.pull_request.branches).toEqual(["main", "develop"]);
    expect(workflow.permissions).toEqual({ contents: "read" });
  });

  test("CI runs the repository policy and workflow lint", async () => {
    const source = await Bun.file(join(repository, ".github/workflows/ci.yml")).text();
    const workflow = Bun.YAML.parse(source) as {
      jobs: Record<string, {
        env?: Record<string, string>;
        steps: Array<{
          name?: string;
          uses?: string;
          run?: string;
          with?: Record<string, unknown>;
          env?: Record<string, string>;
        }>;
      }>;
    };
    const policy = workflow.jobs["repository-policy"];
    expect(policy).toBeDefined();
    expect(
      policy.steps.some(
        (step) =>
          step.uses ===
            "oven-sh/setup-bun@0c5077e51419868618aeaa5fe8019c62421857d6" &&
          step.with?.["bun-version"] === "latest",
      ),
    ).toBeTrue();
    expect(
      policy.steps.find(
        (step) =>
          step.uses ===
          "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1",
      )?.with,
    ).toEqual({ "fetch-depth": 0 });
    for (const job of Object.values(workflow.jobs)) {
      for (const step of job.steps) {
        if (step.uses) {
          expect(step.uses).toMatch(/@[0-9a-f]{40}$/);
        }
      }
    }
    const registry = policy.steps.find(
      (step) => step.name === "Validate issue registry against trusted history",
    );
    expect(registry).toBeDefined();
    expect(policy.env?.IRONCREW_POLICY_BASE_SHA).toBe(
      "${{ github.event.pull_request.base.sha || github.event.before }}",
    );
    const commands = policy.steps.map((step) => step.run ?? "").join("\n");
    expect(commands).toContain("python3 -B scripts/check_module_size.py");
    expect(commands).toContain(
      "python3 -B -m unittest discover -s scripts/tests -p 'test_*.py'",
    );
    expect(commands).toContain("bun run scripts/validate_skills.ts");
    expect(commands).toContain("bun run scripts/issues_registry.ts check");
    expect(commands).toContain("bun test scripts/tests/*.test.ts");
    expect(commands).toContain("bun run scripts/check_worktree.ts");
    expect(commands).toContain("bun install --frozen-lockfile --cwd=examples/chat-ui");
    expect(commands).toContain(
      "bun build examples/chat-ui/src/index.html --outdir=/tmp/ironcrew-chat-ui",
    );
    expect(commands).toMatch(/actionlint"? \.github\/workflows\/\*\.yml/);
  });

  test("the tracked pre-push hook mirrors every locally reproducible CI job", async () => {
    const hook = await Bun.file(join(repository, ".githooks/pre-push")).text();
    const guard = await Bun.file(join(repository, "scripts/pre-push-check.sh")).text();
    const refresh = await Bun.file(
      join(repository, "scripts/refresh-develop-dependencies.sh"),
    ).text();
    const taskfile = await Bun.file(join(repository, "Taskfile.yaml")).text();

    expect((await stat(join(repository, ".githooks/pre-push"))).mode & 0o111).not.toBe(0);
    expect((await stat(join(repository, "scripts/pre-push-check.sh"))).mode & 0o111).not.toBe(0);
    expect(
      (await stat(join(repository, "scripts/refresh-develop-dependencies.sh"))).mode & 0o111,
    ).not.toBe(0);
    expect(hook).toContain('scripts/gate_receipt.ts" verify-push');
    expect(guard).toContain('scripts/gate_receipt.ts" write');
    expect(taskfile).toContain("core.hooksPath .githooks");
    expect(taskfile).toContain("./scripts/pre-push-check.sh");
    expect(taskfile).toContain("./scripts/refresh-develop-dependencies.sh");
    expect(guard).toContain("./scripts/refresh-develop-dependencies.sh");
    expect(guard).toContain("git rev-parse --local-env-vars");
    expect(guard).toContain('unset "$git_environment_name"');
    expect(refresh).toContain("latest immutable GitHub Action releases");
    expect(refresh).toContain('Path(".github/workflows").glob("*.yml")');
    expect(refresh).toContain('["git", "ls-remote", "--tags", remote]');
    expect(refresh).toContain('["git", "ls-remote", remote, "refs/heads/master"]');
    expect(refresh).toContain('if version != sys.argv[1]:');
    expect(guard).not.toContain('require_exact_version "Bun"');
    expect(guard).toContain('require_exact_version "Rust" "$expected_rust"');
    expect(guard).toContain('require_exact_version "Cargo" "$expected_rust"');
    expect(guard).toContain('require_exact_version "cargo-audit" "$expected_audit"');
    expect(guard).toContain('require_exact_version "actionlint" "$expected_actionlint"');
    expect(refresh).toContain('bun upgrade --stable');
    expect(refresh).toContain('rustup update stable --no-self-update');
    expect(refresh).toContain('cargo upgrade --incompatible --exclude sse-stream');
    expect(refresh).toContain('cargo outdated --root-deps-only --ignore sse-stream --exit-code 1');
    expect(refresh).toContain('bun update --latest --cwd="$repo_root/examples/chat-ui"');
    expect(guard).toContain("at least 4 GiB of free disk");
    expect(guard).toContain("export CARGO_INCREMENTAL=0");
    expect(guard).toContain("export CARGO_PROFILE_DEV_DEBUG=0");

    for (const command of [
      "python3 -B scripts/check_module_size.py",
      "python3 -B -m unittest discover -s scripts/tests -p 'test_*.py'",
      "bun run scripts/validate_skills.ts",
      "bun run scripts/issues_registry.ts check",
      "bun test scripts/tests/*.test.ts",
      "actionlint .github/workflows/*.yml",
      "bun run scripts/check_worktree.ts",
      "bun install --frozen-lockfile",
      "bun build",
      "cargo fmt --all -- --check",
      "cargo build --no-default-features",
      "cargo clippy --all-targets -- -D warnings",
      "cargo test --all-targets",
      "cargo test --doc",
      "cargo audit --deny warnings",
      "cargo build --locked --bin ironcrew",
      "./scripts/check-lua-examples.sh",
      "python3 -m unittest discover -s evaluations/crew-effectiveness -p 'test_*.py'",
      "cargo build --release --locked",
    ]) {
      expect(guard).toContain(command);
    }

    expect(guard).toContain("evaluations/crew-effectiveness/evaluate.py");
    expect(guard).toContain("IRONCREW_TEST_PG_URL");
    expect(guard).toContain('bun --no-env-file run scripts/check-postgres.ts --check-only');
    expect(guard).toContain('run "PostgreSQL floor/latest integration tests" bun --no-env-file run scripts/check-postgres.ts');
    expect(guard.indexOf("scripts/check-postgres.ts --check-only")).toBeLessThan(
      guard.indexOf('run "Rust all-target tests"'),
    );
    expect(guard).toContain("env -u IRONCREW_TEST_PG_URL -u IRONCREW_TEST_PG_FLOOR_URL cargo test --all-targets");
    expect(guard).toContain("evaluations/replica-soak/soak.py");
    expect(guard).not.toContain("PostgreSQL integration not run");
    expect(guard).toContain("GitHub CI remains authoritative for macOS, Windows");
  });

  test("the PostgreSQL support floor is consistent across runtime, docs, and CI", async () => {
    const runtime = await Bun.file(join(repository, "src/engine/pg_runtime.rs")).text();
    const floor = runtime.match(/MINIMUM_POSTGRES_MAJOR: u32 = (\d+);/)?.[1];
    expect(floor).toBe("17");
    for (const doc of ["docs/storage.md", "docs/cli.md", "docs/cloud-deployment.md", "AGENTS.md"]) {
      const text = await Bun.file(join(repository, doc)).text();
      expect(text).toContain(`PostgreSQL ${floor}+`);
      expect(text).not.toMatch(/PostgreSQL 1[0-6]\+/);
    }
    const ci = Bun.YAML.parse(await Bun.file(join(repository, ".github/workflows/ci.yml")).text()) as {
      jobs: Record<string, {
        name: string;
        env: Record<string, string>;
        services: Record<string, { image: string; ports: string[] }>;
        steps: Array<{ run?: string; uses?: string; with?: Record<string, string> }>;
      }>;
    };
    const job = ci.jobs["postgres-integration"];
    expect(job.name).toBe("PostgreSQL integration");
    expect(job.services["postgres-floor"].image).toBe(`postgres:${floor}`);
    expect(job.services.postgres.image).toBe("postgres:latest");
    expect(job.services["postgres-floor"].ports).toEqual(["5433:5432"]);
    expect(job.services.postgres.ports).toEqual(["5432:5432"]);
    expect(new URL(job.env.IRONCREW_TEST_PG_FLOOR_URL).port).toBe("5433");
    expect(new URL(job.env.IRONCREW_TEST_PG_URL).port).toBe("5432");
    expect(job.steps.filter((step) => step.run === "bun --no-env-file run scripts/check-postgres.ts")).toHaveLength(1);
    expect(job.steps.some((step) => step.uses?.startsWith("oven-sh/setup-bun@") &&
      step.with?.["bun-version"] === "latest")).toBeTrue();
  });

  test("worktree validation covers untracked, staged, and committed whitespace", async () => {
    const fixture = await mkdtemp(join(tmpdir(), "ironcrew-worktree-policy-"));
    const checker = join(repository, "scripts/check_worktree.ts");
    const emptyGitConfig = join(fixture, "empty.gitconfig");
    const gitEnvironment = isolatedGitEnvironment(["IRONCREW_POLICY_BASE_SHA"]);
    gitEnvironment.GIT_CONFIG_NOSYSTEM = "1";
    gitEnvironment.GIT_CONFIG_GLOBAL = emptyGitConfig;

    async function check(extraEnvironment: Record<string, string> = {}): Promise<number> {
      return await Bun.spawn(["bun", "run", checker, fixture], {
        cwd: fixture,
        env: { ...gitEnvironment, ...extraEnvironment },
        stdout: "ignore",
        stderr: "ignore",
      }).exited;
    }

    async function git(...args: string[]): Promise<number> {
      return await Bun.spawn(["git", ...args], {
        cwd: fixture,
        env: gitEnvironment,
        stdout: "ignore",
        stderr: "ignore",
      }).exited;
    }

    async function head(): Promise<string> {
      const process = Bun.spawn(["git", "rev-parse", "HEAD"], {
        cwd: fixture,
        env: gitEnvironment,
        stdout: "pipe",
        stderr: "ignore",
      });
      const output = await new Response(process.stdout).text();
      expect(await process.exited).toBe(0);
      return output.trim();
    }

    try {
      await writeFile(emptyGitConfig, "");
      expect(await git("init", "-b", "main")).toBe(0);
      expect(await git("config", "user.name", "IronCrew Policy Test")).toBe(0);
      expect(await git("config", "user.email", "policy-test@invalid.example")).toBe(0);
      await writeFile(join(fixture, "new.md"), "clean\n");
      expect(await check()).toBe(0);

      await writeFile(join(fixture, "new.md"), "trailing space \n");
      expect(await check()).not.toBe(0);

      expect(await git("add", "new.md")).toBe(0);
      expect(await check()).not.toBe(0);

      await writeFile(join(fixture, "new.md"), "clean\n");
      expect(await git("add", "new.md")).toBe(0);
      expect(await git("commit", "-m", "clean baseline")).toBe(0);
      const trustedBase = await head();
      expect(await check({ IRONCREW_POLICY_BASE_SHA: trustedBase })).toBe(0);

      await writeFile(join(fixture, "committed.md"), "committed trailing space \n");
      expect(await git("add", "committed.md")).toBe(0);
      expect(await git("commit", "-m", "bad committed whitespace")).toBe(0);
      expect(await check({ IRONCREW_POLICY_BASE_SHA: trustedBase })).not.toBe(0);
      expect(await check({
        IRONCREW_POLICY_BASE_SHA: trustedBase,
        GIT_CONFIG_COUNT: "1",
        GIT_CONFIG_KEY_0: "core.whitespace",
        GIT_CONFIG_VALUE_0: "-trailing-space",
      })).not.toBe(0);
    } finally {
      await rm(fixture, { recursive: true, force: true });
    }
  });

  test("CI pins Rust and preserves the exact all-target gates", async () => {
    const source = await Bun.file(join(repository, ".github/workflows/ci.yml")).text();
    const manifest = await Bun.file(join(repository, "Cargo.toml")).text();
    const toolchain = await Bun.file(join(repository, "rust-toolchain.toml")).text();
    const dockerfile = await Bun.file(join(repository, "Dockerfile")).text();
    const release = await Bun.file(
      join(repository, ".github/workflows/release.yml"),
    ).text();
    expect(source).not.toContain("dtolnay/rust-toolchain@stable");

    type RustWorkflow = {
      jobs: Record<string, {
        steps: Array<{ uses?: string; run?: string; with?: { toolchain?: string } }>;
      }>;
    };
    const workflow = Bun.YAML.parse(source) as RustWorkflow;
    const commands = workflow.jobs["rust-default"].steps
      .map((step) => step.run ?? "")
      .join("\n");
    expect(commands).toContain("cargo fmt --all -- --check");
    expect(commands).toContain("cargo build --no-default-features");
    expect(commands).toContain("cargo clippy --all-targets -- -D warnings");
    expect(commands).toContain("cargo test --all-targets");
    expect(commands).toContain("cargo test --doc");
    expect(
      source.match(
        /dtolnay\/rust-toolchain@df2a88e9fe4098bad09cb42c3dec7187f15861fc/g,
      ),
    ).toHaveLength(8);
    expect(manifest).toContain('rust-version = "1.100.1"');
    expect(toolchain).toContain('channel = "1.100.1"');
    expect(toolchain).toContain('components = ["clippy", "rustfmt"]');
    // The builder tag must mirror rust-version; Renovate may additionally pin
    // the tag to an immutable image digest (config:best-practices).
    expect(dockerfile).toMatch(
      /^FROM rust:1\.100\.1-bookworm(@sha256:[0-9a-f]{64})? AS builder$/m,
    );
    expect(release).toContain(
      "dtolnay/rust-toolchain@df2a88e9fe4098bad09cb42c3dec7187f15861fc # 1.100.1",
    );
    expect(release).toContain(
      "anchore/sbom-action@dfcb83b97731532d72be422cbc51ee64adb6fd56 # v0.24.4",
    );

    const liveSmoke = await Bun.file(join(repository, ".github/workflows/live-smoke.yml")).text();
    for (const [yaml, count] of [[source, 8], [release, 1], [liveSmoke, 1]] as const) {
      const { jobs } = Bun.YAML.parse(yaml) as RustWorkflow;
      const rustSteps = Object.values(jobs)
        .flatMap((job) => job.steps)
        .filter((step) => step.uses?.startsWith("dtolnay/rust-toolchain@"));
      expect(rustSteps).toHaveLength(count);
      for (const step of rustSteps) {
        expect(step.uses).toBe("dtolnay/rust-toolchain@df2a88e9fe4098bad09cb42c3dec7187f15861fc");
        expect(step.with?.toolchain).toBe("1.100.1");
      }
    }
  });

  test("dependency audit warnings fail closed and the fixed transitive stays selected", async () => {
    const workflow = await Bun.file(join(repository, ".github/workflows/ci.yml")).text();
    const lockfile = await Bun.file(join(repository, "Cargo.lock")).text();

    expect(workflow).toContain("cargo audit --deny warnings");
    expect(workflow).toContain("cargo-audit --version 0.23.0 --locked");
    expect(lockfile).toContain('name = "event-listener"\nversion = "5.4.2"');
    expect(lockfile).not.toContain('name = "event-listener"\nversion = "5.4.1"');
  });

  test("chrono and its temporary audit exception stay out of the dependency graph (IC-057)", async () => {
    const config = Bun.TOML.parse(
      await Bun.file(join(repository, ".cargo/audit.toml")).text(),
    ) as { advisories?: { ignore?: string[] } };
    const lockfile = Bun.TOML.parse(
      await Bun.file(join(repository, "Cargo.lock")).text(),
    ) as { package: Array<{ name: string }> };

    expect(config.advisories?.ignore ?? []).toEqual([]);
    expect(lockfile.package.some((pkg) => pkg.name === "chrono")).toBe(false);
  });

  test("IronCrew code reads and writes timestamps without chrono (IC-057)", async () => {
    const offenders: string[] = [];
    for (const directory of ["src", "tests", "benches", "examples"]) {
      for await (const path of new Bun.Glob(`${directory}/**/*.rs`).scan(repository)) {
        const text = await Bun.file(join(repository, path)).text();
        if (/\bchrono::|\buse\s+chrono\b|\bextern\s+crate\s+chrono\b/.test(text)) {
          offenders.push(path);
        }
      }
    }
    const manifest = Bun.TOML.parse(
      await Bun.file(join(repository, "Cargo.toml")).text(),
    ) as Record<string, Record<string, unknown> | undefined>;

    expect(offenders).toEqual([]);
    for (const table of ["dependencies", "dev-dependencies", "build-dependencies"]) {
      expect(Object.keys(manifest[table] ?? {})).not.toContain("chrono");
    }
  });

  test("Renovate consolidates latest dependency and immutable pin refreshes", async () => {
    const renovate = await Bun.file(join(repository, "renovate.json")).json() as {
      extends: string[];
      baseBranchPatterns: string[];
      useBaseBranchConfig: string;
      minimumReleaseAge: string;
      prConcurrentLimit: number;
      prHourlyLimit: number;
      packageRules: Array<Record<string, unknown>>;
    };

    expect(renovate.extends).toEqual(["config:best-practices"]);
    expect(renovate.baseBranchPatterns).toEqual(["develop"]);
    // Hosted Renovate reads config from the default branch, main. Merging the
    // develop config applies develop-only Renovate changes before release.
    expect(renovate.useBaseBranchConfig).toBe("merge");
    expect(renovate.minimumReleaseAge).toBe("0 days");
    expect(renovate.prConcurrentLimit).toBe(1);
    expect(renovate.prHourlyLimit).toBe(1);
    expect(renovate.packageRules).toContainEqual(
      expect.objectContaining({
        groupName: "dependency refresh",
        groupSlug: "dependency-refresh",
      }),
    );
  });

  test("the release documents one strict current MCP revision", async () => {
    const lifecycle = await Bun.file(join(repository, "src/mcp/lifecycle.rs")).text();
    const tools = await Bun.file(join(repository, "docs/tools.md")).text();
    const releaseSkill = await Bun.file(
      join(repository, ".agents/skills/release-ironcrew/SKILL.md"),
    ).text();

    expect(lifecycle).toContain("ProtocolVersion::V_2026_07_28");
    expect(tools).toMatch(/latest published MCP\s+specification/);
    expect(releaseSkill).toContain("official MCP specification index");
    expect(releaseSkill).toContain("supports only that revision");
  });

  test("public release examples follow the Cargo package version", async () => {
    const manifest = await Bun.file(join(repository, "Cargo.toml")).text();
    const version = manifest.match(/^version = "([^"]+)"$/m)?.[1];
    expect(version).toBeDefined();

    const lockfile = await Bun.file(join(repository, "Cargo.lock")).text();
    expect(lockfile).toContain(`name = "ironcrew"\nversion = "${version}"`);
    const readme = await Bun.file(join(repository, "README.md")).text();
    expect(readme).toContain(`docs/releases/v${version}.md`);
    const notes = await Bun.file(join(repository, `docs/releases/v${version}.md`)).text();
    expect(notes).toStartWith(`# IronCrew ${version}\n`);
    for (const name of ["tools", "providers"]) {
      const source = await Bun.file(join(repository, `docs/${name}.md`)).text();
      expect(source).toContain(`v${version}`);
    }

    const rest = await Bun.file(join(repository, "docs/rest-api.md")).text();
    const cloud = await Bun.file(join(repository, "docs/cloud-deployment.md")).text();
    const openshift = await Bun.file(join(repository, "deploy/openshift.yaml")).text();
    expect(rest.match(new RegExp(`"version": "${version}"`, "g"))).toHaveLength(3);
    expect(cloud).toContain(`docker.io/skitsanos/ironcrew:${version}`);
    expect(openshift).toContain(`docker.io/skitsanos/ironcrew:${version}`);
  });

  test("latest-stable PostgreSQL process and soak gates remain in CI", async () => {
    const source = await Bun.file(join(repository, ".github/workflows/ci.yml")).text();
    const renovate = await Bun.file(join(repository, "renovate.json")).json() as {
      packageRules: Array<Record<string, unknown>>;
    };
    const agents = await Bun.file(join(repository, "AGENTS.md")).text();
    const soakGuide = await Bun.file(
      join(repository, "evaluations/replica-soak/README.md"),
    ).text();
    const storeTest = await Bun.file(
      join(repository, "tests/postgres_store_test.rs"),
    ).text();
    const workflow = Bun.YAML.parse(source) as {
      jobs: Record<string, {
        services?: Record<string, { image?: string }>;
        steps: Array<{ run?: string }>;
      }>;
    };
    const postgres = workflow.jobs["postgres-integration"];
    expect(postgres.services?.postgres.image).toBe("postgres:latest");
    expect(renovate.packageRules.filter((rule) => rule.enabled === false)).toEqual([]);
    expect(renovate.packageRules.filter((rule) => rule.pinDigests === false)).toEqual([
      {
        description: "Keep disposable PostgreSQL CI on the moving latest-stable image",
        matchManagers: ["github-actions"],
        matchDatasources: ["docker"],
        matchPackageNames: ["postgres"],
        matchFileNames: [".github/workflows/ci.yml"],
        pinDigests: false,
      },
    ]);
    const commands = postgres.steps.map((step) => step.run ?? "").join("\n");
    expect(commands).toContain("bun --no-env-file run scripts/check-postgres.ts");
    expect(commands).toContain("evaluations/replica-soak/soak.py");
    expect(commands).toContain("-s evaluations/replica-lifecycle");
    expect(agents).toContain("Pull the moving `postgres:latest` tag");
    expect(agents).toContain("latest stable release");
    expect(agents).toContain("Never run a global Docker system, image, builder");
    expect(soakGuide).toContain("docker pull postgres:latest");
    expect(soakGuide).toContain("docker run --rm -d");
    expect(soakGuide).toContain("ironcrew_pg_container_id=$(docker run");
    expect(soakGuide).toContain('docker stop "$ironcrew_pg_container_id"');
    expect(soakGuide).toContain('docker inspect "$ironcrew_pg_container_id"');
    expect(storeTest).toContain("docker pull postgres:latest");
    expect(storeTest).not.toContain("postgres:15");
    for (const name of ["check-ironcrew", "resolve-ironcrew-issue"]) {
      const skill = await Bun.file(join(repository, `.agents/skills/${name}/SKILL.md`)).text();
      expect(skill).toContain("postgres:latest");
      expect(skill).not.toContain("disposable PostgreSQL 15");
    }
  });

  test("Lua validation includes the platform-canary runtime smoke", async () => {
    const luaGate = await Bun.file(
      join(repository, "scripts/check-lua-examples.sh"),
    ).text();
    const canaryGuide = await Bun.file(
      join(repository, "evaluations/platform-canary/README.md"),
    ).text();

    expect(luaGate).toContain("evaluations/platform-canary/runtime_smoke.py");
    expect(luaGate).toContain('"flows_executed":4');
    expect(luaGate).toContain('validate --evaluate "$flow"');
    expect(luaGate).toContain("examples/providers/*.lua");
    expect(luaGate).toContain("examples/agent-as-tool");
    expect(luaGate).toContain("examples/config-lua");
    expect(luaGate).toContain("examples/conversation");
    expect(canaryGuide).toContain("Static Lua validation does not execute");
  });

  test("OpenShift dual-stack policy avoids rejected IPv4-mapped exclusions", async () => {
    const manifest = await Bun.file(join(repository, "deploy/openshift.yaml")).text();
    const cloudGuide = await Bun.file(
      join(repository, "docs/cloud-deployment.md"),
    ).text();

    expect(manifest).toContain('cidr: "::/0"');
    expect(manifest).not.toContain('::ffff:0:0/96');
    expect(manifest).toContain("kubernetes.io/metadata.name: openshift-dns");
    expect(manifest.match(/port: 5353/g)).toHaveLength(2);
    expect(cloudGuide).toContain("UDP/TCP 53 and 5353 in `openshift-dns`");
    expect(cloudGuide).not.toContain(
      "\nIRONCREW_INSTANCE_ID=${{RAILWAY_REPLICA_ID}}\nIRONCREW_STORE=postgres",
    );
    expect(cloudGuide).toContain(
      "Railway injects `RAILWAY_REPLICA_ID` only into each running replica",
    );
  });

  test("journal write timing stays explicit across deployment and canary contracts", async () => {
    const [manifest, canaryConfig, configContract, canaryGuide, cliGuide] = await Promise.all([
      Bun.file(join(repository, "deploy/openshift.yaml")).text(),
      Bun.file(join(repository, "evaluations/platform-canary/canary_config.py")).text(),
      Bun.file(join(repository, "evaluations/platform-canary/config_contract.py")).text(),
      Bun.file(join(repository, "evaluations/platform-canary/README.md")).text(),
      Bun.file(join(repository, "docs/cli.md")).text(),
    ]);

    expect(manifest).toMatch(
      /- name: IRONCREW_EVENT_JOURNAL_WRITE_TIMEOUT_MS\n\s+value: "5000"/,
    );
    expect(canaryConfig).toContain(
      '("IRONCREW_EVENT_JOURNAL_WRITE_TIMEOUT_MS", "5000")',
    );
    expect(configContract).toContain('"IRONCREW_EVENT_JOURNAL_WRITE_TIMEOUT_MS"');
    expect(canaryGuide).toContain("not the application's 1500 ms default");
    expect(cliGuide).toContain("flush/terminal acknowledgement is bounded by `3W + 650 ms`");
  });

  test("sole-owner issue requests dispatch only fixed trusted workflows", async () => {
    const source = await Bun.file(
      join(repository, ".github/workflows/release-request.yml"),
    ).text();
    const workflow = Bun.YAML.parse(source) as {
      on: { issues: { types: string[] } };
      permissions: Record<string, string>;
      concurrency: { group: string; "cancel-in-progress": boolean };
      jobs: Record<string, {
        if?: string;
        needs?: string;
        "timeout-minutes"?: number;
        env?: Record<string, string>;
        outputs?: Record<string, string>;
        permissions?: Record<string, string>;
        steps: Array<{
          name?: string;
          if?: string;
          uses?: string;
          run?: string;
          env?: Record<string, string>;
          with?: Record<string, string | boolean>;
        }>;
      }>;
    };

    expect(Object.keys(workflow.on)).toEqual(["issues"]);
    expect(workflow.on.issues.types).toEqual(["labeled"]);
    expect(workflow.permissions).toEqual({});
    expect(workflow.concurrency).toEqual({
      group: "release-request-${{ github.event.issue.number }}",
      "cancel-in-progress": false,
    });
    expect(workflow.jobs.guard.permissions).toEqual({
      contents: "read",
      issues: "read",
    });
    expect(workflow.jobs.guard["timeout-minutes"]).toBe(5);
    expect(workflow.jobs.guard.outputs).toEqual({
      relevant: "${{ steps.request.outputs.relevant }}",
      target: "${{ steps.request.outputs.target }}",
      tag: "${{ steps.request.outputs.tag }}",
      mode: "${{ steps.request.outputs.mode }}",
    });
    expect(workflow.jobs.guard.steps[0]?.env).toEqual({
      EVENT_ACTION: "${{ github.event.action }}",
      DEFAULT_BRANCH: "${{ github.event.repository.default_branch }}",
    });
    const guardCommands = workflow.jobs.guard.steps
      .map((step) => step.run ?? "")
      .join("\n");
    expect(guardCommands).toContain('test "$GITHUB_EVENT_NAME" = issues');
    expect(guardCommands).toContain('test "$EVENT_ACTION" = labeled');
    expect(guardCommands).toContain('test "$DEFAULT_BRANCH" = main');
    expect(guardCommands).toContain('test "$GITHUB_REF" = refs/heads/main');
    expect(guardCommands).toContain(
      "$GITHUB_REPOSITORY/.github/workflows/release-request.yml@refs/heads/main",
    );
    expect(guardCommands).toContain('test "$GITHUB_WORKFLOW_SHA" = "$GITHUB_SHA"');
    expect(guardCommands).toContain("scripts/validate_release_request.py");
    expect(guardCommands).toContain('--actor "$GITHUB_ACTOR"');
    expect(guardCommands).toContain('--triggering-actor "$TRIGGERING_ACTOR"');
    expect(guardCommands).toContain("--owner skitsanos");
    const requestStep = workflow.jobs.guard.steps.find(
      (step) => step.name === "Validate exact issue request",
    );
    expect(requestStep?.env).toEqual({
      TRIGGERING_ACTOR: "${{ github.triggering_actor }}",
    });
    const checkout = workflow.jobs.guard.steps.find((step) => step.uses);
    expect(checkout?.uses).toBe(
      "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1",
    );
    expect(checkout?.with).toEqual({
      "persist-credentials": false,
      ref: "${{ github.sha }}",
    });

    const dispatch = workflow.jobs.dispatch;
    expect(dispatch.needs).toBe("guard");
    expect(dispatch.if).toBe("needs.guard.outputs.relevant == 'true'");
    expect(dispatch["timeout-minutes"]).toBe(5);
    expect(dispatch.permissions).toEqual({ contents: "write" });
    expect(dispatch.env).toEqual({
      RELEASE_TAG: "${{ needs.guard.outputs.tag }}",
      RELEASE_MODE: "${{ needs.guard.outputs.mode }}",
    });
    expect(dispatch.steps).toHaveLength(2);
    expect(dispatch.steps.every((step) => !step.uses)).toBeTrue();
    expect(dispatch.steps.every((step) => step.env?.GH_TOKEN === "${{ github.token }}"))
      .toBeTrue();
    const release = dispatch.steps[0];
    expect(release?.if).toBe("needs.guard.outputs.target == 'release'");
    expect(release?.run?.trim()).toBe(
      'gh api --method POST "repos/${GITHUB_REPOSITORY}/dispatches" \\\n' +
        "  -f event_type=ironcrew_release_v1 \\\n" +
        '  -f "client_payload[tag]=${RELEASE_TAG}" \\\n' +
        '  -f "client_payload[mode]=${RELEASE_MODE}"',
    );
    const docker = dispatch.steps[1];
    expect(docker?.if).toBe("needs.guard.outputs.target == 'docker'");
    expect(docker?.run?.trim()).toBe(
      'gh api --method POST "repos/${GITHUB_REPOSITORY}/dispatches" \\\n' +
        "  -f event_type=ironcrew_docker_publish_v1 \\\n" +
        '  -f "client_payload[tag]=${RELEASE_TAG}" \\\n' +
        '  -f "client_payload[mode]=${RELEASE_MODE}"',
    );
    expect(source).not.toContain("secrets.");
    expect(source).not.toContain("issues: write");
    expect(source).not.toContain("workflow_dispatch");
    expect(source).not.toContain("gh release");
    expect(source).not.toContain("docker build");
    expect(source).not.toContain("docker push");
  });

  test("release receipt base image matches the runtime Dockerfile", async () => {
    const workflowSource = await Bun.file(
      join(repository, ".github/workflows/release.yml"),
    ).text();
    const workflow = Bun.YAML.parse(workflowSource) as {
      env: {
        BASE_IMAGE_REFERENCE: string;
        BASE_IMAGE_INDEX_DIGEST: string;
      };
    };
    const dockerfile = await Bun.file(
      join(repository, "docker/runtime.Dockerfile"),
    ).text();
    const baseLines = dockerfile
      .split("\n")
      .map((line) => line.trim())
      .filter((line) => line.startsWith("FROM "));

    expect(baseLines).toEqual([
      `FROM ${workflow.env.BASE_IMAGE_REFERENCE}@${workflow.env.BASE_IMAGE_INDEX_DIGEST}`,
    ]);
  });

  test("release workflow gates builds and scopes publication authority", async () => {
    const source = await Bun.file(
      join(repository, ".github/workflows/release.yml"),
    ).text();
    const workflow = Bun.YAML.parse(source) as {
      on: { repository_dispatch: { types: string[] } };
      permissions: Record<string, string>;
      concurrency: { group: string; "cancel-in-progress": boolean };
      jobs: Record<string, {
        if?: string;
        needs?: string | string[];
        environment?: string;
        env?: Record<string, string>;
        outputs?: Record<string, string>;
        permissions?: Record<string, string>;
        steps: Array<{
          name?: string;
          uses?: string;
          run?: string;
          env?: Record<string, string>;
          with?: Record<string, string>;
        }>;
      }>;
    };
    const guardCommands = workflow.jobs.guard.steps
      .map((step) => step.run ?? "")
      .join("\n");

    expect(workflow.permissions).toEqual({});
    expect(Object.keys(workflow.on)).toEqual(["repository_dispatch"]);
    expect(workflow.on.repository_dispatch.types).toEqual(["ironcrew_release_v1"]);
    expect(workflow.concurrency).toEqual({
      group: "release-publication",
      "cancel-in-progress": false,
    });
    expect(workflow.jobs.guard.if).toBeUndefined();
    const firstGuardStep = workflow.jobs.guard.steps[0];
    expect(firstGuardStep?.name).toBe("Bind event to the default-branch workflow");
    expect(firstGuardStep?.env).toEqual({
      DISPATCH_ACTION: "${{ github.event.action }}",
      DEFAULT_BRANCH: "${{ github.event.repository.default_branch }}",
    });
    expect(firstGuardStep?.run).toContain(
      'test "$GITHUB_EVENT_NAME" = repository_dispatch',
    );
    expect(firstGuardStep?.run).toContain(
      'test "$DISPATCH_ACTION" = ironcrew_release_v1',
    );
    expect(workflow.jobs.guard.permissions).toEqual({ contents: "read" });
    expect(workflow.jobs.guard.outputs).toEqual({
      tag: "${{ steps.source.outputs.tag }}",
      mode: "${{ steps.dispatch.outputs.mode }}",
      commit_sha: "${{ steps.source.outputs.commit_sha }}",
      source_date_epoch: "${{ steps.source.outputs.source_date_epoch }}",
    });
    expect(workflow.jobs.build.permissions).toEqual({ contents: "read" });
    expect(workflow.jobs.build.if).toBe("needs.guard.outputs.mode == 'publish'");
    expect(workflow.jobs.image.permissions).toEqual({ contents: "read" });
    expect(workflow.jobs.image.needs).toEqual(["guard", "build"]);
    expect(workflow.jobs.image.if).toBe(
      "needs.guard.outputs.mode == 'publish' && needs.build.result == 'success'",
    );
    expect(workflow.jobs.validate.environment).toBe("release");
    expect(workflow.jobs.validate.if).toBe("needs.guard.outputs.mode == 'validate'");
    expect(workflow.jobs.validate.permissions).toEqual({ contents: "read" });
    const validationCommands = workflow.jobs.validate.steps
      .map((step) => step.run ?? "")
      .join("\n");
    expect(validationCommands).not.toContain("secrets.");
    expect(validationCommands).not.toContain("gh release");
    expect(validationCommands).not.toContain("cosign");
    expect(workflow.jobs.release.environment).toBe("release");
    expect(workflow.jobs.release.if).toBe(
      "needs.guard.outputs.mode == 'publish' && needs.build.result == 'success' && needs.image.result == 'success'",
    );
    expect(workflow.jobs.release.permissions).toEqual({
      contents: "write",
      "id-token": "write",
    });
    expect(workflow.jobs.build.needs).toBe("guard");
    expect(workflow.jobs.release.needs).toEqual(["guard", "build", "image"]);
    expect(workflow.jobs.release.env).toEqual({
      RELEASE_TAG: "${{ needs.guard.outputs.tag }}",
      RELEASE_COMMIT: "${{ needs.guard.outputs.commit_sha }}",
      SOURCE_DATE_EPOCH: "${{ needs.guard.outputs.source_date_epoch }}",
    });
    expect(guardCommands).toContain('test "$GITHUB_REF" = refs/heads/main');
    expect(guardCommands).toContain(
      'test "$GITHUB_WORKFLOW_SHA" = "$GITHUB_SHA"',
    );
    expect(guardCommands).toContain(
      '"$GITHUB_REPOSITORY/.github/workflows/release.yml@refs/heads/main"',
    );
    expect(guardCommands).toContain(
      '"refs/heads/main:refs/remotes/origin/main"',
    );
    expect(guardCommands).toContain("scripts/validate_release_dispatch.py");
    expect(guardCommands).toContain("--event-type ironcrew_release_v1");
    expect(guardCommands).toContain('--repository "$GITHUB_REPOSITORY"');
    expect(guardCommands).toContain('--actor "$GITHUB_ACTOR"');
    expect(guardCommands).toContain(
      "../scripts/verify_release_source.sh \"$RELEASE_TAG\" refs/remotes/origin/main",
    );
    expect(guardCommands).toContain('echo "commit_sha=$commit_sha"');

    const trustedCheckouts = workflow.jobs.release.steps.filter(
      (step) => step.name === "Check out trusted release controls",
    );
    expect(trustedCheckouts).toHaveLength(1);
    expect(trustedCheckouts[0]?.with).toEqual({
      "fetch-depth": 0,
      "persist-credentials": false,
      ref: "${{ github.sha }}",
    });
    const tagCheckout = workflow.jobs.release.steps.find(
      (step) => step.name === "Check out authorized tag source separately",
    );
    expect(tagCheckout?.with).toEqual({
      "fetch-depth": 0,
      path: "tag-source",
      "persist-credentials": false,
      ref: "${{ needs.guard.outputs.commit_sha }}",
    });
    const binding = workflow.jobs.release.steps.find(
      (step) => step.name === "Revalidate the tag-to-commit binding",
    );
    expect(binding?.run).toContain(
      'test "$(git rev-parse "refs/tags/${RELEASE_TAG}^{commit}")" = "$RELEASE_COMMIT"',
    );
    const immutableAssets = workflow.jobs.release.steps.find(
      (step) => step.name === "Refuse release-asset replacement",
    );
    expect(immutableAssets?.run).toContain(
      'scripts/verify_release_absent.py --repository "$GITHUB_REPOSITORY" --tag "$RELEASE_TAG"',
    );
    const imageBuild = workflow.jobs.image.steps.find(
      (step) => step.name === "Build tag-owned multi-platform OCI archive once",
    );
    expect(imageBuild?.run).toContain("--file tag-source/docker/runtime.Dockerfile");
    expect(imageBuild?.run).toContain("--label \"org.opencontainers.image.revision=${RELEASE_COMMIT}\"");
    expect(imageBuild?.run?.trimEnd().endsWith("tag-source")).toBeTrue();
    const receipt = workflow.jobs.image.steps.find(
      (step) => step.name === "Create and verify strict image receipt",
    );
    expect(receipt?.run).toContain('--commit-sha "$RELEASE_COMMIT"');
    expect(receipt?.run).toContain('--tag "$RELEASE_TAG"');
    expect(receipt?.run).toContain("--dockerfile tag-source/docker/runtime.Dockerfile");
    const releaseCommands = workflow.jobs.release.steps
      .map((step) => step.run ?? "")
      .join("\n");
    expect(releaseCommands).not.toContain("docker buildx");
    expect(releaseCommands).not.toContain("release_image_receipt.py generate");
    expect(releaseCommands).not.toContain("sbom-action");
    expect(releaseCommands).toContain("scripts/verify_release_image.py");
    expect(releaseCommands).toContain("scripts/verify_release_bindings.py");
    expect(releaseCommands).toContain('--commit-sha "$RELEASE_COMMIT"');
    expect(releaseCommands).toContain("--dockerfile tag-source/docker/runtime.Dockerfile");
    expect(releaseCommands).toContain("ironcrew-release-files.expected");
    expect(releaseCommands).toContain("ironcrew-published-files.expected");
    expect(releaseCommands).not.toContain('[ -f "$artifact" ] || continue');
    for (const job of Object.values(workflow.jobs)) {
      for (const step of job.steps) {
        if (step.uses?.startsWith("actions/checkout@")) {
          expect(step.with?.["persist-credentials"]).toBe(false);
        }
        if (step.uses) {
          expect(step.uses).toMatch(/@[0-9a-f]{40}$/);
          expect(trustedReleaseActions.has(step.uses)).toBeTrue();
        }
      }
    }
    expect(source).not.toContain("Create or update release");
    expect(source).not.toContain("workflow_dispatch");
    expect(source).not.toContain("github.event.client_payload");
    expect(source).not.toContain("GITHUB_REF_NAME");

    const notes = workflow.jobs.release.steps.find(
      (step) => step.name === "Write release notes from tag annotation",
    );
    expect(notes?.run).toContain("${RUNNER_TEMP}/ironcrew-release-body.md");
    expect(notes?.run).not.toContain("GITHUB_OUTPUT");
    expect(notes?.run).not.toContain("RELEASE_EOF");
    expect(notes?.run).toContain(
      "https://github.com/${GITHUB_REPOSITORY}/.github/workflows/release.yml@refs/heads/main",
    );
    expect(notes?.run).toContain("--certificate-identity '$CERTIFICATE_IDENTITY'");
    const publisher = workflow.jobs.release.steps.find(
      (step) => step.name === "Create release once",
    );
    expect(publisher?.run).toContain('gh release create "$RELEASE_TAG"');
    expect(publisher?.run).toContain('--notes-file "$RUNNER_TEMP/ironcrew-release-body.md"');
    expect(publisher?.run).toContain("--verify-tag");
    expect(source).not.toContain("softprops/action-gh-release");
  });

  test("release source verification rejects lightweight, version-drift, and off-main tags", async () => {
    const fixture = await mkdtemp(join(tmpdir(), "ironcrew-release-policy-"));
    const verifier = join(repository, "scripts/verify_release_source.sh");
    const emptyGitConfig = join(fixture, "empty.gitconfig");
    const gitEnvironment = isolatedGitEnvironment();
    gitEnvironment.GIT_CONFIG_NOSYSTEM = "1";
    gitEnvironment.GIT_CONFIG_GLOBAL = emptyGitConfig;

    async function git(...args: string[]): Promise<number> {
      return await Bun.spawn(["git", ...args], {
        cwd: fixture,
        env: gitEnvironment,
        stdout: "ignore",
        stderr: "ignore",
      }).exited;
    }

    async function verify(tag: string): Promise<number> {
      return await Bun.spawn([verifier, tag, "refs/heads/main"], {
        cwd: fixture,
        env: gitEnvironment,
        stdout: "ignore",
        stderr: "ignore",
      }).exited;
    }

    try {
      await writeFile(emptyGitConfig, "");
      expect(await git("init", "-b", "main")).toBe(0);
      expect(await git("config", "user.name", "IronCrew Policy Test")).toBe(0);
      expect(await git("config", "user.email", "policy-test@invalid.example")).toBe(0);
      await writeFile(
        join(fixture, "Cargo.toml"),
        '[package]\nname = "fixture"\nversion = "1.2.3"\n',
      );
      expect(await git("add", "Cargo.toml")).toBe(0);
      expect(await git("commit", "-m", "main release")).toBe(0);
      expect(await git("tag", "v1.2.3")).toBe(0);
      expect(await verify("v1.2.3")).not.toBe(0);
      expect(await git("tag", "--delete", "v1.2.3")).toBe(0);
      expect(await git("tag", "-a", "v1.2.3", "-m", "release")).toBe(0);
      expect(await verify("v1.2.3")).toBe(0);

      expect(await git("tag", "-a", "nested-target", "-m", "nested target")).toBe(0);
      expect(await git("tag", "--delete", "v1.2.3")).toBe(0);
      expect(await git("tag", "-a", "v1.2.3", "nested-target", "-m", "nested release")).toBe(0);
      expect(await verify("v1.2.3")).not.toBe(0);
      expect(await git("tag", "--delete", "v1.2.3")).toBe(0);
      expect(await git("tag", "-a", "v1.2.3", "-m", "release")).toBe(0);

      expect(await git("switch", "-c", "feature")).toBe(0);
      await writeFile(
        join(fixture, "Cargo.toml"),
        '[package]\nname = "fixture"\nversion = "1.2.4"\n',
      );
      expect(await git("add", "Cargo.toml")).toBe(0);
      expect(await git("commit", "-m", "unreviewed release")).toBe(0);
      expect(await git("tag", "-a", "v1.2.4", "-m", "off-main")).toBe(0);
      expect(await verify("v1.2.4")).not.toBe(0);
      expect(await verify("v1.2.3")).not.toBe(0);
    } finally {
      await rm(fixture, { recursive: true, force: true });
    }
  });

  test("Docker publication promotes signed receipts with immutable version and bounded latest policy", async () => {
    const source = await Bun.file(
      join(repository, ".github/workflows/docker-publish.yml"),
    ).text();
    const workflow = Bun.YAML.parse(source) as {
      on: { repository_dispatch: { types: string[] } };
      permissions: Record<string, string>;
      concurrency: { group: string; "cancel-in-progress": boolean };
      jobs: Record<string, {
        if?: string;
        needs?: string;
        environment?: string;
        outputs?: Record<string, string>;
        permissions?: Record<string, string>;
        steps: Array<{
          name?: string;
          run?: string;
          env?: Record<string, string>;
          with?: Record<string, string>;
        }>;
      }>;
    };

    expect(Object.keys(workflow.on)).toEqual(["repository_dispatch"]);
    expect(workflow.on.repository_dispatch.types).toEqual([
      "ironcrew_docker_publish_v1",
    ]);
    expect(workflow.permissions).toEqual({});
    expect(workflow.concurrency).toEqual({
      group: "release-publication",
      "cancel-in-progress": false,
    });
    expect(workflow.jobs.guard.if).toBeUndefined();
    const firstGuardStep = workflow.jobs.guard.steps[0];
    expect(firstGuardStep?.name).toBe("Bind event to the default-branch workflow");
    expect(firstGuardStep?.env).toEqual({
      DISPATCH_ACTION: "${{ github.event.action }}",
      DEFAULT_BRANCH: "${{ github.event.repository.default_branch }}",
    });
    expect(firstGuardStep?.run).toContain(
      'test "$GITHUB_EVENT_NAME" = repository_dispatch',
    );
    expect(firstGuardStep?.run).toContain(
      'test "$DISPATCH_ACTION" = ironcrew_docker_publish_v1',
    );
    expect(workflow.jobs.guard.outputs).toEqual({
      tag: "${{ steps.dispatch.outputs.tag }}",
      mode: "${{ steps.dispatch.outputs.mode }}",
    });
    expect(workflow.jobs.validate.if).toBe("needs.guard.outputs.mode == 'validate'");
    expect(workflow.jobs.validate.environment).toBe("release");
    expect(workflow.jobs.validate.permissions).toEqual({ contents: "read" });
    const validationCommands = workflow.jobs.validate.steps
      .map((step) => step.run ?? "")
      .join("\n");
    expect(validationCommands).not.toContain("secrets.");
    expect(validationCommands).not.toContain("docker");
    expect(validationCommands).not.toContain("skopeo");
    expect(workflow.jobs.publish.needs).toBe("guard");
    expect(workflow.jobs.publish.if).toBe("needs.guard.outputs.mode == 'publish'");
    expect(workflow.jobs.publish.environment).toBe("release");
    expect(workflow.jobs.publish.permissions).toEqual({
      contents: "read",
    });

    const promotion = workflow.jobs.publish.steps.find(
      (step) => step.name === "Promote signed release image and reconcile latest",
    );
    expect(promotion?.env?.RELEASE_TAG_INPUT).toBe("${{ needs.guard.outputs.tag }}");
    expect(promotion?.run).not.toContain("client_payload");
    expect(promotion?.run).toContain("scripts/promote_release_image.py");
    expect(promotion?.run).toContain("--authorize-latest-reconciliation");
    expect(promotion?.run).toContain("--max-latest-attempts 3");
    expect(promotion?.env?.DOCKERHUB_USERNAME).toBe(
      "${{ secrets.DOCKERHUB_USERNAME }}",
    );
    expect(promotion?.env?.DOCKERHUB_TOKEN).toBe("${{ secrets.DOCKERHUB_TOKEN }}");
    expect(promotion?.env?.GH_TOKEN).toBe("${{ github.token }}");

    expect(source).not.toContain("docker/build-push-action");
    expect(source).not.toContain("docker buildx");
    expect(source).not.toContain("docker build ");
    expect(source).not.toContain("docker/runtime.Dockerfile");
    expect(source).not.toContain("workflow_dispatch");
    expect(source).not.toContain("github.event.client_payload");
    expect(source).toContain("scripts/validate_release_dispatch.py");
    expect(source).toContain("--event-type ironcrew_docker_publish_v1");
    expect(source).toContain('--repository "$GITHUB_REPOSITORY"');
    expect(source).toContain('--actor "$GITHUB_ACTOR"');
    expect(source).toContain(
      "$GITHUB_REPOSITORY/.github/workflows/docker-publish.yml@refs/heads/main",
    );
    for (const job of Object.values(workflow.jobs)) {
      for (const step of job.steps) {
        if (step.uses?.startsWith("actions/checkout@")) {
          expect(step.with?.["persist-credentials"]).toBe(false);
        }
        if (step.uses) {
          expect(step.uses).toMatch(/@[0-9a-f]{40}$/);
          expect(trustedReleaseActions.has(step.uses)).toBeTrue();
        }
      }
    }

    const helper = await Bun.file(
      join(repository, "scripts/promote_release_image.py"),
    ).text();
    const protocol = await Bun.file(
      join(repository, "scripts/release_promotion_protocol.py"),
    ).text();
    const immutability = await Bun.file(
      join(repository, "scripts/dockerhub_immutability.py"),
    ).text();
    expect(helper).toContain("ironcrew-{tag}-linux-oci.tar");
    expect(helper).toContain("ironcrew-{tag}-image-receipt.v1.json");
    expect(helper).toContain("cosign\", \"verify-blob");
    expect(helper).toContain("release.yml@refs/heads/main");
    expect(helper).not.toContain("release.yml@refs/tags/{tag}");
    expect(helper).toContain("verify_release_image.py");
    expect(helper).toContain('"--preserve-digests"');
    expect(protocol).toContain("immutable version tag points to a different digest");
    expect(protocol).toContain("bounded reconciliation loop");
    expect(immutability).toContain("immutable_tags_settings");
    expect(immutability).toContain("SEMVER_IMMUTABILITY_RULE");
  });

  test("local Docker tasks cannot publish release image tags", async () => {
    const source = await Bun.file(join(repository, "Taskfile.yaml")).text();
    const taskfile = Bun.YAML.parse(source) as {
      vars: Record<string, unknown>;
      tasks: Record<string, unknown>;
    };
    const commands = JSON.stringify(taskfile.tasks);

    expect(taskfile.vars.DEV_IMAGE).toBe("skitsanos/ironcrew-dev");
    expect(commands).toContain("{{.DEV_IMAGE}}");
    expect(commands).not.toContain("{{.IMAGE}}:");
    expect(commands).not.toContain("{{.DEV_IMAGE}}:latest");
  });

  test("live provider smoke is opt-in, trusted-branch-only and secret-minimal", async () => {
    const source = await Bun.file(join(repository, ".github/workflows/live-smoke.yml")).text();
    const workflow = Bun.YAML.parse(source) as {
      on: Record<string, unknown>;
      permissions: Record<string, string>;
      jobs: { smoke: { if: string; environment: string; steps: Array<Record<string, unknown>> } };
    };
    expect(Object.keys(workflow.on).sort()).toEqual(["schedule", "workflow_dispatch"]);
    expect(workflow.permissions).toEqual({ contents: "read" });
    expect(workflow.jobs.smoke.if).toContain("github.event.repository.default_branch");
    expect(workflow.jobs.smoke.if).toContain("github.actor == 'skitsanos'");
    expect(workflow.jobs.smoke.if).toContain("vars.IRONCREW_LIVE_SMOKE_APPROVED == 'true'");
    expect(workflow.jobs.smoke.if).toContain("vars.IRONCREW_LIVE_SMOKE_NIGHTLY == 'true'");
    expect(workflow.jobs.smoke.environment).toBe("live-provider-smoke");
    expect(source.match(/secrets\.OPENAI_API_KEY/g)?.length).toBe(1);
    expect(source).toContain("retention-days: 7");
    expect(source).toContain("persist-credentials: false");
    const gate = await Bun.file(join(repository, "scripts/pre-push-check.sh")).text();
    expect(gate).toContain("IRONCREW_SMOKE_TEST_BIN=");
    expect(gate).toContain("-s evaluations/live-smoke");
    expect(gate).not.toContain("--mode live");
  });

  test("release guidance preserves approval and manual publication boundaries", async () => {
    const sources = await Promise.all([
      Bun.file(join(repository, ".agents/skills/release-ironcrew/SKILL.md")).text(),
      Bun.file(join(repository, ".claude/skills/release-workflow/SKILL.md")).text(),
    ]);
    for (const source of sources) {
      expect(source).not.toContain("git reset --hard");
      expect(source).not.toContain("git commit -am");
      expect(source).not.toContain("git push --force");
      expect(source).toContain("GITHUB_TOKEN");
      expect(source).toContain("docker-publish.yml");
      expect(source).toMatch(/owner may create (?:protected )?`v\*` tags/);
    }
  });
});
