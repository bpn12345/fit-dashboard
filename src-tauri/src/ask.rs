//! The Ask panel's Claude call. Claude picks one of the fixed query tools in `ask_tools`, the
//! backend runs it, and Claude words a one-sentence answer from the numbers. There is no official
//! Rust SDK, so this calls the Messages API over HTTP with the `reqwest` client already used for
//! Garmin. Only the question, earlier answers in the panel, tool schemas and tool results (IDs,
//! dates, sport, numbers) are sent; activity names and coordinates never leave the machine.

use std::{path::Path, time::Duration};

use anyhow::Result;
use chrono::Local;
use reqwest::{header::HeaderValue, Client, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{
    ask_tools::{self, ToolOutput},
    database::Database,
    garmin_key,
};

pub const DEFAULT_MODEL: &str = "claude-opus-5-5";
pub const MODEL_SETTING: &str = "ai.model";
const API_URL: &str = "https://api.anthropic.com";
const API_VERSION: &str = "2026-10-21";
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
const MAX_TOOL_CALLS: usize = 3;
/// Thinking is always on for Claude Opus 5.5 and counts against max_tokens; this leaves room for
/// it at low effort plus a short answer.
const MAX_TOKENS: u32 = 2048;
pub const TIMEOUT: Duration = Duration::from_secs(20);
const MAX_HISTORY: usize = 3;

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Turn {
    pub question: String,
    pub answer: String,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct AskAnswer {
    pub answer: String,
    /// Output of the last query tool that ran, rendered as cards or bars by the panel.
    pub result: Option<ToolOutput>,
    pub tool_calls: usize,
    pub model: String,
}

/// Errors the panel shows as-is. `status` is what the backend route returns.
#[derive(Debug, PartialEq)]
pub struct AskError {
    pub status: u16,
    pub message: String,
}

impl AskError {
    fn new(status: u16, message: impl Into<String>) -> Self {
        Self { status, message: message.into() }
    }
}

pub struct AskConfig {
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub timeout: Duration,
}

impl AskConfig {
    /// `ANTHROPIC_API_KEY` wins over the key saved in Settings. None when neither is set.
    pub fn from_env_or_store(data_dir: &Path, db: &Database) -> Option<Self> {
        let api_key = std::env::var("ANTHROPIC_API_KEY")
            .ok()
            .filter(|k| !k.trim().is_empty())
            .or_else(|| garmin_key::ANTHROPIC.load(data_dir).ok())?;
        let model = db
            .get_setting(MODEL_SETTING)
            .ok()
            .flatten()
            .filter(|m| !m.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_MODEL.to_string());
        Some(Self { base_url: API_URL.into(), api_key: api_key.trim().to_string(), model, timeout: TIMEOUT })
    }

    pub fn key_source(data_dir: &Path) -> &'static str {
        if std::env::var("ANTHROPIC_API_KEY").map_or(false, |k| !k.trim().is_empty()) {
            "environment"
        } else if garmin_key::ANTHROPIC.exists(data_dir).unwrap_or(false) {
            "settings"
        } else {
            "none"
        }
    }
}

fn system_prompt(today: &str) -> String {
    format!(
        "You answer questions about one person's own workout history in a fitness dashboard. \
Today is {today}. Use the tools to look things up: never estimate or invent a number. \
Pick the single most fitting tool call; use a second call only if the question truly needs it. \
Distances are kilometres and times are seconds in tool results. Dates are UTC calendar days. \
\"This year\", \"last month\" and similar mean calendar periods relative to today. \
\"Fastest 5k\" and similar mean best_effort, not whole activities. \
If no tool can answer the question, say in one sentence what you can answer instead, without calling a tool. \
Reply with one or two plain sentences, no lists or markdown, and do not repeat every row: \
the app shows the matching activities as cards under your answer. \
Write times as h:mm:ss or m:ss and paces as m:ss per km."
    )
}

/// Answers one question. `history` holds earlier turns from the open panel (newest last).
pub async fn ask(db: &Database, cfg: &AskConfig, question: &str, history: &[Turn]) -> Result<AskAnswer, AskError> {
    let question = question.trim();
    if question.is_empty() || question.len() > 500 {
        return Err(AskError::new(400, "Ask a question of up to 500 characters."));
    }
    match tokio::time::timeout(cfg.timeout, run(db, cfg, question, history)).await {
        Ok(result) => result,
        Err(_) => Err(AskError::new(504, "The answer took longer than 20 seconds. Try again or use a suggested question.")),
    }
}

async fn run(db: &Database, cfg: &AskConfig, question: &str, history: &[Turn]) -> Result<AskAnswer, AskError> {
    let client = Client::builder()
        .https_only(cfg.base_url.starts_with("https://"))
        .connect_timeout(Duration::from_secs(10))
        .timeout(cfg.timeout)
        .build()
        .map_err(|_| AskError::new(500, "Could not start the AI client."))?;

    // Earlier turns as plain text only; tool calls from them are not replayed.
    let mut messages: Vec<Value> = Vec::new();
    for t in history.iter().rev().take(MAX_HISTORY).rev() {
        messages.push(json!({"role": "user", "content": t.question}));
        messages.push(json!({"role": "assistant", "content": t.answer}));
    }
    messages.push(json!({"role": "user", "content": question}));

    let system = system_prompt(&Local::now().format("%Y-%m-%d (%A)").to_string());
    let tools = ask_tools::tool_definitions();
    let mut tool_calls = 0usize;
    let mut last_result: Option<ToolOutput> = None;

    loop {
        let body = json!({
            "model": cfg.model,
            "max_tokens": MAX_TOKENS,
            "system": system,
            "tools": tools,
            "tool_choice": {"type": "auto"},
            "output_config": {"effort": "low"},
            "fallbacks": "default",
            "messages": messages,
        });
        let response = send(&client, cfg, &body).await?;
        let stop = response["stop_reason"].as_str().unwrap_or_default();
        let content = response["content"].as_array().cloned().unwrap_or_default();
        let model = response["model"].as_str().unwrap_or(&cfg.model).to_string();

        match stop {
            "refusal" => return Err(AskError::new(422, "The AI declined to answer that question.")),
            "max_tokens" => return Err(AskError::new(502, "The answer was cut off. Try a shorter question.")),
            "tool_use" => {}
            _ => {
                let answer: String = content
                    .iter()
                    .filter(|b| b["type"] == "text")
                    .filter_map(|b| b["text"].as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
                    .trim()
                    .to_string();
                if answer.is_empty() {
                    return Err(AskError::new(502, "The AI returned no answer. Try again."));
                }
                return Ok(AskAnswer { answer, result: last_result, tool_calls, model });
            }
        }

        // Append the assistant turn unchanged (thinking and fallback blocks included), then all
        // tool results in one user message.
        messages.push(json!({"role": "assistant", "content": content}));
        let mut results = Vec::new();
        for block in content.iter().filter(|b| b["type"] == "tool_use") {
            tool_calls += 1;
            if tool_calls > MAX_TOOL_CALLS {
                return Err(AskError::new(422, "That question needed too many lookups. Try asking something more specific."));
            }
            let id = block["id"].as_str().unwrap_or_default();
            let name = block["name"].as_str().unwrap_or_default();
            let (text, is_error) = match ask_tools::run_tool(db, name, &block["input"]) {
                Ok(out) => {
                    let text = serde_json::to_string(&out).unwrap_or_default();
                    last_result = Some(out);
                    (text, false)
                }
                Err(e) => (format!("{e:#}"), true),
            };
            tracing::info!(tool = name, is_error, "ask tool call");
            results.push(json!({"type": "tool_result", "tool_use_id": id, "content": text, "is_error": is_error}));
        }
        if results.is_empty() {
            return Err(AskError::new(502, "The AI asked for a lookup but sent none. Try again."));
        }
        messages.push(json!({"role": "user", "content": results}));
    }
}

async fn send(client: &Client, cfg: &AskConfig, body: &Value) -> Result<Value, AskError> {
    let key = HeaderValue::from_str(&cfg.api_key).map_err(|_| AskError::new(400, "The saved API key is not valid."))?;
    let mut key = key;
    key.set_sensitive(true);
    let response = client
        .post(format!("{}/v1/messages", cfg.base_url))
        .header("x-api-key", key)
        .header("anthropic-version", API_VERSION)
        .header("anthropic-beta", FALLBACK_BETA)
        .json(body)
        .send()
        .await
        .map_err(|e| {
            if e.is_timeout() {
                AskError::new(504, "The answer took longer than 20 seconds. Try again or use a suggested question.")
            } else {
                AskError::new(502, "Could not reach the Claude API. Check your internet connection.")
            }
        })?;
    let status = response.status();
    if status.is_success() {
        return response.json().await.map_err(|_| AskError::new(502, "The Claude API sent an unreadable reply."));
    }
    let detail: String = response
        .json::<Value>()
        .await
        .ok()
        .and_then(|v| v["error"]["message"].as_str().map(str::to_string))
        .unwrap_or_default();
    tracing::warn!(status = status.as_u16(), detail = %detail, "Claude API error");
    Err(match status {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => AskError::new(401, "The Claude API rejected the API key. Check it in Settings → AI assistant."),
        StatusCode::TOO_MANY_REQUESTS => AskError::new(429, "Too many questions right now. Wait a moment and try again."),
        StatusCode::BAD_REQUEST | StatusCode::NOT_FOUND => AskError::new(502, format!("The Claude API refused the request: {detail}")),
        _ => AskError::new(502, "The Claude API is having trouble. Try again shortly."),
    })
}

#[cfg(test)]
mod tests;
