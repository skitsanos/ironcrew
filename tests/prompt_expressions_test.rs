//! Exercise the Lua entry point and inspect the actual user messages on loopback.
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::{Json, Router, extract::State, routing::post};
use serde_json::{Value, json};

type Prompts = Arc<Mutex<Vec<String>>>;

const ITEMS: &str = r#"["${env.REGION}", "\u0024{env.REGION}", "${results.source.task}", "\u0024{results.source.task}"]"#;

async fn respond(State(prompts): State<Prompts>, Json(body): Json<Value>) -> Json<Value> {
    let prompt = body["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|message| message["role"] == "user")
        .unwrap()["content"]
        .as_str()
        .unwrap();
    let answer = if prompt.starts_with("Task: List") {
        ITEMS
    } else {
        "done"
    };
    prompts.lock().unwrap().push(prompt.to_owned());
    Json(
        json!({"choices":[{"message":{"role":"assistant","content":answer},"finish_reason":"stop"}],
        "usage":{"prompt_tokens":1,"completion_tokens":1,"total_tokens":2}}),
    )
}

async fn run(tasks: &str, prompt_names: Option<&str>, parallel: bool) -> Vec<String> {
    let root = tempfile::tempdir().unwrap();
    let prompts = Prompts::default();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let app = Router::new()
        .route("/v1/chat/completions", post(respond))
        .with_state(prompts.clone());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let prelude = r#"
local crew = Crew.new({goal="Format labels", provider="openai", model="demo",
    base_url=input.base_url, api_key="fixture"})
crew:add_agent(Agent.new({name="reader",goal="Read labels"}))
"#;
    std::fs::write(
        root.path().join("crew.lua"),
        format!("{prelude}\n{tasks}\nfor _,r in ipairs(crew:run()) do assert(r.success) end"),
    )
    .unwrap();
    let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_ironcrew"));
    command
        .current_dir(root.path())
        .env_clear()
        .env("HOME", root.path())
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("IRONCREW_STORE", "json")
        .env("IRONCREW_ALLOW_PRIVATE_IPS", "1")
        .env("IRONCREW_ENV_ALLOWLIST", "REGION,LOCAL_LABEL")
        .env("REGION", "north")
        .env("LOCAL_LABEL", "local-only")
        .env("COLOR", "blue")
        .args([
            "run",
            root.path().to_str().unwrap(),
            "--json",
            "--input",
            &json!({"base_url":base,"parallel":parallel,"document":"Notes ${env.LOCAL_LABEL}"})
                .to_string(),
        ])
        .kill_on_drop(true);
    if let Some(names) = prompt_names {
        command.env("IRONCREW_PROMPT_ENV_ALLOWLIST", names);
    }
    let output = tokio::time::timeout(Duration::from_secs(20), command.output()).await;
    server.abort();
    let output = output.unwrap().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    std::mem::take(&mut *prompts.lock().unwrap())
}

#[tokio::test]
async fn lua_and_prompt_permissions_are_independent() {
    let tasks = r#"
assert(env("LOCAL_LABEL") == "local-only" and env("REGION") == "north")
assert(env("COLOR") == nil)
crew:add_task({name="read", agent="reader",
    description=template("{{ document }}|${env.REGION}|${env.COLOR}|", {document=input.document}),
    expected_output="Label [${env.LOCAL_LABEL}]", context="Area [${env.REGION}]"})
"#;
    for (names, region, color) in [
        (None, "", ""),
        (Some(" , ,"), "", ""),
        (Some(" region, COLOR,LOCAL "), "north", "blue"),
    ] {
        let prompts = run(tasks, names, false).await;
        assert_eq!(prompts.len(), 1);
        assert!(prompts[0].starts_with(&format!("Task: Notes |{region}|{color}|")));
        assert!(prompts[0].contains("Expected output: Label []"));
        assert!(prompts[0].contains(&format!("Additional context: Area [{region}]")));
        assert!(!prompts[0].contains("local-only"));
    }
}

#[tokio::test]
async fn decoded_loop_items_stay_literal_in_both_modes() {
    let tasks = r#"
crew:add_task({name="source", agent="reader", description="List labels"})
crew:add_foreach_task({name="read",agent="reader",depends_on={"source"},
    foreach="source",foreach_as="label",foreach_parallel=input.parallel,
    description="Read [${label}] again [${label}] in ${env.REGION} from ${results.source.task}",
    context="Authored ${env.REGION}",expected_output="From ${results.source.task}: ${results.source.output}"})
"#;
    let items: Vec<String> = serde_json::from_str(ITEMS).unwrap();
    for parallel in [false, true] {
        let prompts = run(tasks, Some("REGION"), parallel).await;
        assert_eq!(prompts.len(), 1 + items.len());
        for (i, item) in items.iter().enumerate() {
            let line = format!("Processing label {}/4: {item}", i + 1);
            let prompt = prompts
                .iter()
                .find(|p| p.lines().any(|l| l == line))
                .expect("literal processing line");
            assert!(prompt.starts_with(&format!(
                "Task: Read [{item}] again [{item}] in north from source"
            )));
            assert!(prompt.contains("Additional context: Authored north"));
            assert!(prompt.contains(&format!("Expected output: From source: {ITEMS}")));
        }
    }
}
