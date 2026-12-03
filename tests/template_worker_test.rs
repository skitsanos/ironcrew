use ironcrew::lua::sandbox::create_crew_lua;
use ironcrew::tools::template_render::{TemplateRenderTool, configure_worker_executable};
use ironcrew::tools::{Tool, ToolCallContext};
use serde_json::json;

const LARGE_LOOP: &str = "{% for item in range(end=12000) %}+{% endfor %}";
async fn render_tool(template: &str) -> ironcrew::utils::error::Result<String> {
    TemplateRenderTool::new()
        .execute(
            json!({"template": template, "data": {}}),
            &ToolCallContext::default(),
        )
        .await
}

#[tokio::test]
async fn template_entry_points_bound_output_and_accept_large_valid_loops() {
    configure_worker_executable(env!("CARGO_BIN_EXE_ironcrew").into()).unwrap();

    let result = render_tool(LARGE_LOOP).await.unwrap();
    assert_eq!(result, "+".repeat(12000));

    let lua = create_crew_lua().unwrap();
    let template = lua.globals().get::<mlua::Function>("template").unwrap();
    let output: String = template
        .call((LARGE_LOOP, lua.create_table().unwrap()))
        .unwrap();
    assert_eq!(output, result);
    let (rendered, state): (String, String) = lua
        .load(
            r#"
            local thread = coroutine.create(function() return template("ready", {}) end)
            local ok, rendered = coroutine.resume(thread)
            assert(ok, rendered)
            return rendered, coroutine.status(thread)
            "#,
        )
        .eval()
        .unwrap();
    assert_eq!((rendered.as_str(), state.as_str()), ("ready", "dead"));
    let data = lua.create_table().unwrap();
    data.set("value", "x".repeat(1024 * 1024)).unwrap();
    let error = template
        .call::<String>(("{{ value }}".repeat(9), data))
        .unwrap_err();
    assert!(
        error.to_string().contains("template output exceeds"),
        "{error}"
    );

    let error = TemplateRenderTool::new()
        .execute(
            json!({
                "template": "{{ chunk }}{{ chunk }}{{ chunk }}",
                "data": {"chunk": "x".repeat(6 * 1024 * 1024)}
            }),
            &ToolCallContext::default(),
        )
        .await
        .unwrap_err();
    assert!(
        error.to_string().contains("template output exceeds"),
        "{error}"
    );
    assert_eq!(render_tool("ready").await.unwrap(), "ready");

    let renders = futures::future::join_all((0..6).map(|_| render_tool(LARGE_LOOP))).await;
    for rendered in renders {
        assert_eq!(rendered.unwrap().len(), 12000);
    }

    check_near_limit_data_and_output().await;
}

async fn check_near_limit_data_and_output() {
    let pattern = "{{ chunk }}{{ chunk }}";
    let data = "x".repeat(7 * 1024 * 1024 + 512 * 1024);
    let rendered = TemplateRenderTool::new()
        .execute(
            json!({"template": pattern, "data": {"chunk": data}}),
            &ToolCallContext::default(),
        )
        .await
        .unwrap();
    assert_eq!(rendered.len(), 15 * 1024 * 1024);
    assert!(rendered.bytes().all(|byte| byte == b'x'));

    let lua = create_crew_lua().unwrap();
    let template = lua.globals().get::<mlua::Function>("template").unwrap();
    let data = lua.create_table().unwrap();
    data.set("chunk", "y".repeat(3 * 1024 * 1024 + 768 * 1024))
        .unwrap();
    let rendered: String = template.call_async((pattern, data)).await.unwrap();
    assert_eq!(rendered.len(), 7 * 1024 * 1024 + 512 * 1024);
    assert!(rendered.bytes().all(|byte| byte == b'y'));
}
