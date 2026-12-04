use std::sync::Arc;

use axum::routing::{get, post};
use axum::{Json, Router};
use reqwest::header::CONTENT_TYPE;
use serde_json::{Value, json};
use tokio::sync::Notify;

use super::ic017_support::{parse_sse_frames, read_until_sse_event};
use super::*;

#[tokio::test]
async fn unkeyed_run_first_sse_subscription_and_durable_readback() {
    let setup_release = Arc::new(Notify::new());
    let mock = Router::new()
        .route(
            "/setup",
            get({
                let setup_release = setup_release.clone();
                move || {
                    let setup_release = setup_release.clone();
                    async move {
                        setup_release.notified().await;
                        "ready"
                    }
                }
            }),
        )
        .route(
            "/v1/chat/completions",
            post(|| async {
                Json(json!({
                    "id": "offline",
                    "object": "chat.completion",
                    "choices": [{
                        "index": 0,
                        "message": { "role": "assistant", "content": "offline success" },
                        "finish_reason": "stop"
                    }],
                    "usage": { "prompt_tokens": 2, "completion_tokens": 2, "total_tokens": 4 }
                }))
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mock_url = format!("http://{}", listener.local_addr().unwrap());
    let mock_server = tokio::spawn(async move { axum::serve(listener, mock).await.unwrap() });
    let env = [
        ("IRONCREW_ALLOW_PRIVATE_IPS", "1"),
        ("IRONCREW_ENV_ALLOWLIST", "FIRST_SSE_MOCK_URL"),
        ("FIRST_SSE_MOCK_URL", mock_url.as_str()),
    ];
    with_configured_process_pair(
        "first-sse",
        false,
        include_str!("../../fixtures/two_process_replica/first_run_sse_crew.lua"),
        &env,
        |pair| {
            Box::pin(async move {
                let owner_flow = format!("{}/flows/{FLOW}", pair.owner_a.base_url);
                let accepted = authenticated(pair.client.post(format!("{owner_flow}/run")))
                    .json(&json!({"tags": ["first-sse"]}))
                    .send()
                    .await
                    .expect("start run without an idempotency key");
                assert_eq!(accepted.status(), StatusCode::OK);
                let accepted: Value = accepted.json().await.unwrap();
                let run_id = accepted["run_id"].as_str().unwrap();

                // The worker is blocked before crew:run(). Subscribe immediately,
                // without waiting for a task, polling the run, or retrying SSE.
                let mut response =
                    authenticated(pair.client.get(format!("{owner_flow}/events/{run_id}")))
                        .send()
                        .await
                        .expect("open the first SSE subscription");
                assert_eq!(response.status(), StatusCode::OK, "first SSE subscription");
                assert_eq!(response.headers()[CONTENT_TYPE], "text/event-stream");
                let mut body = read_until_sse_event(&mut response, "log").await;
                setup_release.notify_one();
                body.push_str(&response.text().await.unwrap());

                let frames = parse_sse_frames(&body);
                assert!(frames.iter().any(|frame| {
                    frame.id.is_some()
                        && frame.event == "log"
                        && frame.data["data"]["message"] == "Preparing offline task"
                }));
                assert!(frames.iter().all(|frame| frame.event != "journal_gap"));
                let terminal = frames.last().expect("terminal SSE frame");
                assert_eq!(terminal.event, "run_complete");
                assert_eq!(terminal.data["data"]["run_id"], run_id);
                assert_eq!(terminal.data["data"]["status"], "success");

                let persisted = authenticated(pair.client.get(format!(
                    "{}/flows/{FLOW}/runs/{run_id}",
                    pair.survivor_b.base_url
                )))
                .send()
                .await
                .expect("read completed run through the peer replica");
                assert_eq!(persisted.status(), StatusCode::OK);
                let persisted: Value = persisted.json().await.unwrap();
                assert_eq!(persisted["run_id"], run_id);
                assert_eq!(persisted["status"], "Success");
                assert_eq!(persisted["flow_name"], "Produce one offline reply");
                assert_eq!(persisted["agent_count"], 1);
                assert_eq!(persisted["task_count"], 1);
                assert_eq!(persisted["tags"], json!(["first-sse"]));
            })
        },
    )
    .await;
    mock_server.abort();
}
