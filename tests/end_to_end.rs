// ==============================================================
// Name:    end_to_end
// Goal:    Drive the adapter over HTTP against fake WaveSpeed and Kie
//          servers, as Lumiverse's OpenAI provider would.
// ==============================================================

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine;
use serde_json::{Value, json};

use openai_image_adapter::catalog::Catalog;
use openai_image_adapter::config::{Config, ProviderEndpoint};
use openai_image_adapter::prompt::PromptRules;
use openai_image_adapter::server::{AppState, router};

const RESULT_BYTES: &[u8] = b"\x89PNG fake result";

/// What the fake providers received, and how often they were polled.
#[derive(Clone, Default)]
struct Seen {
    bodies: Arc<Mutex<Vec<(String, Value)>>>,
    polls: Arc<Mutex<u32>>,
    base: Arc<Mutex<String>>,
    /// When true, tasks never finish.
    stall: Arc<Mutex<bool>>,
}

impl Seen {
    fn record(&self, route: &str, body: Value) {
        self.bodies.lock().unwrap().push((route.to_string(), body));
    }
    fn body(&self, route: &str) -> Value {
        let bodies = self.bodies.lock().unwrap();
        bodies
            .iter()
            .find(|(r, _)| r == route)
            .map(|(_, b)| b.clone())
            .unwrap_or(Value::Null)
    }
    /// Pending on the first poll, done on the next ones.
    fn next_poll_done(&self) -> bool {
        let mut polls = self.polls.lock().unwrap();
        *polls += 1;
        *polls > 1 && !*self.stall.lock().unwrap()
    }
    fn result_url(&self) -> String {
        format!("{}/files/result.png", self.base.lock().unwrap())
    }
}

fn fake_providers(seen: Seen) -> Router {
    Router::new()
        .route(
            "/api/v3/{*model}",
            post(|State(s): State<Seen>, Path(model): Path<String>, Json(b): Json<Value>| async move {
                s.record(&format!("ws:{model}"), b);
                Json(json!({ "code": 200, "data": { "id": "pred-1", "status": "created" } }))
            })
            .get(|State(s): State<Seen>, Path(path): Path<String>| async move {
                assert_eq!(path, "predictions/pred-1/result");
                let data = if s.next_poll_done() {
                    json!({ "status": "completed", "outputs": [s.result_url()] })
                } else {
                    json!({ "status": "processing", "outputs": [] })
                };
                Json(json!({ "code": 200, "data": data }))
            }),
        )
        .route(
            "/api/file-base64-upload",
            post(|State(s): State<Seen>, Json(b): Json<Value>| async move {
                s.record("kie:upload", b);
                Json(json!({ "success": true, "code": 200, "data": { "downloadUrl": "https://tmp/source-0.png" } }))
            }),
        )
        .route(
            "/api/v1/jobs/createTask",
            post(|State(s): State<Seen>, Json(b): Json<Value>| async move {
                s.record("kie:create", b);
                Json(json!({ "code": 200, "msg": "success", "data": { "taskId": "task-1" } }))
            }),
        )
        .route(
            "/api/v1/jobs/recordInfo",
            get(|State(s): State<Seen>, Query(q): Query<std::collections::HashMap<String, String>>| async move {
                assert_eq!(q.get("taskId").map(String::as_str), Some("task-1"));
                let data = if s.next_poll_done() {
                    let result = json!({ "resultUrls": [s.result_url()] }).to_string();
                    json!({ "state": "success", "resultJson": result })
                } else {
                    json!({ "state": "generating" })
                };
                Json(json!({ "code": 200, "msg": "success", "data": data }))
            }),
        )
        .route("/files/result.png", get(|| async { RESULT_BYTES }))
        .with_state(seen)
}

