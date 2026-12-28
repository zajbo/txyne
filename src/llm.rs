//! Streaming client for any OpenAI-compatible /v1/chat/completions endpoint.

use std::io::BufRead;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub enum LlmEvent {
    /// Source language as identified by the model (ISO 639-1).
    Detected(String),
    Token(String),
    Done { tokens_per_sec: f64, tokens: u64 },
    Error(String),
}

#[derive(Clone)]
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
    format!("{}/{}", base.trim_end_matches('/'), path.trim_start_matches('/'))
}

/// Runs in a worker thread; sends events until Done/Error.
/// Streams one request. Tokens go to `tx` as they arrive. With `finish` the closing `Done`
/// event is sent too; otherwise the caller sends it. Returns (tokens per second, tokens).
fn run(
    req: &Request,
    tx: &Sender<LlmEvent>,
    cancel: &AtomicBool,
    wake: &dyn Fn(),
    finish: bool,
    on_out: &dyn Fn(usize),
) -> anyhow::Result<(f64, u64)> {
    let mut streamed = 0usize;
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
        anyhow::bail!("HTTP {code}: {}", text.chars().take(400).collect::<String>());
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
        let Some(data) = line.strip_prefix("data:") else { continue };
        let data = data.trim();
        if data == "[DONE]" {
            break;
        }
        let Ok(v) = serde_json::from_str::<serde_json::Value>(data) else { continue };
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
            streamed += out.chars().count();
            on_out(streamed);
            let _ = tx.send(LlmEvent::Token(out));
            wake();
        }
    }
    let tps = server_tps.unwrap_or_else(|| {
        let secs = first.map(|f| f.elapsed().as_secs_f64()).unwrap_or(0.0);
        if secs > 0.0 && count > 1 { (count - 1) as f64 / secs } else { 0.0 }
    });
    let tokens = server_tokens.unwrap_or(count);
    if finish {
        let _ = tx.send(LlmEvent::Done { tokens_per_sec: tps, tokens });
    }
    Ok((tps, tokens))
}

/// Longest piece of text sent to the model in one request. Keeps the prompt
/// plus the translation well inside the context size (8192 tokens by default).
pub const CHUNK_CHARS: usize = 3000;

/// Translates `text` piece by piece and streams the result as one translation.
/// Pieces are separated by a blank line; the final `Done` carries the totals.
pub fn translate_chunks(
    template: Request,
    text: &str,
    tx: Sender<LlmEvent>,
    cancel: Arc<AtomicBool>,
    wake: impl Fn() + Clone,
    progress: bool,
) {
    let mut tokens = 0u64;
    let mut tps = 0.0;
    let chunks = split_chunks(text, CHUNK_CHARS);
    let parts = chunks.len();
    // With progress (the text route, keep formatting off) the row shows an approximate percent
    // of this file: finished source text plus the output streamed for the current part.
    // It never goes back and stays below 100 until the job is done.
    let total: usize = chunks.iter().map(|c| c.chars().count()).sum::<usize>().max(1);
    let done_chars = std::cell::Cell::new(0usize);
    let shown = std::cell::Cell::new(0usize);
    let note_for = |k: usize, pct: usize| -> String {
        let part = if parts > 1 { format!(" · part {} of {parts}", k + 1) } else { String::new() };
        format!("Translating ~{pct}%{part}")
    };
    for (k, chunk) in chunks.into_iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let chunk_len = chunk.chars().count().max(1);
        if progress {
            crate::ocr::set_note(&note_for(k, shown.get()));
        } else if parts > 1 {
            // Only a long text has parts; the row shows "part k of N" for it.
            crate::ocr::set_note(&format!("Part {} of {parts}", k + 1));
        }
        if k > 0 {
            let _ = tx.send(LlmEvent::Token("\n\n".into()));
            wake();
        }
        let req = Request {
            base_url: template.base_url.clone(),
            api_key: template.api_key.clone(),
            model: template.model.clone(),
            system: template.system.clone(),
            user: chunk,
            temperature: template.temperature,
        };
        let on_out = |streamed: usize| {
            if !progress {
                return;
            }
            // The output is not yet known in full, so a part counts as at most 95% until it ends.
            let frac = (streamed as f64 / chunk_len as f64).min(0.95);
            let pct = ((done_chars.get() as f64 + frac * chunk_len as f64) * 100.0 / total as f64) as usize;
            let pct = pct.clamp(shown.get(), 99);
            shown.set(pct);
            crate::ocr::set_note(&note_for(k, pct));
        };
        match run(&req, &tx, &cancel, &wake, false, &on_out) {
            Ok((piece_tps, piece_tokens)) => {
                tps = piece_tps;
                tokens += piece_tokens;
                done_chars.set(done_chars.get() + chunk_len);
            }
            Err(e) => {
                crate::ocr::set_note("");
                let _ = tx.send(LlmEvent::Error(e.to_string()));
                wake();
                return;
            }
        }
    }
    crate::ocr::set_note("");
    let _ = tx.send(LlmEvent::Done { tokens_per_sec: tps, tokens });
    wake();
}

