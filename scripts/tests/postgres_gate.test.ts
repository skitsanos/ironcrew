import { describe, expect, test } from "bun:test";
import {
  configuredDatabases, prefixLines, runPostgresGate, validateVersions,
} from "../check-postgres";

const environment = {
  IRONCREW_TEST_PG_FLOOR_URL: "postgres://test:secret@floor:5432/disposable",
  IRONCREW_TEST_PG_URL: "postgres://test:secret@latest:5432/disposable",
};
const expectedCommand = [
  "cargo", "test", "--locked", "--all-features",
  "--test", "postgres_store_test", "--test", "usage_storage_test",
  "--test", "app_db_pg_test", "--test", "multi_replica_http_test",
  "--test", "two_process_replica_acceptance_test", "--", "--test-threads=1",
];
const buildCommand = [...expectedCommand.slice(0, -2), "--no-run"];

function harness(options: { versions?: number[]; failProbe?: number; exit?: number;
  buildExit?: number; checkOnly?: boolean } = {}) {
  const probes: string[] = [];
  const builds: string[][] = [];
  const calls: Array<{ command: string[]; url: string | undefined; label: string | undefined }> = [];
  const messages: string[] = [];
  const run = () => runPostgresGate(environment, 18, async (url) => {
    probes.push(url);
    if (options.failProbe === probes.length) throw new Error(`credential leak: ${url}`);
    return (options.versions ?? [180006, 190000])[probes.length - 1];
  }, async (command, env, label) => {
    expect(probes).toHaveLength(2);
    if (command.includes("--no-run")) {
      // Compilation must never be able to reach a database.
      expect(env.IRONCREW_TEST_PG_URL).toBeUndefined();
      expect(env.IRONCREW_TEST_PG_FLOOR_URL).toBeUndefined();
      expect(calls).toEqual([]);
      builds.push(command);
      return options.buildExit ?? 0;
    }
    expect(builds).toHaveLength(1);
    calls.push({ command, url: env.IRONCREW_TEST_PG_URL, label });
    return options.exit ?? 0;
  }, options.checkOnly, (message) => messages.push(message));
  return { probes, builds, calls, messages, run };
}