async fn spawn(app: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

/// Starts the fake providers and the adapter; returns the adapter URL.
async fn start(adapter_token: Option<&str>) -> (String, Seen) {
    start_with_wait(adapter_token, Duration::from_secs(5)).await
}

async fn start_with_wait(adapter_token: Option<&str>, max_wait: Duration) -> (String, Seen) {
    start_with(adapter_token, max_wait, PromptRules::default()).await
}

async fn start_with(
    adapter_token: Option<&str>,
    max_wait: Duration,
    prompt: PromptRules,
) -> (String, Seen) {
    let seen = Seen::default();
    let fake = spawn(fake_providers(seen.clone())).await;
    *seen.base.lock().unwrap() = fake.clone();
    let config = Config {
        port: 0,
        poll_interval: Duration::from_millis(5),
        max_wait,
        adapter_token: adapter_token.map(str::to_string),
        wavespeed: ProviderEndpoint {
            base_url: fake.clone(),
            api_key: None,
        },
        kie: ProviderEndpoint {
            base_url: fake.clone(),
            api_key: Some("kie-env-key".into()),
        },
        kie_upload_base_url: fake,
        models_file: None,
        prompt,
    };
    let state = AppState::new(config, Catalog::builtin().unwrap()).unwrap();
    (spawn(router(state)).await, seen)
}

fn decode(body: &Value) -> Vec<u8> {
    let b64 = body["data"][0]["b64_json"]
        .as_str()
        .expect("b64_json in the answer");
    base64::engine::general_purpose::STANDARD
        .decode(b64)
        .unwrap()
}

#[tokio::test]
async fn wavespeed_generation_returns_the_image() {
    let (adapter, seen) = start(None).await;
    let res = reqwest::Client::new()
        .post(format!("{adapter}/v1/images/generations"))
        .bearer_auth("ws-user-key")
        .json(&json!({
            "model": "wavespeed/seedream-v5.5", "prompt": "a lighthouse", "n": 1,
            "size": "1536x1024", "response_format": "b64_json"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    assert_eq!(decode(&res.json().await.unwrap()), RESULT_BYTES);
    let sent = seen.body("ws:bytedance/seedream-v5.5");
    assert_eq!(
        sent,
        json!({ "prompt": "a lighthouse", "aspect_ratio": "3:2", "resolution": "1.5k" })
    );
}

#[tokio::test]
async fn kie_edit_uploads_the_source_then_returns_the_image() {
    let (adapter, seen) = start(None).await;
    let form = reqwest::multipart::Form::new()
        .text("model", "kie/seedream-5.5")
        .text("prompt", "make it night")
        .text("n", "1")
        .text("response_format", "b64_json")
        .text("output_format", "jpeg")
        .part(
            "image",
            reqwest::multipart::Part::bytes(b"src".to_vec())
                .file_name("source-0.png")
                .mime_str("image/png")
                .unwrap(),
        );
    // No bearer: the Kie key comes from the adapter's environment.
    let res = reqwest::Client::new()
        .post(format!("{adapter}/images/edits"))
        .multipart(form)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    assert_eq!(decode(&res.json().await.unwrap()), RESULT_BYTES);
    let upload = seen.body("kie:upload");
    assert_eq!(upload["base64Data"], "data:image/png;base64,c3Jj");
    let create = seen.body("kie:create");
    assert_eq!(create["model"], "seedream/5-5-image-to-image");
    assert_eq!(
        create["input"]["image_urls"],
        json!(["https://tmp/source-0.png"])
    );
    assert_eq!(create["input"]["output_format"], "jpeg");
    assert!(
        create["input"].get("aspect_ratio").is_none(),
        "edits keep the source ratio"
    );
}

#[tokio::test]
async fn prompt_rules_rewrite_a_scene_edit() {
    let rules = PromptRules {
        style: Some("Style: photorealistic photograph.".into()),
        edit_prefix: Some("Keep the person of image 1.".into()),
    };
    let (adapter, seen) = start_with(None, Duration::from_secs(5), rules).await;
    let form = reqwest::multipart::Form::new()
        .text("model", "wavespeed/seedream-v5.5")
        .text(
            "prompt",
            "A loft at night.
Style: anime, detailed, high quality, vibrant colors.",
        )
        .text("response_format", "b64_json")
        .part(
            "image",
            reqwest::multipart::Part::bytes(b"src".to_vec())
                .file_name("source-0.png")
                .mime_str("image/png")
                .unwrap(),
        );
    let res = reqwest::Client::new()
        .post(format!("{adapter}/v1/images/edits"))
        .bearer_auth("ws-user-key")
        .multipart(form)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    let sent = seen.body("ws:bytedance/seedream-v5.5/edit");
    assert_eq!(
        sent["prompt"],
        "Keep the person of image 1.
A loft at night.
Style: photorealistic photograph."
    );
    assert_eq!(sent["images"], json!(["data:image/png;base64,c3Jj"]));
}

#[tokio::test]
async fn models_lists_the_catalog() {
    let (adapter, _) = start(None).await;
    let body: Value = reqwest::get(format!("{adapter}/v1/models"))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let ids: Vec<&str> = body["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["wavespeed/seedream-v5.5", "kie/seedream-5.5"]);
}

#[tokio::test]
async fn errors_are_openai_shaped() {
    let (adapter, _) = start(None).await;
    let client = reqwest::Client::new();
    let unknown = client
        .post(format!("{adapter}/v1/images/generations"))
        .bearer_auth("k")
        .json(&json!({ "model": "nope", "prompt": "x" }))
        .send()
        .await
        .unwrap();
    assert_eq!(unknown.status(), 400);
    let body: Value = unknown.json().await.unwrap();
    assert_eq!(body["error"]["type"], "invalid_request_error");

    // WaveSpeed has no key in the environment and none was sent.
    let no_key = client
        .post(format!("{adapter}/v1/images/generations"))
        .json(&json!({ "model": "wavespeed/seedream-v5.5", "prompt": "x" }))
        .send()
        .await
        .unwrap();
    assert_eq!(no_key.status(), 401);
}

#[tokio::test]
async fn adapter_token_is_enforced() {
    let (adapter, _) = start(Some("s3cret")).await;
    let client = reqwest::Client::new();
    let send = |token: &'static str| {
        client
            .post(format!("{adapter}/v1/images/generations"))
            .bearer_auth(token)
            .json(&json!({ "model": "kie/seedream-5.5", "prompt": "x" }))
            .send()
    };
    assert_eq!(send("wrong").await.unwrap().status(), 401);
    assert_eq!(send("s3cret").await.unwrap().status(), 200);
}

#[tokio::test]
async fn adapter_token_also_guards_models() {
    let (adapter, _) = start(Some("s3cret")).await;
    let res = reqwest::get(format!("{adapter}/v1/models")).await.unwrap();
    assert_eq!(res.status(), 401);
    let health = reqwest::get(format!("{adapter}/health")).await.unwrap();
    assert_eq!(health.status(), 200);
}

#[tokio::test]
async fn a_stalled_job_ends_with_a_timeout() {
    let (adapter, seen) = start_with_wait(None, Duration::from_millis(100)).await;
    *seen.stall.lock().unwrap() = true;
    let res = reqwest::Client::new()
        .post(format!("{adapter}/v1/images/generations"))
        .bearer_auth("k")
        .json(&json!({ "model": "wavespeed/seedream-v5.5", "prompt": "x" }))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 504);
}
