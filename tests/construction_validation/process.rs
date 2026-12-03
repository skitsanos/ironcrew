use super::*;
use std::time::{Duration, Instant};

#[test]
fn option_like_project_path_cannot_turn_validation_into_help_success() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("--help");
    std::fs::create_dir(&project).unwrap();
    std::fs::write(
        project.join("crew.lua"),
        "Crew.new({goal='test',modle='typo'})",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_ironcrew"))
        .current_dir(root.path())
        .args(["validate", "--evaluate", "--", "--help"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(text(&output).contains("modle"));
}

#[test]
fn construction_rejects_oversized_pattern_input_before_effects() {
    let dir = fixture("('x'):rep(1024 * 1024 + 1):find('x'); fs.write('marker', 'unexpected')");
    let start = Instant::now();
    let output = validate(dir.path());
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(text(&output).contains("at most 1 MiB"), "{}", text(&output));
    assert!(start.elapsed() < Duration::from_secs(5));
    assert!(!dir.path().join("marker").exists());
    assert!(!dir.path().join(".ironcrew").exists());
}