describe("PostgreSQL floor/latest gate", () => {
  test("builds once, then routes all five serial suites to floor and latest", async () => {
    const gate = harness();
    await gate.run();
    expect(gate.builds).toEqual([buildCommand]);
    expect(gate.probes).toEqual([environment.IRONCREW_TEST_PG_FLOOR_URL, environment.IRONCREW_TEST_PG_URL]);
    expect(gate.calls).toEqual([
      { command: expectedCommand, url: environment.IRONCREW_TEST_PG_FLOOR_URL, label: "floor" },
      { command: expectedCommand, url: environment.IRONCREW_TEST_PG_URL, label: "latest" },
    ]);
    expect(gate.messages.join("\n")).not.toContain("secret");
    expect(environment.IRONCREW_TEST_PG_URL).toContain("@latest:");
  });

  test("admission-only probes both databases without running destructive suites", async () => {
    const gate = harness({ checkOnly: true });
    await gate.run();
    expect(gate.probes).toHaveLength(2);
    expect(gate.builds).toEqual([]);
    expect(gate.calls).toEqual([]);
  });

  test.each([{}, { IRONCREW_TEST_PG_URL: environment.IRONCREW_TEST_PG_URL },
    { IRONCREW_TEST_PG_FLOOR_URL: environment.IRONCREW_TEST_PG_FLOOR_URL }])(
    "missing either URL fails before probing or testing: %j", async (env) => {
      let touched = false;
      await expect(runPostgresGate(env, 18, async () => { touched = true; return 180000; },
        async () => { touched = true; return 0; })).rejects.toThrow("must name a disposable");
      expect(touched).toBeFalse();
    },
  );

  test.each([" ", "not-a-url-secret", "https://secret@example.com/db", "postgres://host"])(
    "invalid URLs are rejected without disclosure: %s", (url) => {
      try {
        configuredDatabases({ ...environment, IRONCREW_TEST_PG_URL: url });
        throw new Error("accepted invalid URL");
      } catch (error) {
        expect(String(error)).not.toContain("secret");
        expect(String(error)).toContain("IRONCREW_TEST_PG_URL");
      }
    },
  );

  test.each([[170012, 190000], [190000, 190000], [180006, 180006], [180006, 170012],
    [NaN, 190000], [180006, 190000.5]])("wrong or identical majors cannot pass: %j", async (...versions) => {
    const gate = harness({ versions });
    await expect(gate.run()).rejects.toThrow();
    expect(gate.calls).toEqual([]);
  });

  test("a later latest major does not advance the fixed floor", () => {
    expect(() => validateVersions(18, [180006, 200000])).not.toThrow();
  });

  test.each([1, 2])("failed probe %i prevents all suites and redacts driver errors", async (failProbe) => {
    const gate = harness({ failProbe });
    await expect(gate.run()).rejects.toThrow(`cannot read ${failProbe === 1 ? "floor" : "latest"} PostgreSQL version`);
    expect(gate.calls).toEqual([]);
    expect(gate.messages).toEqual([]);
  });

  test("a failed build stops the gate before any database is modified", async () => {
    const gate = harness({ buildExit: 101 });
    await expect(gate.run()).rejects.toThrow("PostgreSQL integration build failed (exit 101)");
    expect(gate.calls).toEqual([]);
  });

  // Runs the gate with one scripted outcome per database.
  function runSuites(outcome: (label: string) => Promise<number>) {
    return runPostgresGate(environment, 18,
      async (url) => url === environment.IRONCREW_TEST_PG_FLOOR_URL ? 180006 : 190000,
      async (command, _env, label) => command.includes("--no-run") ? 0 : await outcome(label!),
      false, () => {});
  }

  test("floor and latest suites run at the same time", async () => {
    const started: string[] = [];
    let release = () => {};
    const bothStarted = new Promise<number>((resolve) => { release = () => resolve(0); });
    await runSuites(async (label) => {
      started.push(label);
      if (started.length === 2) release();
      // A sequential runner never starts the second suite, so this one times out.
      return await Promise.race([bothStarted, Bun.sleep(1000).then(() => 99)]);
    });
    expect(started.sort()).toEqual(["floor", "latest"]);
  });

  test.each([["floor", "latest"], ["latest", "floor"]])(
    "a failed %s suite fails the gate only after %s has finished", async (failing, slower) => {
      let finished = false;
      await expect(runSuites(async (label) => {
        if (label === failing) return 42;
        await Bun.sleep(20);
        finished = true;
        return 0;
      })).rejects.toThrow(`${failing} PostgreSQL integration failed (exit 42)`);
      expect(finished, `${slower} was abandoned`).toBeTrue();
    },
  );

  test("both failures are reported together", async () => {
    await expect(runSuites(async (label) => label === "floor" ? 1 : 2)).rejects.toThrow(
      "floor PostgreSQL integration failed (exit 1); latest PostgreSQL integration failed (exit 2)",
    );
  });

  test("a suite that cannot start fails the gate without echoing the cause", async () => {
    const error = await runSuites(async (label) => {
      if (label === "latest") throw new Error("spawn failed: postgres://test:secret@latest");
      return 0;
    }).then(() => undefined, (cause) => String(cause));
    expect(error).toContain("latest PostgreSQL integration could not run");
    expect(error).not.toContain("secret");
  });

  test("suite output keeps its database label across chunk boundaries", async () => {
    const bytes = new TextEncoder().encode("test a ... ok\nnaïve\nno newline");
    // Split inside the two-byte "ï" as well as inside lines.
    const cut = bytes.indexOf(0xc3) + 1;
    const stream = new ReadableStream<Uint8Array>({
      start(controller) {
        for (const part of [bytes.slice(0, 4), bytes.slice(4, cut), bytes.slice(cut)]) {
          controller.enqueue(part);
        }
        controller.close();
      },
    });
    const written: string[] = [];
    await prefixLines(stream, "floor", (line) => written.push(line));
    expect(written).toEqual([
      "[floor] test a ... ok\n", "[floor] naïve\n", "[floor] no newline\n",
    ]);
  });

  test("CLI fails closed when no URLs are configured", async () => {
    const env = { ...process.env };
    delete env.IRONCREW_TEST_PG_URL;
    delete env.IRONCREW_TEST_PG_FLOOR_URL;
    const child = Bun.spawn([process.execPath, "--no-env-file", "run", "scripts/check-postgres.ts", "--check-only"], {
      cwd: new URL("../..", import.meta.url).pathname, env, stdout: "pipe", stderr: "pipe",
    });
    expect(await child.exited).toBe(1);
    expect(await new Response(child.stderr).text()).toContain("IRONCREW_TEST_PG_FLOOR_URL must name");
  });
});
