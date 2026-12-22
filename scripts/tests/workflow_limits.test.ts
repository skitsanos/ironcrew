import { describe, expect, test } from "bun:test";
import { readdirSync } from "node:fs";
import { join } from "node:path";

const repository = join(import.meta.dir, "../..");
const workflowDirectory = join(repository, ".github/workflows");

type Step = { uses?: string; run?: string; with?: Record<string, unknown> };
type Workflow = {
  on: Record<string, unknown>;
  permissions: Record<string, string>;
  jobs: Record<string, { name?: string; "timeout-minutes"?: number; steps: Step[] }>;
};

async function source(name: string): Promise<string> {
  return await Bun.file(join(workflowDirectory, name)).text();
}

async function workflow(name: string): Promise<Workflow> {
  return Bun.YAML.parse(await source(name)) as Workflow;
}

function cacheStep(jobs: Workflow["jobs"], job: string): Step | undefined {
  return jobs[job].steps.find((step) => step.uses?.startsWith("Swatinem/rust-cache@"));
}

describe("workflow resource limits", () => {
  test("every job has a bounded timeout", async () => {
    // GitHub's default is six hours, and a hung release job also blocks the
    // shared release-publication concurrency group.
    const unbounded: string[] = [];
    for (const name of readdirSync(workflowDirectory).filter((file) => file.endsWith(".yml"))) {
      for (const [job, definition] of Object.entries((await workflow(name)).jobs)) {
        const minutes = definition["timeout-minutes"];
        if (!Number.isInteger(minutes) || minutes! < 1 || minutes! > 60) {
          unbounded.push(`${name}: ${job}`);
        }
      }
    }
    expect(unbounded).toEqual([]);
  });

  test("pull requests restore Rust caches but never save them", async () => {
    // A cache saved by a pull request is invisible to every other branch and
    // evicts the shared ones from the 10 GB repository allowance.
    const { jobs } = await workflow("ci.yml");
    for (const job of Object.keys(jobs)) {
      const cache = cacheStep(jobs, job);
      if (!cache) continue;
      expect([false, "${{ github.event_name == 'push' }}"], job)
        .toContain(cache.with?.["save-if"] as string | false);
    }
  });

  test("the two debug-binary jobs share one cache with a single writer", async () => {
    const { jobs } = await workflow("ci.yml");
    const lua = cacheStep(jobs, "lua-examples")?.with;
    const crew = cacheStep(jobs, "crew-effectiveness-contract")?.with;
    expect(lua?.["shared-key"]).toBe("debug-binary");
    expect(crew?.["shared-key"]).toBe("debug-binary");
    expect(lua?.["save-if"]).toBe("${{ github.event_name == 'push' }}");
    expect(crew?.["save-if"]).toBe(false);
  });

  test("published binaries are never built from a restored cache", async () => {
    for (const name of ["release.yml", "docker-publish.yml"]) {
      expect(await source(name), name).not.toMatch(/rust-cache@|actions\/cache/);
    }
  });

  test("a weekly audit checks released dependencies against new advisories", async () => {
    const text = await source("security-audit.yml");
    const audit = Bun.YAML.parse(text) as Workflow;
    expect(Object.keys(audit.on).sort()).toEqual(["schedule", "workflow_dispatch"]);
    expect(audit.on.schedule).toHaveLength(1);
    expect(audit.permissions).toEqual({ contents: "read" });
    expect(text).not.toContain("secrets.");

    const install = /cargo install cargo-audit --version (\S+) --locked/;
    const ci = await source("ci.yml");
    expect(text.match(install)?.[1]).toBe(ci.match(install)?.[1]);
    expect(text).toContain("cargo audit --deny warnings");

    // A shared name could satisfy or confuse the required pull-request check.
    const required = Object.values((await workflow("ci.yml")).jobs).map((job) => job.name);
    for (const job of Object.values(audit.jobs)) expect(required).not.toContain(job.name);
  });

  test("Renovate keeps updating the PostgreSQL floor image within its major", async () => {
    const runtime = await Bun.file(join(repository, "src/engine/pg_runtime.rs")).text();
    const floor = Number(runtime.match(/MINIMUM_POSTGRES_MAJOR: u32 = (\d+);/)?.[1]);
    const renovate = await Bun.file(join(repository, "renovate.json")).json() as {
      packageRules: Array<{ matchPackageNames?: string[]; allowedVersions?: string }>;
    };
    const constraints = renovate.packageRules
      .filter((rule) => rule.matchPackageNames?.includes("postgres") && rule.allowedVersions)
      .map((rule) => rule.allowedVersions);
    expect(constraints).toEqual([`<${floor + 1}`]);
  });
});
