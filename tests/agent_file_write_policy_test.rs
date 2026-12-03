use std::path::Path;

use ironcrew::lua::sandbox::create_tool_lua_with_fs_roots;
use ironcrew::tools::{Tool, ToolCallContext, file_write::FileWriteTool};
use serde_json::json;

const STATE: &str = ".ironcrew/memory.json";
const PROTECTED_PATHS: &[&str] = &[
    STATE,
    "credentials.json",
    "secrets.yaml",
    ".env.json",
    ".github/workflows/check.yml",
    "new-parent/.AgEnTs/config.toml",
    "nested/private/SeCrEtS.yaml",
    "exports/.preview/result.json",
];

fn seed_state(root: &Path) {
    std::fs::create_dir(root.join(".ironcrew")).unwrap();
    std::fs::write(root.join(STATE), "original").unwrap();
}

fn assert_unchanged(root: &Path, path: &str) {
    if path == STATE {
        assert_eq!(
            std::fs::read_to_string(root.join(STATE)).unwrap(),
            "original"
        );
    } else {
        let first = path.split('/').next().unwrap();
        assert!(
            !root.join(first).exists(),
            "policy denial still created a file or parent for {path}"
        );
    }
}

async fn write_with_tool(
    tool: &FileWriteTool,
    path: &str,
) -> ironcrew::utils::error::Result<String> {
    tool.execute(
        json!({"path": path, "content": "fixture"}),
        &ToolCallContext::default(),
    )
    .await
}

fn write_with_lua(lua: &mlua::Lua, path: &str) -> mlua::Result<()> {
    lua.globals()
        .get::<mlua::Table>("fs")?
        .get::<mlua::Function>("write")?
        .call((path, "fixture"))
}

#[tokio::test]
async fn file_write_checks_every_component_before_touching_the_filesystem() {
    let dir = tempfile::tempdir().unwrap();
    seed_state(dir.path());
    let tool = FileWriteTool::new(Some(dir.path().into()), None);
    for path in PROTECTED_PATHS {
        assert!(write_with_tool(&tool, path).await.is_err(), "{path}");
        assert_unchanged(dir.path(), path);
    }
    write_with_tool(&tool, "reports/result.json").await.unwrap();
    assert!(dir.path().join("reports/result.json").is_file());
}

#[test]
fn lua_fs_write_has_the_same_floor_under_a_separate_output_root() {
    let project = tempfile::tempdir().unwrap();
    let output = tempfile::tempdir().unwrap();
    seed_state(output.path());
    let lua =
        create_tool_lua_with_fs_roots(Some(project.path().into()), Some(output.path().into()))
            .unwrap();
    for path in PROTECTED_PATHS {
        assert!(write_with_lua(&lua, path).is_err(), "{path}");
        assert_unchanged(output.path(), path);
    }
    write_with_lua(&lua, "reports/result.json").unwrap();
    assert!(output.path().join("reports/result.json").is_file());
}

#[cfg(unix)]
#[tokio::test]
async fn both_write_paths_reject_existing_symlink_parents() {
    let dir = tempfile::tempdir().unwrap();
    seed_state(dir.path());
    std::os::unix::fs::symlink(".ironcrew", dir.path().join("alias")).unwrap();
    let tool = FileWriteTool::new(Some(dir.path().into()), None);
    let lua = create_tool_lua_with_fs_roots(None, Some(dir.path().into())).unwrap();
    assert!(
        write_with_tool(&tool, "alias/new-parent/probe.json")
            .await
            .is_err()
    );
    assert!(write_with_lua(&lua, "alias/memory.json").is_err());
    assert!(!dir.path().join(".ironcrew/new-parent").exists());
    assert_unchanged(dir.path(), STATE);
}