/// Splits text into pieces of at most about `max` characters, cutting at line ends
/// where possible and at spaces for very long lines. Blank pieces are dropped.
pub fn split_chunks(text: &str, max: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut cur_len = 0usize;
    for line in text.split_inclusive('\n') {
        let mut line = line.to_string();
        while line.chars().count() > max {
            let head: String = line.chars().take(max).collect();
            let cut = head.rfind(' ').filter(|&p| p > 0).unwrap_or(head.len());
            if !cur.trim().is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            cur_len = 0;
            out.push(line[..cut].to_string());
            line = line[cut..].trim_start().to_string();
        }
        let len = line.chars().count();
        if cur_len + len > max && !cur.trim().is_empty() {
            out.push(std::mem::take(&mut cur));
            cur_len = 0;
        }
        cur.push_str(&line);
        cur_len += len;
    }
    if !cur.trim().is_empty() {
        out.push(cur);
    }
    out.retain(|c| !c.trim().is_empty());
    out
}

#[cfg(test)]
mod chunk_tests {
    use super::split_chunks;

    #[test]
    fn short_text_is_one_piece() {
        assert_eq!(split_chunks("Ahoj\nsvět", 100), vec!["Ahoj\nsvět".to_string()]);
    }

    #[test]
    fn long_text_is_split_and_nothing_lost() {
        let text: String = (0..200).map(|i| format!("Řádek číslo {i} s textem.\n")).collect();
        let parts = split_chunks(&text, 300);
        assert!(parts.len() > 5);
        assert!(parts.iter().all(|p| p.chars().count() <= 300));
        let joined: String = parts.concat();
        assert_eq!(joined.replace(' ', "").replace('\n', ""), text.replace(' ', "").replace('\n', ""));
    }

    #[test]
    fn very_long_line_is_cut_at_spaces() {
        let text = "slovo ".repeat(100);
        let parts = split_chunks(&text, 50);
        assert!(parts.iter().all(|p| p.chars().count() <= 50));
        assert!(parts.len() >= 10);
    }
}
/// One blocking, non-streamed chat request. Returns the answer without any `<think>` block.
/// Used for whole-file translation, where the caller needs the complete text at once.
pub fn complete(
    base_url: &str,
    api_key: &str,
    model: &str,
    system: &str,
    user: &str,
    temperature: f32,
) -> anyhow::Result<String> {
    let mut body = serde_json::json!({
        "model": if model.is_empty() { "default" } else { model },
        "stream": false,
        "temperature": temperature,
        "messages": [
            {"role": "system", "content": system},
            {"role": "user", "content": user},
        ],
    });
    let answer = chat_answer(base_url, api_key, &mut body)?;
    if answer.contains("<think>") && !answer.contains("</think>") {
        anyhow::bail!("model did not finish its answer");
    }
    Ok(match answer.rfind("</think>") {
        Some(i) => answer[i + 8..].trim().to_string(),
        None => answer.trim().to_string(),
    })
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
        .map(|a| a.iter().filter_map(|m| m["id"].as_str().map(String::from)).collect())
        .unwrap_or_default())
}

thread_local! {
    /// Stop flag of the job that runs on this thread (set by `set_stop_flag`).
    static STOP: std::cell::RefCell<Option<Arc<AtomicBool>>> = const { std::cell::RefCell::new(None) };
}

/// Makes the image requests of this thread stop when `flag` is set. A stopped request is streamed, and its
/// connection is dropped at once, so the server stops generating instead of finishing the answer for nobody.
pub fn set_stop_flag(flag: Arc<AtomicBool>) {
    STOP.with(|s| *s.borrow_mut() = Some(flag));
}

fn stop_flag() -> Option<Arc<AtomicBool>> {
    STOP.with(|s| s.borrow().clone())
}

/// True when the job on this thread has been stopped. Long waits (starting the model) check it.
pub fn stop_requested() -> bool {
    stop_flag().is_some_and(|f| f.load(Ordering::Relaxed))
}

