//! Streaming client for any OpenAI-compatible /v1/chat/completions endpoint.

use std::io::BufRead;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

pub enum LlmEvent {
    /// Source language as identified by the model (ISO 639-1).
    Detected(String),
    Token(String),
    Done {
        tokens_per_sec: f64,
        tokens: u64,
    },
    Error(String),
}

pub struct Request {
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub system: String,
    pub user: String,
    pub temperature: f32,
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(10)))
        .http_status_as_error(false)
        .build()
        .into()
}

pub fn join(base: &str, path: &str) -> String {
    format!(
        "{}/{}",
        base.trim_end_matches('/'),
        path.trim_start_matches('/')
    )
}

/// Runs in a worker thread; sends events until Done/Error.
pub fn stream(req: Request, tx: Sender<LlmEvent>, cancel: Arc<AtomicBool>, wake: impl Fn()) {
    let r = run(&req, &tx, &cancel, &wake);
    if let Err(e) = r {
        let _ = tx.send(LlmEvent::Error(e.to_string()));
    }
    wake();
}

fn run(
    req: &Request,
    tx: &Sender<LlmEvent>,
    cancel: &AtomicBool,
    wake: &dyn Fn(),
) -> anyhow::Result<()> {
    let body = serde_json::json!({
        "model": if req.model.is_empty() { "default" } else { req.model.as_str() },
        "stream": true,
        "temperature": req.temperature,
        "messages": [
            {"role": "system", "content": req.system},
            {"role": "user", "content": req.user},
        ],
        // llama-server extras (ignored elsewhere): report timings in the last chunk
        "timings_per_token": false,
        "cache_prompt": true,
    });
    let mut r = agent()
        .post(join(&req.base_url, "chat/completions"))
        .header("Content-Type", "application/json");
    if !req.api_key.is_empty() {
        r = r.header("Authorization", format!("Bearer {}", req.api_key));
    }
    let mut resp = r.send_json(&body)?;
    if resp.status().as_u16() >= 400 {
        let code = resp.status().as_u16();
        let text = resp.body_mut().read_to_string().unwrap_or_default();
        anyhow::bail!(
            "HTTP {code}: {}",
            text.chars().take(400).collect::<String>()
        );
    }
    let reader = std::io::BufReader::new(resp.body_mut().with_config().limit(u64::MAX).reader());

    let mut first: Option<Instant> = None;
    let mut count = 0u64;
    let mut server_tps: Option<f64> = None;
    let mut server_tokens: Option<u64> = None;
    let mut in_think = false;

    for line in reader.lines() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let line = line?;
        let Some(data) = line.strip_prefix("data:") else {
            continue;
        };
        let data = data.trim();
        if data == "[DONE]" {
            break;
        }
        let Ok(v) = serde_json::from_str::<serde_json::Value>(data) else {
            continue;
        };
        if let Some(t) = v.get("timings") {
            server_tps = t.get("predicted_per_second").and_then(|x| x.as_f64());
            server_tokens = t.get("predicted_n").and_then(|x| x.as_u64());
        }
        if let Some(u) = v.get("usage").and_then(|u| u.get("completion_tokens")) {
            server_tokens = server_tokens.or(u.as_u64());
        }
        let delta = v["choices"][0]["delta"]["content"].as_str().unwrap_or("");
        if delta.is_empty() {
            continue;
        }
        if first.is_none() {
            first = Some(Instant::now());
        }
        count += 1;
        // Hide <think>…</think> blocks from reasoning models.
        let mut out = String::new();
        let mut rest = delta;
        loop {
            if in_think {
                match rest.find("</think>") {
                    Some(i) => {
                        in_think = false;
                        rest = &rest[i + 8..];
                    }
                    None => break,
                }
            } else {
                match rest.find("<think>") {
                    Some(i) => {
                        out.push_str(&rest[..i]);
                        in_think = true;
                        rest = &rest[i + 7..];
                    }
                    None => {
                        out.push_str(rest);
                        break;
                    }
                }
            }
        }
        if !out.is_empty() {
            let _ = tx.send(LlmEvent::Token(out));
            wake();
        }
    }
    let tps = server_tps.unwrap_or_else(|| {
        let secs = first.map(|f| f.elapsed().as_secs_f64()).unwrap_or(0.0);
        if secs > 0.0 && count > 1 {
            (count - 1) as f64 / secs
        } else {
            0.0
        }
    });
    let _ = tx.send(LlmEvent::Done {
        tokens_per_sec: tps,
        tokens: server_tokens.unwrap_or(count),
    });
    Ok(())
}

/// GET /models — list of model ids offered by the endpoint.
pub fn list_models(base_url: &str, api_key: &str) -> anyhow::Result<Vec<String>> {
    let mut r = agent().get(join(base_url, "models"));
    if !api_key.is_empty() {
        r = r.header("Authorization", format!("Bearer {api_key}"));
    }
    let mut resp = r.call()?;
    if resp.status().as_u16() >= 400 {
        anyhow::bail!("HTTP {}", resp.status().as_u16());
    }
    let v: serde_json::Value = resp.body_mut().read_json()?;
    Ok(v["data"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|m| m["id"].as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default())
}

/// GET {root}/health — llama-server readiness (200 = model loaded).
pub fn health(root: &str) -> bool {
    agent()
        .get(join(root, "health"))
        .call()
        .map(|r| r.status().as_u16() == 200)
        .unwrap_or(false)
}

/// Ask the model which language `text` is in. Returns an ISO 639-1 code from `allowed`.
/// Short, deterministic, non-streaming call done before the translation.
pub fn detect_language(
    base_url: &str,
    api_key: &str,
    model: &str,
    text: &str,
    allowed: &[&str],
) -> anyhow::Result<String> {
    let sample: String = text.chars().take(600).collect();
    let body = serde_json::json!({
        "model": if model.is_empty() { "default" } else { model },
        "stream": false,
        "temperature": 0.0,
        "max_tokens": 8,
        "messages": [
            {"role": "system", "content": format!(
                "You are a language identifier. Reply with exactly one ISO 639-1 code (two lowercase letters) \
                 of the language the user's text is written in, nothing else. Distinguish Czech (cs) from Slovak (sk) carefully. \
                 Possible codes: {}.", allowed.join(", "))},
            {"role": "user", "content": sample},
        ],
    });
    let mut r = agent()
        .post(join(base_url, "chat/completions"))
        .header("Content-Type", "application/json");
    if !api_key.is_empty() {
        r = r.header("Authorization", format!("Bearer {api_key}"));
    }
    let mut resp = r.send_json(&body)?;
    if resp.status().as_u16() >= 400 {
        anyhow::bail!("HTTP {}", resp.status().as_u16());
    }
    let v: serde_json::Value = resp.body_mut().read_json()?;
    let answer = v["choices"][0]["message"]["content"]
        .as_str()
        .unwrap_or("")
        .to_lowercase();
    // Strip possible <think> blocks, then find the first allowed code.
    let answer = match answer.rfind("</think>") {
        Some(i) => answer[i + 8..].to_string(),
        None => answer,
    };
    answer
        .split(|c: char| !c.is_ascii_alphabetic())
        .find(|w| allowed.contains(w))
        .map(String::from)
        .ok_or_else(|| anyhow::anyhow!("model answered '{}'", answer.trim()))
}
