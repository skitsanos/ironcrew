use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use super::protocol::{MAX_ERROR_BYTES, MAX_REQUEST_BYTES, Request};
use super::{WORKER_FLAG, memory, render_error};
use crate::utils::error::Result;

const TIME_LIMIT: Duration = Duration::from_secs(2);
const WAIT_INTERVAL: Duration = Duration::from_millis(5);

struct Worker(Child);

impl Drop for Worker {
    fn drop(&mut self) {
        // Waiting after a kill releases the process slot and closes the
        // pipes before the scoped readers and writers are joined.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub(super) fn invoke(executable: &Path, request: Request) -> Result<String> {
    let request_bytes = serde_json::to_vec(&request)
        .map_err(|_| render_error("template request could not be encoded"))?;
    if request_bytes.len() as u64 > MAX_REQUEST_BYTES {
        return Err(render_error(
            "template request exceeds the worker input limit",
        ));
    }
    let limit = request.output_limit.max(MAX_ERROR_BYTES);
    std::thread::scope(|scope| {
        let start = Instant::now();
        let mut worker = Worker(
            Command::new(executable)
                .arg(WORKER_FLAG)
                .env_clear()
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|error| {
                    render_error(format!("template worker could not start: {error}"))
                })?,
        );
        let mut stdin = worker.0.stdin.take().expect("piped template input");
        let stdout = worker.0.stdout.take().expect("piped template output");
        let writer = std::thread::Builder::new()
            .spawn_scoped(scope, move || stdin.write_all(&request_bytes))
            .map_err(|_| render_error("template worker input thread could not start"))?;
        let reader = std::thread::Builder::new()
            .spawn_scoped(scope, move || {
                let mut payload = Vec::new();
                stdout.take(limit as u64 + 2).read_to_end(&mut payload)?;
                Ok::<_, std::io::Error>(payload)
            })
            .map_err(|_| render_error("template worker output thread could not start"))?;
        let status = loop {
            let status = worker
                .0
                .try_wait()
                .map_err(|_| render_error("template worker wait failed"))?;
            if start.elapsed() >= TIME_LIMIT {
                return Err(render_error(
                    "template rendering exceeded the 2-second time limit",
                ));
            }
            if let Some(status) = status {
                break status;
            }
            std::thread::sleep(WAIT_INTERVAL);
        };
        // The helper has exited, so the pipes can now finish without waiting
        // for more child work.
        match status.code() {
            Some(memory::ALLOCATION_LIMIT) => {
                return Err(render_error(
                    "template rendering exceeded the 256 MiB memory limit",
                ));
            }
            Some(memory::LIMIT_SETUP_FAILED) => {
                return Err(render_error(
                    "template worker could not enforce its memory limit",
                ));
            }
            _ => {}
        }
        writer
            .join()
            .ok()
            .and_then(std::result::Result::ok)
            .ok_or_else(|| render_error("template worker did not accept the request"))?;
        let payload = reader
            .join()
            .ok()
            .and_then(std::result::Result::ok)
            .ok_or_else(|| render_error("template worker response could not be read"))?;
        if !status.success() {
            return Err(render_error("template worker failed"));
        }
        let Some((&kind, text)) = payload.split_first() else {
            return Err(render_error("template worker returned no response"));
        };
        let text = std::str::from_utf8(text)
            .map_err(|_| render_error("template worker returned invalid UTF-8"))?;
        match kind {
            0 if text.len() <= request.output_limit => Ok(text.to_owned()),
            1 if text.len() <= MAX_ERROR_BYTES => Err(render_error(text)),
            _ => Err(render_error("template worker returned an invalid response")),
        }
    })
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn memory_limit_exit_is_reported_when_worker_pipes_close_early() {
        let directory = tempfile::tempdir().unwrap();
        let worker = directory.path().join("template-worker");
        std::fs::write(
            &worker,
            format!("#!/bin/sh\nexit {}\n", memory::ALLOCATION_LIMIT),
        )
        .unwrap();
        std::fs::set_permissions(&worker, std::fs::Permissions::from_mode(0o700)).unwrap();
        let error = invoke(
            &worker,
            Request {
                template: "sample".into(),
                data: serde_json::json!({}),
                output_limit: 64,
            },
        )
        .unwrap_err();
        assert!(error.to_string().contains("256 MiB memory limit"));
    }
}
