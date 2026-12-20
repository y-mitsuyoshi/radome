//! Server-Sent Events (SSE) parser and live async streaming client (Milestone 3).

use std::time::{Duration, Instant};

use eventsource_stream::Eventsource as _;
use futures_util::StreamExt as _;
use reqwest::{Client, redirect};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::{
    CONNECT_TIMEOUT, ProtocolError, build_header_map, ensure_http_scheme,
    ensure_rustls_crypto_provider,
};

/// Parsed Server-Sent Event frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SseEvent {
    pub id: Option<String>,
    pub event: String,
    pub data: String,
    pub retry_ms: Option<u64>,
}

/// Result returned by [`stream_sse`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SseStreamResult {
    pub status: u16,
    pub final_url: String,
    pub events: Vec<SseEvent>,
    pub last_event_id: Option<String>,
    pub truncated_by_limit: bool,
    pub timed_out: bool,
    pub elapsed_ms: f64,
}

/// Parses a complete SSE stream text into discrete events per the WHATWG `EventSource` spec:
/// - `Last-Event-ID` persists across subsequent events when `id:` is omitted.
/// - `id:` values containing U+0000 NULL are ignored.
/// - Blocks with no `data:` lines do not dispatch spurious events.
pub fn parse_sse_stream(raw: &str) -> Vec<SseEvent> {
    let mut events = Vec::new();
    let mut last_event_id: Option<String> = None;
    let mut event_name: Option<String> = None;
    let mut data_lines: Vec<String> = Vec::new();
    let mut retry_ms: Option<u64> = None;

    for raw_line in raw.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.is_empty() {
            if data_lines.is_empty() {
                // Per WHATWG SSE spec, empty data buffer resets event type without dispatching.
                event_name = None;
                retry_ms = None;
            } else {
                events.push(SseEvent {
                    id: last_event_id.clone(),
                    event: event_name.take().unwrap_or_else(|| "message".to_owned()),
                    data: data_lines.join("\n"),
                    retry_ms: retry_ms.take(),
                });
                data_lines.clear();
            }
            continue;
        }
        if line.starts_with(':') {
            continue;
        }
        let (field, val) = line
            .split_once(':')
            .map_or((line, ""), |(f, v)| (f, v.strip_prefix(' ').unwrap_or(v)));
        match field {
            "id" => {
                if !val.contains('\0') {
                    last_event_id = Some(val.to_owned());
                }
            }
            "event" => {
                event_name = Some(val.to_owned());
            }
            "data" => data_lines.push(val.to_owned()),
            "retry" => {
                if let Ok(ms) = val.parse::<u64>() {
                    retry_ms = Some(ms);
                }
            }
            _ => {}
        }
    }

    if !data_lines.is_empty() {
        events.push(SseEvent {
            id: last_event_id,
            event: event_name.unwrap_or_else(|| "message".to_owned()),
            data: data_lines.join("\n"),
            retry_ms,
        });
    }

    events
}

/// Connects to an HTTP(S) SSE endpoint using `reqwest` + `eventsource-stream` and collects
/// up to `max_events` events within `timeout`.
pub async fn stream_sse(
    endpoint: &str,
    headers: &[(String, String)],
    max_events: usize,
    timeout: Duration,
) -> Result<SseStreamResult, ProtocolError> {
    let started = Instant::now();
    let url = Url::parse(endpoint)?;
    ensure_http_scheme(&url)?;
    if url.scheme() == "https" {
        ensure_rustls_crypto_provider();
    }

    let mut req_headers = build_header_map(headers)?;
    if !req_headers.contains_key(reqwest::header::ACCEPT) {
        req_headers.insert(
            reqwest::header::ACCEPT,
            reqwest::header::HeaderValue::from_static("text/event-stream"),
        );
    }
    if !req_headers.contains_key(reqwest::header::CACHE_CONTROL) {
        req_headers.insert(
            reqwest::header::CACHE_CONTROL,
            reqwest::header::HeaderValue::from_static("no-cache"),
        );
    }

    let client = Client::builder()
        .redirect(redirect::Policy::none())
        .connect_timeout(CONNECT_TIMEOUT)
        .build()?;

    let response = tokio::time::timeout(timeout, client.get(url).headers(req_headers).send())
        .await
        .map_err(|_| ProtocolError::Timeout("SSE connection timed out".to_owned()))??;

    let status = response.status().as_u16();
    let final_url = response.url().to_string();

    if !response.status().is_success() {
        return Err(ProtocolError::Sse(format!(
            "SSE endpoint returned non-success HTTP status {status}"
        )));
    }

    let mut event_stream = response.bytes_stream().eventsource();
    let mut events = Vec::new();
    let mut last_event_id: Option<String> = None;
    let mut truncated_by_limit = false;
    let mut timed_out = false;

    let deadline = started + timeout;

    while events.len() < max_events {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            timed_out = true;
            break;
        };

        match tokio::time::timeout(remaining, event_stream.next()).await {
            Ok(Some(Ok(ev))) => {
                if !ev.id.is_empty() {
                    last_event_id = Some(ev.id.clone());
                }
                let retry_ms = ev.retry.and_then(|dur| u64::try_from(dur.as_millis()).ok());
                let event_type = if ev.event.is_empty() {
                    "message".to_owned()
                } else {
                    ev.event
                };
                events.push(SseEvent {
                    id: last_event_id.clone(),
                    event: event_type,
                    data: ev.data,
                    retry_ms,
                });
            }
            Ok(Some(Err(err))) => {
                return Err(ProtocolError::Sse(format!("SSE stream parse error: {err}")));
            }
            Ok(None) => break,
            Err(_) => {
                timed_out = true;
                break;
            }
        }
    }

    if events.len() >= max_events && !timed_out {
        // Distinguish exact-limit EOF from true truncation without stalling open streams.
        let peek_window = deadline
            .checked_duration_since(Instant::now())
            .map_or(Duration::ZERO, |rem| rem.min(Duration::from_millis(25)));
        match tokio::time::timeout(peek_window, event_stream.next()).await {
            Ok(None) => truncated_by_limit = false,
            Ok(Some(_)) | Err(_) => truncated_by_limit = true,
        }
    }

    Ok(SseStreamResult {
        status,
        final_url,
        events,
        last_event_id,
        truncated_by_limit,
        timed_out,
        elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
    })
}

