//! Process isolation provides the hard deadline even inside a native Lua
//! function (such as string pattern matching), where instruction hooks cannot
//! preempt execution. Dropping the supervisor also kills the worker.
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;

use crate::utils::error::{IronCrewError, Result};

const MAX_OUTPUT_BYTES: u64 = 64 * 1024;

pub(super) async fn run(path: &Path) -> Result<()> {
    let mut command = Command::new(std::env::current_exe()?);
    command
        .args(["validate", "--evaluate", "--construction-worker"])
        .arg("--")
        .arg(path);
    supervise(command, Duration::from_secs(10)).await
}

async fn supervise(mut command: Command, deadline: Duration) -> Result<()> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    // Child::wait closes its own stdin; retain it outside Child until this
    // supervisor finishes. EOF tells the worker that its parent disappeared.
    let _lifetime = child.stdin.take().expect("piped lifetime channel");
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let output = tokio::time::timeout(deadline, async {
        tokio::try_join!(child.wait(), bounded_output(stdout), bounded_output(stderr))
    })
    .await;
    let (status, stdout, stderr) = match output {
        Ok(Ok(result)) => result,
        result => {
            // Kill and reap before reporting a timeout/read failure. There is
            // no detached evaluation left running after a failed CLI command.
            let _ = child.kill().await;
            return Err(IronCrewError::Validation(match result {
                Err(_) => format!(
                    "construction evaluation exceeded the {}-second hard deadline",
                    deadline.as_secs_f64(),
                ),
                Ok(Err(error)) => format!("construction worker output failed: {error}"),
                Ok(Ok(_)) => unreachable!(),
            }));
        }
    };
    if status.success() {
        print!("{stdout}");
        return Ok(());
    }
    let reason = if stderr.trim().is_empty() {
        "construction worker terminated".into()
    } else {
        stderr
    };
    if status.code() == Some(3) {
        Err(IronCrewError::ValidationIncomplete(reason))
    } else {
        Err(IronCrewError::Validation(reason))
    }
}

async fn bounded_output(reader: impl AsyncRead + Unpin) -> std::io::Result<String> {
    let mut bytes = Vec::new();
    reader
        .take(MAX_OUTPUT_BYTES + 1)
        .read_to_end(&mut bytes)
        .await?;
    if bytes.len() as u64 > MAX_OUTPUT_BYTES {
        return Err(std::io::Error::other("construction output exceeds 64 KiB"));
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use nix::errno::Errno;
    use nix::sys::signal::kill;
    use nix::unistd::Pid;

    fn waiting_worker(pid_file: &Path) -> Command {
        let mut command = Command::new("/bin/sh");
        command
            .args([
                "-c",
                r#"printf '%s' "$$" > "$1"; IFS= read -r line"#,
                "test-worker",
            ])
            .arg(pid_file);
        command
    }

    async fn worker_pid(pid_file: &Path) -> Pid {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Ok(value) = tokio::fs::read_to_string(pid_file).await
                    && let Ok(pid) = value.parse::<i32>()
                {
                    return Pid::from_raw(pid);
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("waiting worker started")
    }

    async fn assert_reaped(pid: Pid) {
        tokio::time::timeout(Duration::from_secs(5), async {
            while kill(pid, None) != Err(Errno::ESRCH) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("worker terminated and was reaped");
    }

    #[tokio::test]
    async fn hard_deadline_stops_the_waiting_process() {
        let temp = tempfile::tempdir().unwrap();
        let marker = temp.path().join("pid");
        let supervisor = tokio::spawn(supervise(waiting_worker(&marker), Duration::from_secs(1)));
        let pid = worker_pid(&marker).await;
        let error = supervisor.await.unwrap().unwrap_err();
        assert!(error.to_string().contains("hard deadline"));
        assert_reaped(pid).await;
    }

    #[tokio::test]
    async fn cancellation_reaps_a_waiting_process() {
        let temp = tempfile::tempdir().unwrap();
        let marker = temp.path().join("pid");
        let supervisor = tokio::spawn(supervise(waiting_worker(&marker), Duration::from_secs(10)));
        let pid = worker_pid(&marker).await;
        supervisor.abort();
        assert!(supervisor.await.unwrap_err().is_cancelled());
        assert_reaped(pid).await;
    }
}
