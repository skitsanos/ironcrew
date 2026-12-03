#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

use ironcrew::lua::sandbox::create_crew_lua;
use ironcrew::tools::template_render::{TemplateRenderTool, configure_worker_executable};
use ironcrew::tools::{Tool, ToolCallContext};
use serde_json::json;

const WAIT: &str = "wait";
const READY: &str = "ready";
const TIMEOUT: &str = "2-second time limit";

async fn render_tool(template: &str) -> ironcrew::utils::error::Result<String> {
    TemplateRenderTool::new()
        .execute(json!({"template": template}), &ToolCallContext::default())
        .await
}

#[tokio::test]
async fn template_entry_points_bound_wait_and_reap_before_releasing_slots() {
    let temp = tempfile::tempdir().unwrap();
    let fixture = temp.path().join("template-worker");
    std::fs::write(
        &fixture,
        r#"#!/bin/sh
request=$(/bin/cat) || exit 1
case "$request" in
  *'"template":"wait"'*) exec /bin/sleep 30 ;;
  *) printf '\000ready' ;;
esac
"#,
    )
    .unwrap();
    std::fs::set_permissions(&fixture, std::fs::Permissions::from_mode(0o700)).unwrap();
    configure_worker_executable(fixture).unwrap();

    let start = Instant::now();
    let error = render_tool(WAIT).await.unwrap_err();
    assert!(error.to_string().contains(TIMEOUT), "{error}");
    assert!(start.elapsed() < Duration::from_secs(5));

    let lua = create_crew_lua().unwrap();
    let template = lua.globals().get::<mlua::Function>("template").unwrap();
    let start = Instant::now();
    let error = template
        .call::<String>((WAIT, lua.create_table().unwrap()))
        .unwrap_err();
    assert!(error.to_string().contains(TIMEOUT), "{error}");
    assert!(start.elapsed() < Duration::from_secs(5));

    let mut pending = std::array::from_fn::<_, 4, _>(|_| Box::pin(render_tool(WAIT)));
    for waiter in &mut pending {
        assert!(futures::poll!(waiter.as_mut()).is_pending());
    }
    drop(pending);
    let recovered = tokio::time::timeout(Duration::from_secs(5), render_tool(READY))
        .await
        .expect("cancelled supervisors must release their slots")
        .unwrap();
    assert_eq!(recovered, READY);

    let mut four = std::array::from_fn::<_, 4, _>(|_| Box::pin(render_tool(WAIT)));
    for waiter in &mut four {
        assert!(futures::poll!(waiter.as_mut()).is_pending());
    }
    let text: String = template
        .call_async((READY, lua.create_table().unwrap()))
        .await
        .unwrap();
    assert_eq!(text, READY);
    for waiter in four {
        assert!(waiter.await.unwrap_err().to_string().contains(TIMEOUT));
    }
}