/// Sends a chat request and returns the answer text. On a thread with a stop flag the answer is streamed,
/// and the connection is dropped as soon as the flag is set, so the server stops generating.
fn chat_answer(base_url: &str, api_key: &str, body: &mut serde_json::Value) -> anyhow::Result<String> {
    use std::io::Read as _;
    let stop = stop_flag();
    if stop.is_some() {
        body["stream"] = serde_json::json!(true);
    }
    let mut r = agent()
        .post(join(base_url, "chat/completions"))
        .header("Content-Type", "application/json");
    if !api_key.is_empty() {
        r = r.header("Authorization", format!("Bearer {api_key}"));
    }
    let mut resp = r.send_json(&*body)?;
    if resp.status().as_u16() >= 400 {
        let code = resp.status().as_u16();
        let mut text = String::new();
        resp.body_mut().with_config().limit(u64::MAX).reader().read_to_string(&mut text).ok();
        anyhow::bail!("HTTP {code}: {}", text.chars().take(400).collect::<String>());
    }
    match stop {
        Some(stop) => {
            let reader = std::io::BufReader::new(resp.body_mut().with_config().limit(u64::MAX).reader());
            let mut out = String::new();
            for line in reader.lines() {
                if stop.load(Ordering::Relaxed) {
                    // Leaving the loop drops the response, which closes the connection.
                    anyhow::bail!("Cancelled");
                }
                let line = line?;
                let Some(data) = line.strip_prefix("data:") else { continue };
                let data = data.trim();
                if data == "[DONE]" {
                    break;
                }
                let Ok(v) = serde_json::from_str::<serde_json::Value>(data) else { continue };
                if let Some(t) = v["choices"][0]["delta"]["content"].as_str() {
                    out.push_str(t);
                }
            }
            Ok(out)
        }
        None => {
            let v: serde_json::Value = resp.body_mut().read_json()?;
            Ok(v["choices"][0]["message"]["content"].as_str().unwrap_or("").to_string())
        }
    }
}

/// Reads the text in an image with a vision model (OCR). One request; streamed only when a stop flag is set.
/// The image goes inline as a base64 data URL, which Ollama, LM Studio and cloud APIs accept.
pub fn read_image(
    base_url: &str,
    api_key: &str,
    model: &str,
    prompt: &str,
    bytes: &[u8],
    mime: &str,
    timeout: Duration,
) -> anyhow::Result<String> {
    read_image_limited(base_url, api_key, model, prompt, bytes, mime, timeout, None)
}

