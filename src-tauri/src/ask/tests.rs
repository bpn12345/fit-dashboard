use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

use axum::{http::HeaderMap, routing::post, Json, Router};
use serde_json::{json, Value};

use super::*;
use crate::ask_tools::tests::db;

/// One scripted reply from the pretend Claude API: status, body, optional delay.
type Reply = (u16, Value, u64);

struct Mock {
    base: String,
    requests: Arc<Mutex<Vec<(HeaderMap, Value)>>>,
    server: tokio::task::JoinHandle<()>,
}

async fn mock(replies: Vec<Reply>) -> Mock {
    let queue = Arc::new(Mutex::new(VecDeque::from(replies)));
    let requests = Arc::new(Mutex::new(Vec::new()));
    let seen = requests.clone();
    let app = Router::new().route(
        "/v1/messages",
        post(move |headers: HeaderMap, Json(body): Json<Value>| {
            let queue = queue.clone();
            let seen = seen.clone();
            async move {
                seen.lock().unwrap().push((headers, body));
                let (status, reply, delay) = queue.lock().unwrap().pop_front().expect("unexpected extra request");
                if delay > 0 {
                    tokio::time::sleep(Duration::from_millis(delay)).await;
                }
                (axum::http::StatusCode::from_u16(status).unwrap(), Json(reply))
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    Mock { base, requests, server }
}

fn cfg(base: &str) -> AskConfig {
    AskConfig { base_url: base.into(), api_key: "test-key".into(), model: DEFAULT_MODEL.into(), timeout: Duration::from_secs(5) }
}

fn tool_use(id: &str, name: &str, input: Value) -> Reply {
    (200, json!({
        "model": DEFAULT_MODEL, "stop_reason": "tool_use",
        "content": [
            {"type": "thinking", "thinking": "", "signature": "sig-1"},
            {"type": "tool_use", "id": id, "name": name, "input": input}
        ]
    }), 0)
}

fn text(answer: &str) -> Reply {
    (200, json!({"model": DEFAULT_MODEL, "stop_reason": "end_turn", "content": [{"type": "text", "text": answer}]}), 0)
}

#[tokio::test]
async fn answers_with_a_tool_result_and_sends_the_right_request() {
    let db = db();
    let m = mock(vec![
        tool_use("t1", "best_effort", json!({"distance": "5k", "sport": "running", "date_from": null, "date_to": null, "min_distance_km": null, "max_distance_km": null, "limit": 3})),
        text("Your fastest 5 km took 20:50."),
    ])
    .await;
    let out = ask(&db, &cfg(&m.base), "What is my fastest 5k?", &[]).await.unwrap();
    m.server.abort();

    assert_eq!(out.answer, "Your fastest 5 km took 20:50.");
    assert_eq!(out.tool_calls, 1);
    let result = out.result.unwrap();
    assert_eq!(result.kind, "efforts");
    assert_eq!(result.rows[0]["activity_id"], json!(2));

    let requests = m.requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    let (headers, first) = &requests[0];
    assert_eq!(headers["x-api-key"], "test-key");
    assert_eq!(headers["anthropic-version"], "2026-10-21");
    assert_eq!(headers["anthropic-beta"], "server-side-fallback-2026-07-01");
    assert_eq!(first["model"], json!("claude-opus-5-5"));
    assert_eq!(first["output_config"], json!({"effort": "low"}));
    assert_eq!(first["fallbacks"], json!("default"));
    assert_eq!(first["tool_choice"], json!({"type": "auto"}));
    assert!(first.get("temperature").is_none() && first.get("thinking").is_none());
    assert_eq!(first["tools"].as_array().unwrap().len(), 4);

    // Second request replays the assistant turn unchanged and returns one tool_result.
    let second = &requests[1].1;
    let msgs = second["messages"].as_array().unwrap();
    assert_eq!(msgs[1]["content"][0]["signature"], json!("sig-1"), "thinking block must be passed back unchanged");
    assert_eq!(msgs[2]["content"][0]["type"], json!("tool_result"));
    assert_eq!(msgs[2]["content"][0]["tool_use_id"], json!("t1"));
    assert_eq!(msgs[2]["content"][0]["is_error"], json!(false));
}

#[tokio::test]
async fn nothing_private_is_sent_to_the_api() {
    let db = db();
    let m = mock(vec![
        tool_use("t1", "list_activities", json!({"limit": 10})),
        text("You have 4 activities."),
    ])
    .await;
    ask(&db, &cfg(&m.base), "List my activities", &[]).await.unwrap();
    m.server.abort();
    for (_, body) in m.requests.lock().unwrap().iter() {
        let s = body.to_string();
        assert!(!s.contains("Secret Town"), "activity name sent");
        assert!(!s.contains("30.5") && !s.contains("97.6"), "coordinates sent");
        assert!(!s.contains(".fit"), "file name sent");
    }
}

#[tokio::test]
async fn follow_ups_include_the_last_three_turns() {
    let db = db();
    let m = mock(vec![text("In 2025 you ran 14 km.")]).await;
    let history: Vec<Turn> = (1..=5).map(|i| Turn { question: format!("q{i}"), answer: format!("a{i}") }).collect();
    ask(&db, &cfg(&m.base), "and in 2025?", &history).await.unwrap();
    m.server.abort();
    let body = &m.requests.lock().unwrap()[0].1;
    let texts: Vec<&str> = body["messages"].as_array().unwrap().iter().map(|m| m["content"].as_str().unwrap()).collect();
    assert_eq!(texts, vec!["q3", "a3", "q4", "a4", "q5", "a5", "and in 2025?"]);
}

#[tokio::test]
async fn bad_tool_arguments_go_back_to_the_model_as_errors() {
    let db = db();
    let m = mock(vec![
        tool_use("t1", "best_effort", json!({"distance": "3k"})),
        text("I can only look up 1k, 5k, 10k, half and full marathon efforts."),
    ])
    .await;
    let out = ask(&db, &cfg(&m.base), "fastest 3k?", &[]).await.unwrap();
    m.server.abort();
    assert!(out.result.is_none());
    let second = &m.requests.lock().unwrap()[1].1;
    assert_eq!(second["messages"][2]["content"][0]["is_error"], json!(true));
}

#[tokio::test]
async fn stops_after_three_tool_calls() {
    let db = db();
    let call = |id: &str| tool_use(id, "list_activities", json!({}));
    let m = mock(vec![call("a"), call("b"), call("c"), call("d")]).await;
    let err = ask(&db, &cfg(&m.base), "loop forever", &[]).await.unwrap_err();
    m.server.abort();
    assert_eq!(err.status, 422);
    assert_eq!(m.requests.lock().unwrap().len(), 4, "the fourth call is refused, not run");
}

#[tokio::test]
async fn api_errors_become_clear_messages() {
    let db = db();
    for (status, expected) in [(401, 401), (429, 429), (500, 502)] {
        let m = mock(vec![(status, json!({"type": "error", "error": {"type": "x", "message": "nope"}}), 0)]).await;
        let err = ask(&db, &cfg(&m.base), "fastest 5k", &[]).await.unwrap_err();
        m.server.abort();
        assert_eq!(err.status, expected, "HTTP {status}");
    }
}

#[tokio::test]
async fn refusal_and_timeout_are_reported() {
    let db = db();
    let m = mock(vec![(200, json!({"model": DEFAULT_MODEL, "stop_reason": "refusal", "content": []}), 0)]).await;
    assert_eq!(ask(&db, &cfg(&m.base), "fastest 5k", &[]).await.unwrap_err().status, 422);
    m.server.abort();

    let m = mock(vec![(200, json!({}), 3_000)]).await;
    let mut short = cfg(&m.base);
    short.timeout = Duration::from_millis(300);
    assert_eq!(ask(&db, &short, "fastest 5k", &[]).await.unwrap_err().status, 504);
    m.server.abort();
}

#[tokio::test]
async fn empty_or_huge_questions_are_rejected_without_calling_the_api() {
    let db = db();
    let cfg = cfg("http://127.0.0.1:9");
    assert_eq!(ask(&db, &cfg, "   ", &[]).await.unwrap_err().status, 400);
    assert_eq!(ask(&db, &cfg, &"x".repeat(501), &[]).await.unwrap_err().status, 400);
}

/// Golden questions against the real Claude API (costs a few cents). Ignored by default; run with
/// ANTHROPIC_API_KEY set: cargo test --features web golden -- --ignored --nocapture
#[tokio::test]
#[ignore = "calls the real Claude API"]
async fn golden_questions_pick_the_expected_tool_live() {
    let api_key = std::env::var("ANTHROPIC_API_KEY").expect("ANTHROPIC_API_KEY");
    let cfg = AskConfig { base_url: "https://api.anthropic.com".into(), api_key, model: DEFAULT_MODEL.into(), timeout: TIMEOUT };
    let db = db();
    let cases = [
        ("What's my fastest 5k?", "efforts"),
        ("Best 10k time ever", "efforts"),
        ("Fastest 1 km this year", "efforts"),
        ("Longest run", "activities"),
        ("Top 3 longest runs of 2026", "activities"),
        ("Which run had the most climbing?", "activities"),
        ("My fastest average pace on a run over 10 km", "activities"),
        ("Highest average heart rate run", "activities"),
        ("Longest run by time", "activities"),
        ("How many km did I run per month in 2026?", "totals"),
        ("Runs per year", "totals"),
        ("Hours of running per week this year", "totals"),
        ("How many walks have I done?", "activities"),
        ("Show my runs from February 2026", "activities"),
        ("Runs longer than 10 km", "activities"),
    ];
    let mut misses = Vec::new();
    for (q, kind) in cases {
        match ask(&db, &cfg, q, &[]).await {
            Ok(a) if a.result.as_ref().map(|r| r.kind) == Some(kind) => println!("ok   {q} -> {}", a.answer),
            Ok(a) => misses.push(format!("{q}: got {:?}", a.result.map(|r| r.kind))),
            Err(e) => misses.push(format!("{q}: error {}", e.message)),
        }
    }
    assert!(misses.is_empty(), "misses: {misses:#?}");
}