/// Combines streaming LLM / text chunks from a list of [`SseEvent`]s into a single string.
///
/// Understands `OpenAI` (`choices[0].delta.content`), Anthropic (`delta.text`),
/// Gemini (`candidates[0].content.parts[*].text`), Ollama (`message.content` / `response`),
/// skips `[DONE]` sentinels, and falls back to raw `data` for non-JSON text streams.
pub fn combine_sse_text_chunks(events: &[SseEvent]) -> String {
    let mut combined = String::new();
    for event in events {
        let trimmed = event.data.trim();
        if trimmed.is_empty() || trimmed == "[DONE]" {
            continue;
        }
        if let Ok(json) = serde_json::from_str::<serde_json::Value>(trimmed) {
            if let Some(chunk) = extract_llm_text_delta(&json) {
                combined.push_str(&chunk);
            }
        } else {
            combined.push_str(&event.data);
        }
    }
    combined
}

fn extract_llm_text_delta(json: &serde_json::Value) -> Option<String> {
    // OpenAI / OpenRouter / OpenAI-compatible streaming chunk
    if let Some(content) = json
        .get("choices")
        .and_then(serde_json::Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|choice| choice.get("delta"))
        .and_then(|delta| delta.get("content"))
        .and_then(serde_json::Value::as_str)
    {
        return Some(content.to_owned());
    }

    // Anthropic Messages streaming chunk
    if let Some(text) = json
        .get("delta")
        .and_then(|delta| delta.get("text"))
        .and_then(serde_json::Value::as_str)
    {
        return Some(text.to_owned());
    }

    // Gemini generateContent streaming chunk
    if let Some(parts) = json
        .get("candidates")
        .and_then(serde_json::Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|cand| cand.get("content"))
        .and_then(|content| content.get("parts"))
        .and_then(serde_json::Value::as_array)
    {
        let mut out = String::new();
        for part in parts {
            if let Some(text) = part.get("text").and_then(serde_json::Value::as_str) {
                out.push_str(text);
            }
        }
        if !out.is_empty() {
            return Some(out);
        }
    }

    // Ollama chat / generate streaming chunk
    if let Some(content) = json
        .get("message")
        .and_then(|msg| msg.get("content"))
        .and_then(serde_json::Value::as_str)
    {
        return Some(content.to_owned());
    }
    if let Some(resp) = json.get("response").and_then(serde_json::Value::as_str) {
        return Some(resp.to_owned());
    }

    None
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio::net::TcpListener;

    use super::*;

    #[test]
    fn parse_sse_persists_last_event_id_and_skips_empty_data_blocks() {
        let raw = concat!(
            "id: 42\n",
            "event: custom\n",
            "\n", // no data -> must NOT dispatch an event, but id 42 persists
            "data: first\n",
            "\n",
            "id: bad\0id\n", // NUL in id must be ignored
            "data: second\n",
            "\n",
            "id: 43\n",
            "event: finish\n",
            "retry: 1500\n",
            "data: line1\n",
            "data: line2\n",
            "\n"
        );
        let events = parse_sse_stream(raw);
        assert_eq!(events.len(), 3);

        assert_eq!(events[0].id.as_deref(), Some("42"));
        assert_eq!(events[0].event, "message");
        assert_eq!(events[0].data, "first");

        assert_eq!(events[1].id.as_deref(), Some("42"));
        assert_eq!(events[1].event, "message");
        assert_eq!(events[1].data, "second");

        assert_eq!(events[2].id.as_deref(), Some("43"));
        assert_eq!(events[2].event, "finish");
        assert_eq!(events[2].retry_ms, Some(1500));
        assert_eq!(events[2].data, "line1\nline2");
    }

    #[test]
    fn combine_sse_text_chunks_handles_openai_anthropic_gemini_and_plain() {
        let events = vec![
            SseEvent {
                id: None,
                event: "message".to_owned(),
                data: r#"{"choices":[{"delta":{"content":"Hello "}}]}"#.to_owned(),
                retry_ms: None,
            },
            SseEvent {
                id: None,
                event: "content_block_delta".to_owned(),
                data: r#"{"delta":{"text":"Radome"}}"#.to_owned(),
                retry_ms: None,
            },
            SseEvent {
                id: None,
                event: "message".to_owned(),
                data: r#"{"candidates":[{"content":{"parts":[{"text":"!"}]}}]}"#.to_owned(),
                retry_ms: None,
            },
            SseEvent {
                id: None,
                event: "message".to_owned(),
                data: "[DONE]".to_owned(),
                retry_ms: None,
            },
        ];
        assert_eq!(combine_sse_text_chunks(&events), "Hello Radome!");

        let plain = vec![
            SseEvent {
                id: None,
                event: "message".to_owned(),
                data: "alpha ".to_owned(),
                retry_ms: None,
            },
            SseEvent {
                id: None,
                event: "message".to_owned(),
                data: "beta".to_owned(),
                retry_ms: None,
            },
        ];
        assert_eq!(combine_sse_text_chunks(&plain), "alpha beta");
    }

    #[tokio::test]
    async fn live_stream_sse_receives_events_and_combines_llm_chunks() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut req_buf = vec![0u8; 2048];
            let n = socket.read(&mut req_buf).await.unwrap();
            let req_text = String::from_utf8_lossy(&req_buf[..n]).to_lowercase();
            assert!(req_text.contains("x-stream-token: abc123"));

            let header = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n";
            socket.write_all(header.as_bytes()).await.unwrap();

            let chunks = [
                ": keepalive\n\n",
                "id: evt-1\nevent: token\ndata: {\"choices\":[{\"delta\":{\"content\":\"Hello \"}}]}\n\n",
                "event: token\ndata: {\"choices\":[{\"delta\":{\"content\":\"World\"}}]}\n\n",
                "data: [DONE]\n\n",
            ];
            for chunk in chunks {
                socket.write_all(chunk.as_bytes()).await.unwrap();
                socket.flush().await.unwrap();
            }
        });

        let res = stream_sse(
            &format!("http://{addr}/events"),
            &[("X-Stream-Token".to_owned(), "abc123".to_owned())],
            10,
            Duration::from_secs(5),
        )
        .await
        .unwrap();

        server.await.unwrap();

        assert_eq!(res.status, 200);
        assert!(!res.timed_out);
        assert!(!res.truncated_by_limit);
        assert_eq!(res.events.len(), 3);
        assert_eq!(res.events[0].id.as_deref(), Some("evt-1"));
        assert_eq!(res.events[1].id.as_deref(), Some("evt-1"));
        assert_eq!(res.last_event_id.as_deref(), Some("evt-1"));
        assert_eq!(combine_sse_text_chunks(&res.events), "Hello World");
    }

    #[tokio::test]
    async fn live_stream_sse_distinguishes_exact_eof_from_truncation() {
        // 1) Server sends exactly 2 events and closes (EOF) -> truncated_by_limit == false.
        let listener_eof = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr_eof = listener_eof.local_addr().unwrap();
        let server_eof = tokio::spawn(async move {
            let (mut socket, _) = listener_eof.accept().await.unwrap();
            let mut req_buf = vec![0u8; 1024];
            let _ = socket.read(&mut req_buf).await.unwrap();
            let resp = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: one\n\ndata: two\n\n";
            socket.write_all(resp.as_bytes()).await.unwrap();
        });

        let exact = stream_sse(
            &format!("http://{addr_eof}/exact"),
            &[],
            2,
            Duration::from_secs(3),
        )
        .await
        .unwrap();
        server_eof.await.unwrap();
        assert_eq!(exact.events.len(), 2);
        assert!(!exact.truncated_by_limit);

        // 2) Server sends 3 events with max_events = 2 -> truncated_by_limit == true.
        let listener_trunc = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr_trunc = listener_trunc.local_addr().unwrap();
        let server_trunc = tokio::spawn(async move {
            let (mut socket, _) = listener_trunc.accept().await.unwrap();
            let mut req_buf = vec![0u8; 1024];
            let _ = socket.read(&mut req_buf).await.unwrap();
            let resp = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: one\n\ndata: two\n\ndata: three\n\n";
            socket.write_all(resp.as_bytes()).await.unwrap();
        });

        let trunc = stream_sse(
            &format!("http://{addr_trunc}/trunc"),
            &[],
            2,
            Duration::from_secs(3),
        )
        .await
        .unwrap();
        server_trunc.await.unwrap();
        assert_eq!(trunc.events.len(), 2);
        assert!(trunc.truncated_by_limit);
    }
}
