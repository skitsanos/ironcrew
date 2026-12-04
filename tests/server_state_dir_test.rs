//! Process-level regression for serving flows from a read-only mount.

use std::fs;
use std::net::TcpListener;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::process::Command;

#[tokio::test]
async fn server_bootstraps_json_state_outside_the_flow_directory() {
    let workspace = tempfile::tempdir().expect("create workspace");
    let flows = workspace.path().join("flows");
    let state = workspace.path().join("state");
    fs::create_dir(&flows).expect("create flow directory");
    // Block the old write path regardless of filesystem privileges.
    let blocked = flows.join(".ironcrew");
    fs::write(&blocked, "flow source").expect("block the implicit state directory");

    assert_ready(workspace.path(), &flows, Some(&state)).await;

    assert!(state.join("runs").is_dir());
    assert!(state.join("idempotency").is_dir());
    assert_eq!(fs::read_to_string(blocked).unwrap(), "flow source");
}

#[tokio::test]
async fn server_uses_the_flow_directory_for_json_state_by_default() {
    let workspace = tempfile::tempdir().expect("create workspace");
    let flows = workspace.path().join("flows");
    fs::create_dir(&flows).expect("create flow directory");

    assert_ready(workspace.path(), &flows, None).await;

    assert!(flows.join(".ironcrew/runs").is_dir());
}

async fn assert_ready(workspace: &Path, flows: &Path, state: Option<&Path>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("reserve a local port");
    let port = listener.local_addr().unwrap().port();
    drop(listener);

    let stderr_path = workspace.join("server.stderr");
    let mut command = Command::new(env!("CARGO_BIN_EXE_ironcrew"));
    command
        .env_clear()
        .current_dir(workspace)
        .args(["serve", "--host", "127.0.0.1", "--port", &port.to_string()])
        .arg("--flows-dir")
        .arg(flows)
        .stdout(Stdio::null())
        .stderr(fs::File::create(&stderr_path).unwrap())
        .kill_on_drop(true);
    if let Some(state) = state {
        command.env("IRONCREW_STATE_DIR", state);
    }
    for variable in ["SystemRoot", "WINDIR", "TMPDIR", "TEMP", "TMP"] {
        if let Some(value) = std::env::var_os(variable) {
            command.env(variable, value);
        }
    }

    let mut server = command.spawn().expect("start server");
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(1))
        .build()
        .unwrap();
    let url = format!("http://127.0.0.1:{port}/health/ready");
    let result = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            assert!(
                server.try_wait().unwrap().is_none(),
                "server exited: {}",
                fs::read_to_string(&stderr_path).unwrap()
            );
            if client
                .get(&url)
                .send()
                .await
                .is_ok_and(|response| response.status().is_success())
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    server.kill().await.expect("stop server");
    assert!(
        result.is_ok(),
        "server did not become ready: {}",
        fs::read_to_string(stderr_path).unwrap()
    );
}