/// Like `read_image`, with an output limit and thinking switched off, for short answers such as one line of text.
#[allow(clippy::too_many_arguments)]
pub fn read_image_limited(
    base_url: &str,
    api_key: &str,
    model: &str,
    prompt: &str,
    bytes: &[u8],
    mime: &str,
    timeout: Duration,
    max_tokens: Option<u32>,
) -> anyhow::Result<String> {
    use base64::Engine as _;
    use std::io::Read as _;
    let data_url = format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    );
    let mut body = serde_json::json!({
        "model": if model.is_empty() { "default" } else { model },
        "stream": false,
        "temperature": 0.0,
        "messages": [{
            "role": "user",
            "content": [
                {"type": "text", "text": prompt},
                {"type": "image_url", "image_url": {"url": data_url}},
            ],
        }],
    });
    if let Some(n) = max_tokens {
        body["max_tokens"] = serde_json::json!(n);
        body["chat_template_kwargs"] = serde_json::json!({"enable_thinking": false});
    }
    let stop = stop_flag();
    if stop.is_some() {
        body["stream"] = serde_json::json!(true);
    }
    let ocr: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_global(Some(timeout))
        .http_status_as_error(false)
        .build()
        .into();
    let mut r = ocr
        .post(join(base_url, "chat/completions"))
        .header("Content-Type", "application/json");
    if !api_key.is_empty() {
        r = r.header("Authorization", format!("Bearer {api_key}"));
    }
    let mut resp = r.send_json(&body).map_err(|e| match e {
        ureq::Error::Timeout(_) => anyhow::anyhow!(
            "The image model did not answer within {} s. Check the endpoint and that the model accepts images.",
            timeout.as_secs()
        ),
        other => anyhow::anyhow!("Image reading failed: {other}"),
    })?;
    let code = resp.status().as_u16();
    let out = if let Some(stop) = stop {
        if code >= 400 {
            let mut text = String::new();
            resp.body_mut().with_config().limit(u64::MAX).reader().read_to_string(&mut text)?;
            anyhow::bail!("HTTP {code}: {}", text.chars().take(400).collect::<String>());
        }
        let reader = std::io::BufReader::new(resp.body_mut().with_config().limit(u64::MAX).reader());
        let mut out = String::new();
        for line in reader.lines() {
            if stop.load(Ordering::Relaxed) {
                // Leaving the loop drops the response, which closes the connection.
                anyhow::bail!("Cancelled");
            }
            let line = line?;
            let Some(data) = line.strip_prefix("data:") else { continue };
            let data = data.trim();
            if data == "[DONE]" {
                break;
            }
            let Ok(v) = serde_json::from_str::<serde_json::Value>(data) else { continue };
            if let Some(t) = v["choices"][0]["delta"]["content"].as_str() {
                out.push_str(t);
            }
        }
        out.trim().to_string()
    } else {
        let mut text = String::new();
        resp.body_mut()
            .with_config()
            .limit(u64::MAX)
            .reader()
            .read_to_string(&mut text)?;
        if code >= 400 {
            anyhow::bail!("HTTP {code}: {}", text.chars().take(400).collect::<String>());
        }
        let v: serde_json::Value = serde_json::from_str(&text)?;
        v["choices"][0]["message"]["content"].as_str().unwrap_or("").trim().to_string()
    };
    log::info!("image model {model}: {} characters back", out.len());
    if out.is_empty() {
        anyhow::bail!("The model returned no text for this image.");
    }
    Ok(out)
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
    let mut body = serde_json::json!({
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

    let answer = chat_answer(base_url, api_key, &mut body)?.to_lowercase();
    // A reasoning block that was cut off before its end holds no answer.
    if answer.contains("<think>") && !answer.contains("</think>") {
        anyhow::bail!("model did not finish its answer");
    }
    let answer = match answer.rfind("</think>") {
        Some(i) => answer[i + 8..].to_string(),
        None => answer,
    };
    // The answer must start with the code. A longer reply that merely contains a two-letter
    // word (such as "is" or "it") must not be read as a language.
    answer
        .trim()
        .split(|c: char| !c.is_ascii_alphabetic())
        .find(|w| !w.is_empty())
        .filter(|w| allowed.contains(w))
        .map(String::from)
        .ok_or_else(|| anyhow::anyhow!("model answered '{}'", answer.trim()))
}

#[cfg(test)]
mod stream_tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc::channel;

    /// Serves `n` chat completions on localhost; each answers with "T<k>" streamed as one token.
    fn mock_server(n: usize) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for k in 0..n {
                let (mut sock, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(sock.try_clone().unwrap());
                let mut len = 0usize;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" || line.is_empty() {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0u8; len];
                reader.read_exact(&mut body).unwrap();
                let body = format!(
                    "data: {{\"choices\":[{{\"delta\":{{\"content\":\"T{k}\"}}}}]}}\n\ndata: [DONE]\n\n"
                );
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n{body}"
                );
                sock.write_all(resp.as_bytes()).unwrap();
            }
        });
        format!("http://{addr}")
    }

    #[test]
    fn image_is_sent_inline_and_text_comes_back() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(sock.try_clone().unwrap());
            let mut len = 0usize;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap();
                }
            }
            let mut body = vec![0u8; len];
            reader.read_exact(&mut body).unwrap();
            let sent = String::from_utf8(body).unwrap();
            assert!(sent.contains("\"image_url\""));
            assert!(sent.contains("data:image/png;base64,iVBORw0KGgo="));
            let json = r#"{"choices":[{"message":{"content":"  Ahoj světe  "}}]}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}",
                json.len()
            );
            sock.write_all(resp.as_bytes()).unwrap();
        });
        let base = format!("http://{addr}");
        let out = read_image(&base, "", "vision", "Read the text.", b"\x89PNG\r\n\x1a\n", "image/png", Duration::from_secs(30)).unwrap();
        assert_eq!(out, "Ahoj světe");
        server.join().unwrap();
    }

    #[test]
    fn silent_endpoint_times_out_with_a_message() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        // Accepts the connection and never answers.
        let _hold = std::thread::spawn(move || {
            let (_sock, _) = listener.accept().unwrap();
            std::thread::sleep(Duration::from_secs(5));
        });
        let base = format!("http://{addr}");
        let err = read_image(&base, "", "vision", "Read.", b"x", "image/png", Duration::from_secs(1))
            .unwrap_err()
            .to_string();
        assert!(err.contains("did not answer within 1 s"), "{err}");
    }

    #[test]
    fn long_text_is_sent_in_pieces_and_joined() {
        let text: String = (0..400).map(|i| format!("Odstavec {i} je tady, aby byl dlouhý.\n")).collect();
        let pieces = split_chunks(&text, CHUNK_CHARS).len();
        assert!(pieces >= 3);
        let base = mock_server(pieces);
        let template = Request {
            base_url: base,
            api_key: String::new(),
            model: "m".into(),
            system: "sys".into(),
            user: String::new(),
            temperature: 0.0,
        };
        let (tx, rx) = channel();
        translate_chunks(template, &text, tx, Arc::new(AtomicBool::new(false)), || {}, false);
        let mut out = String::new();
        let mut done = false;
        for ev in rx.try_iter() {
            match ev {
                LlmEvent::Token(t) => out.push_str(&t),
                LlmEvent::Done { .. } => done = true,
                LlmEvent::Error(e) => panic!("error: {e}"),
                _ => {}
            }
        }
        let expected: Vec<String> = (0..pieces).map(|k| format!("T{k}")).collect();
        assert_eq!(out, expected.join("\n\n"));
        assert!(done);
    }
}
