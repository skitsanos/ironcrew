import { afterEach, describe, expect, test } from "bun:test";
import { mkdir, mkdtemp, rm, symlink, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { claudeSkillErrors } from "../validate_skills";

const repository = join(import.meta.dir, "../..");

async function protectFiles(filePath: string): Promise<number> {
  const child = Bun.spawn([join(repository, ".claude/hooks/protect-files.sh")], {
    stdin: new Blob([JSON.stringify({ tool_name: "Edit", tool_input: { file_path: filePath } })]),
    stdout: "ignore",
    stderr: "ignore",
  });
  return await child.exited;
}

describe("Claude Code configuration", () => {
  // Exit code 2 is the only one Claude Code treats as a block.
  test.each([
    "/repo/.env", "/repo/.env.local", "/repo/secrets/token", "/repo/.git/config",
    "/repo/tls/server.pem", "/repo/tls/server.key", "server.pem",
  ])("the edit hook blocks %s", async (path) => {
    expect(await protectFiles(path)).toBe(2);
  });

  test.each([
    "/repo/.env.example", "/repo/src/main.rs", "/repo/src/keys.rs", "/repo/docs/key.md",
  ])("the edit hook allows %s", async (path) => {
    expect(await protectFiles(path)).toBe(0);
  });

  test("project settings deny reading secrets but not the example files", async () => {
    const settings = await Bun.file(join(repository, ".claude/settings.json")).json() as {
      permissions?: { deny?: string[] };
      hooks: { SessionStart: Array<{ hooks: Array<{ command: string }> }> };
    };
    const deny = settings.permissions?.deny ?? [];
    for (const rule of ["Read(**/.env)", "Read(**/.env.local)", "Read(**/.env.*.local)",
      "Read(**/*.pem)", "Read(**/*.key)"]) {
      expect(deny).toContain(rule);
    }
    expect(deny).not.toContain("Read(**/.env.*)");
    // The reminder after compaction must name the same gate as AGENTS.md.
    expect(settings.hooks.SessionStart[0].hooks[0].command).toContain("cargo test --all-targets");
  });
});

describe("Claude Code skills", () => {
  const fixtures: string[] = [];
  afterEach(async () => {
    for (const path of fixtures.splice(0)) await rm(path, { recursive: true, force: true });
  });

  async function fixture(options: { link?: string; claude?: Record<string, string> } = {}) {
    const root = await mkdtemp(join(tmpdir(), "ironcrew-claude-skills-"));
    fixtures.push(root);
    const skills = { ".agents/skills/shared/SKILL.md": "---\nname: shared\ndescription: Shared.\n---\nBody\n",
      ...options.claude };
    for (const [path, text] of Object.entries(skills)) {
      await mkdir(dirname(join(root, path)), { recursive: true });
      await writeFile(join(root, path), text);
    }
    await mkdir(join(root, ".claude/skills"), { recursive: true });
    if (options.link) await symlink(options.link, join(root, ".claude/skills/shared"));
    return root;
  }
  const canonical = "../../.agents/skills/shared";

  test("the repository links every shared skill into Claude Code", async () => {
    expect(await claudeSkillErrors(repository)).toEqual([]);
  });

  test("a canonical link beside a valid Claude-only skill passes", async () => {
    const root = await fixture({ link: canonical, claude: {
      ".claude/skills/local/SKILL.md": "---\nname: local\ndescription: Local.\nmodel: sonnet\n---\nBody\n",
    } });
    expect(await claudeSkillErrors(root)).toEqual([]);
  });

  test("a shared skill that Claude Code cannot see is rejected", async () => {
    expect(await claudeSkillErrors(await fixture()))
      .toEqual([`.claude/skills/shared: must be a symlink to ${canonical}`]);
  });

  test("a stale copy in place of the link is rejected", async () => {
    const root = await fixture({ claude: {
      ".claude/skills/shared/SKILL.md": "---\nname: shared\ndescription: Old copy.\n---\nBody\n",
    } });
    expect(await claudeSkillErrors(root))
      .toEqual([`.claude/skills/shared: must be a symlink to ${canonical}`]);
  });

  test("a link to anything else is rejected", async () => {
    expect(await claudeSkillErrors(await fixture({ link: "/etc" })))
      .toEqual([`.claude/skills/shared: must be a symlink to ${canonical}`]);
  });

  test("a link left behind by a renamed shared skill is rejected", async () => {
    const root = await fixture({ link: canonical });
    await symlink("../../.agents/skills/renamed", join(root, ".claude/skills/renamed"));
    expect(await claudeSkillErrors(root))
      .toEqual([".claude/skills/renamed: links to no skill in .agents/skills"]);
  });

  test("a Claude-only skill must be named after its directory", async () => {
    const root = await fixture({ link: canonical, claude: {
      ".claude/skills/local/SKILL.md": "---\nname: other\ndescription: Local.\n---\nBody\n",
    } });
    expect(await claudeSkillErrors(root))
      .toEqual([".claude/skills/local/SKILL.md: name 'other' must match directory 'local'"]);
  });
});
