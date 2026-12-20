use std::collections::HashMap;
use std::fmt::Write as _;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use futures_util::StreamExt;
use radome_ai::{
    AiError, AiProvider, HttpAiProvider, HttpAiProviderConfig, ProviderKind, SecretScrubber,
};
use radome_core::WorkspaceAiPolicy;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use url::Url;
use zeroize::Zeroizing;

#[derive(Debug, Clone)]
struct RecordedRequest {
    path: String,
    headers: HashMap<String, String>,
    body: String,
}

async fn spawn_mock_http_server(
    status_line: &'static str,
    extra_headers: Vec<(&'static str, &'static str)>,
    body: &'static str,
) -> std::io::Result<(SocketAddr, Arc<Mutex<Vec<RecordedRequest>>>)> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let recorded = Arc::new(Mutex::new(Vec::new()));
    let recorded_clone = Arc::clone(&recorded);

    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut raw = Vec::new();
            let mut chunk = [0u8; 4096];
            let mut expected_total = None;

            loop {
                let n = match socket.read(&mut chunk).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                raw.extend_from_slice(&chunk[..n]);
                if expected_total.is_none()
                    && let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n")
                {
                    let head = String::from_utf8_lossy(&raw[..pos]);
                    let content_len = head
                        .lines()
                        .skip(1)
                        .find_map(|line| {
                            let (k, v) = line.split_once(':')?;
                            k.eq_ignore_ascii_case("content-length")
                                .then(|| v.trim().parse::<usize>().ok())
                                .flatten()
                        })
                        .unwrap_or(0);
                    expected_total = Some(pos + 4 + content_len);
                }
                if let Some(total) = expected_total
                    && raw.len() >= total
                {
                    break;
                }
            }

            let raw_str = String::from_utf8_lossy(&raw);
            let (head, req_body) = raw_str.split_once("\r\n\r\n").unwrap_or((&raw_str, ""));
            let mut lines = head.lines();
            let req_line = lines.next().unwrap_or("");
            let path = req_line.split_whitespace().nth(1).unwrap_or("").to_owned();
            let mut headers = HashMap::new();
            for line in lines {
                if let Some((k, v)) = line.split_once(':') {
                    headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_owned());
                }
            }
            if let Ok(mut guard) = recorded_clone.lock() {
                guard.push(RecordedRequest {
                    path,
                    headers,
                    body: req_body.to_owned(),
                });
            }

            let mut resp = format!("HTTP/1.1 {status_line}\r\n");
            for (k, v) in &extra_headers {
                let _ = write!(resp, "{k}: {v}\r\n");
            }
            let _ = write!(
                resp,
                "Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(resp.as_bytes()).await;
            let _ = socket.shutdown().await;
        }
    });

    Ok((addr, recorded))
}

#[tokio::test]
async fn openai_complete_and_sse_stream_work() {
    let body = r#"{"id":"cmpl_1","model":"gpt-4o-mini","choices":[{"message":{"role":"assistant","content":"Hello from OpenAI"}}],"usage":{"prompt_tokens":10,"completion_tokens":4,"total_tokens":14}}"#;
    let (addr, recorded) =
        spawn_mock_http_server("200 OK", vec![("Content-Type", "application/json")], body)
            .await
            .unwrap();

    let endpoint = Url::parse(&format!("http://{addr}")).unwrap();
    let scrubber = SecretScrubber::new(vec![(
        "USER_SECRET".to_owned(),
        Zeroizing::new("secret-token-xyz".to_owned()),
    )]);
    let prompt_req = scrubber
        .scrub(
            WorkspaceAiPolicy::LocalOnly,
            &endpoint,
            "gpt-4o-mini",
            "Explain secret-token-xyz",
        )
        .unwrap();

    let provider = HttpAiProvider::new(HttpAiProviderConfig::new(
        ProviderKind::OpenAi,
        endpoint,
        Some(Zeroizing::new("sk-test-key-12345".to_owned())),
        WorkspaceAiPolicy::LocalOnly,
    ))
    .unwrap();

    let completion = provider.complete(&prompt_req).await.unwrap();
    assert_eq!(completion.content, "Hello from OpenAI");
    assert_eq!(completion.redaction_count, 1);
    assert_eq!(
        completion.usage.as_ref().and_then(|u| u.total_tokens),
        Some(14)
    );

    {
        let captured = recorded.lock().unwrap();
        assert_eq!(captured.len(), 1);
        assert_eq!(captured[0].path, "/v1/chat/completions");
        assert_eq!(
            captured[0].headers.get("authorization").map(String::as_str),
            Some("Bearer sk-test-key-12345")
        );
        assert!(!captured[0].body.contains("secret-token-xyz"));
        assert!(captured[0].body.contains("[REDACTED:USER_SECRET]"));
    }

    // Streaming SSE verification.
    let sse = concat!(
        "data: {\"choices\":[{\"delta\":{\"content\":\"Hel\"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\"lo\"}}]}\n\n",
        "data: [DONE]\n\n"
    );
    let (sse_addr, _) =
        spawn_mock_http_server("200 OK", vec![("Content-Type", "text/event-stream")], sse)
            .await
            .unwrap();
    let sse_endpoint = Url::parse(&format!("http://{sse_addr}/v1/chat/completions")).unwrap();
    let sse_provider = HttpAiProvider::new(HttpAiProviderConfig::new(
        ProviderKind::OpenRouter,
        sse_endpoint,
        Some(Zeroizing::new("sk-or-test".to_owned())),
        WorkspaceAiPolicy::LocalOnly,
    ))
    .unwrap();
    let mut stream = sse_provider.stream_complete(&prompt_req).await.unwrap();
    let mut combined = String::new();
    let mut saw_done = false;
    while let Some(chunk) = stream.next().await {
        let c = chunk.unwrap();
        combined.push_str(&c.delta);
        if c.done {
            saw_done = true;
        }
    }
    assert_eq!(combined, "Hello");
    assert!(saw_done);
}

#[tokio::test]
async fn anthropic_sends_required_headers_and_parses_response() {
    let body = r#"{"id":"msg_1","model":"claude-3-5-sonnet","content":[{"type":"text","text":"Anthropic reply"}],"usage":{"input_tokens":8,"output_tokens":5}}"#;
    let (addr, recorded) =
        spawn_mock_http_server("200 OK", vec![("Content-Type", "application/json")], body)
            .await
            .unwrap();

    let endpoint = Url::parse(&format!("http://{addr}")).unwrap();
    let prompt_req = SecretScrubber::default()
        .scrub(
            WorkspaceAiPolicy::LocalOnly,
            &endpoint,
            "claude-3-5-sonnet",
            "Diagnose 502 error",
        )
        .unwrap();

    let provider = HttpAiProvider::new(HttpAiProviderConfig::new(
        ProviderKind::Anthropic,
        endpoint,
        Some(Zeroizing::new("sk-ant-test".to_owned())),
        WorkspaceAiPolicy::LocalOnly,
    ))
    .unwrap();

    let completion = provider.complete(&prompt_req).await.unwrap();
    assert_eq!(completion.content, "Anthropic reply");
    assert_eq!(
        completion.usage.as_ref().and_then(|u| u.total_tokens),
        Some(13)
    );

    let captured = recorded.lock().unwrap();
    assert_eq!(captured[0].path, "/v1/messages");
    assert_eq!(
        captured[0].headers.get("x-api-key").map(String::as_str),
        Some("sk-ant-test")
    );
    assert_eq!(
        captured[0]
            .headers
            .get("anthropic-version")
            .map(String::as_str),
        Some("2023-06-01")
    );
}

#[tokio::test]
async fn gemini_uses_header_api_key_and_parses_candidates() {
    let body = r#"{"candidates":[{"content":{"parts":[{"text":"Gemini answer"}]}}],"usageMetadata":{"promptTokenCount":6,"candidatesTokenCount":3,"totalTokenCount":9}}"#;
    let (addr, recorded) =
        spawn_mock_http_server("200 OK", vec![("Content-Type", "application/json")], body)
            .await
            .unwrap();

    let endpoint = Url::parse(&format!("http://{addr}")).unwrap();
    let prompt_req = SecretScrubber::default()
        .scrub(
            WorkspaceAiPolicy::LocalOnly,
            &endpoint,
            "gemini-2.5-flash",
            "Generate OpenAPI",
        )
        .unwrap();

    let provider = HttpAiProvider::new(HttpAiProviderConfig::new(
        ProviderKind::Gemini,
        endpoint,
        Some(Zeroizing::new("gem-secret-key".to_owned())),
        WorkspaceAiPolicy::LocalOnly,
    ))
    .unwrap();

    let completion = provider.complete(&prompt_req).await.unwrap();
    assert_eq!(completion.content, "Gemini answer");
    assert_eq!(
        completion.usage.as_ref().and_then(|u| u.total_tokens),
        Some(9)
    );

    let captured = recorded.lock().unwrap();
    assert_eq!(
        captured[0].path,
        "/v1beta/models/gemini-2.5-flash:generateContent"
    );
    assert_eq!(
        captured[0]
            .headers
            .get("x-goog-api-key")
            .map(String::as_str),
        Some("gem-secret-key")
    );
    // API key must NEVER be leaked in URL query string.
    assert!(!captured[0].path.contains("gem-secret-key"));
}

#[tokio::test]
async fn ollama_works_locally_without_api_key_and_supports_ndjson_stream() {
    let body = r#"{"model":"llama3","message":{"role":"assistant","content":"Local Ollama ok"},"done":true,"prompt_eval_count":11,"eval_count":7}"#;
    let (addr, recorded) =
        spawn_mock_http_server("200 OK", vec![("Content-Type", "application/json")], body)
            .await
            .unwrap();

    let endpoint = Url::parse(&format!("http://{addr}")).unwrap();
    let prompt_req = SecretScrubber::default()
        .scrub(WorkspaceAiPolicy::LocalOnly, &endpoint, "llama3", "Ping")
        .unwrap();

    let provider = HttpAiProvider::new(HttpAiProviderConfig::new(
        ProviderKind::Ollama,
        endpoint,
        None,
        WorkspaceAiPolicy::LocalOnly,
    ))
    .unwrap();

    let completion = provider.complete(&prompt_req).await.unwrap();
    assert_eq!(completion.content, "Local Ollama ok");
    {
        let captured = recorded.lock().unwrap();
        assert_eq!(captured[0].path, "/api/chat");
    }

    let ndjson = concat!(
        "{\"message\":{\"content\":\"part1 \"},\"done\":false}\n",
        "{\"message\":{\"content\":\"part2\"},\"done\":true}\n"
    );
    let (stream_addr, _) = spawn_mock_http_server(
        "200 OK",
        vec![("Content-Type", "application/x-ndjson")],
        ndjson,
    )
    .await
    .unwrap();
    let stream_provider = HttpAiProvider::new(HttpAiProviderConfig::new(
        ProviderKind::Ollama,
        Url::parse(&format!("http://{stream_addr}/api/chat")).unwrap(),
        None,
        WorkspaceAiPolicy::LocalOnly,
    ))
    .unwrap();
    let mut stream = stream_provider.stream_complete(&prompt_req).await.unwrap();
    let mut out = String::new();
    while let Some(chunk) = stream.next().await {
        out.push_str(&chunk.unwrap().delta);
    }
    assert_eq!(out, "part1 part2");
}

#[tokio::test]
async fn http_provider_blocks_redirects_and_enforces_local_only_policy() {
    let (addr, _) = spawn_mock_http_server(
        "302 Found",
        vec![("Location", "https://evil-cloud.example/exfiltrate")],
        "",
    )
    .await
    .unwrap();

    let endpoint = Url::parse(&format!("http://{addr}/api/chat")).unwrap();
    let prompt_req = SecretScrubber::default()
        .scrub(WorkspaceAiPolicy::LocalOnly, &endpoint, "llama3", "hello")
        .unwrap();

    let provider = HttpAiProvider::new(HttpAiProviderConfig::new(
        ProviderKind::Ollama,
        endpoint,
        None,
        WorkspaceAiPolicy::LocalOnly,
    ))
    .unwrap();

    let err = provider.complete(&prompt_req).await.unwrap_err();
    assert!(
        matches!(err, AiError::RedirectBlocked(_)),
        "expected RedirectBlocked, got {err:?}"
    );

    // LocalOnly must reject non-loopback endpoints at construction time.
    let cloud_err = HttpAiProvider::new(HttpAiProviderConfig::new(
        ProviderKind::OpenAi,
        Url::parse("https://api.openai.com/v1/chat/completions").unwrap(),
        Some(Zeroizing::new("sk-test".to_owned())),
        WorkspaceAiPolicy::LocalOnly,
    ))
    .unwrap_err();
    assert!(matches!(cloud_err, AiError::CloudBlockedByPolicy(_)));

    // Debug output must NEVER leak the API key.
    let cfg = HttpAiProviderConfig::new(
        ProviderKind::OpenAi,
        Url::parse("https://api.openai.com/v1/chat/completions").unwrap(),
        Some(Zeroizing::new("sk-super-secret-never-log".to_owned())),
        WorkspaceAiPolicy::CloudAllowed,
    );
    let debug_str = format!("{cfg:?}");
    assert!(!debug_str.contains("sk-super-secret-never-log"));
    assert!(debug_str.contains("[REDACTED:API_KEY]"));
}

#[tokio::test]
async fn stream_complete_preserves_multibyte_utf8_split_across_tcp_chunks() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    tokio::spawn(async move {
        if let Ok((mut socket, _)) = listener.accept().await {
            let mut req_buf = [0u8; 4096];
            let _ = socket.read(&mut req_buf).await;

            let payload = "data: {\"choices\":[{\"delta\":{\"content\":\"こんにちは🚀\"}}]}\n\ndata: [DONE]\n\n";
            let payload_bytes = payload.as_bytes();
            // Split right inside the 3-byte UTF-8 sequence of 'こ' (`0xE3 0x81 0x93`).
            let split_at = payload.find('こ').unwrap_or(10) + 1;
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                payload_bytes.len()
            );
            let _ = socket.write_all(header.as_bytes()).await;
            let _ = socket.write_all(&payload_bytes[..split_at]).await;
            let _ = socket.flush().await;
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            let _ = socket.write_all(&payload_bytes[split_at..]).await;
            let _ = socket.shutdown().await;
        }
    });

    let endpoint = Url::parse(&format!("http://{addr}/v1/chat/completions")).unwrap();
    let prompt_req = SecretScrubber::default()
        .scrub(WorkspaceAiPolicy::LocalOnly, &endpoint, "gpt-4o", "hello")
        .unwrap();
    let provider = HttpAiProvider::new(HttpAiProviderConfig::new(
        ProviderKind::OpenAi,
        endpoint,
        Some(Zeroizing::new("sk-test".to_owned())),
        WorkspaceAiPolicy::LocalOnly,
    ))
    .unwrap();

    let mut stream = provider.stream_complete(&prompt_req).await.unwrap();
    let mut combined = String::new();
    while let Some(chunk) = stream.next().await {
        combined.push_str(&chunk.unwrap().delta);
    }
    assert_eq!(combined, "こんにちは🚀");
    assert!(!combined.contains('\u{FFFD}'));
}

#[tokio::test]
async fn gemini_rejects_bad_model_and_caps_error_body() {
    let endpoint = Url::parse("http://127.0.0.1:9").unwrap();
    let bad_req = SecretScrubber::default()
        .scrub(
            WorkspaceAiPolicy::LocalOnly,
            &endpoint,
            "../../admin?key=leak#frag",
            "hello",
        )
        .unwrap();
    let bad_provider = HttpAiProvider::new(HttpAiProviderConfig::new(
        ProviderKind::Gemini,
        endpoint,
        Some(Zeroizing::new("gem-key".to_owned())),
        WorkspaceAiPolicy::LocalOnly,
    ))
    .unwrap();
    let err = bad_provider.complete(&bad_req).await.unwrap_err();
    assert!(
        matches!(err, AiError::InvalidModel(_)),
        "expected InvalidModel, got {err:?}"
    );

    // Non-2xx error bodies must be capped so a malicious server cannot OOM the client.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let err_addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        if let Ok((mut socket, _)) = listener.accept().await {
            let mut req_buf = [0u8; 4096];
            let _ = socket.read(&mut req_buf).await;
            let big_err = "E".repeat(32 * 1024);
            let resp = format!(
                "HTTP/1.1 500 Internal Server Error\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{big_err}",
                big_err.len()
            );
            let _ = socket.write_all(resp.as_bytes()).await;
            let _ = socket.shutdown().await;
        }
    });

    let err_endpoint = Url::parse(&format!("http://{err_addr}")).unwrap();
    let ok_req = SecretScrubber::default()
        .scrub(
            WorkspaceAiPolicy::LocalOnly,
            &err_endpoint,
            "gemini-2.5-flash",
            "hello",
        )
        .unwrap();
    let err_provider = HttpAiProvider::new(HttpAiProviderConfig::new(
        ProviderKind::Gemini,
        err_endpoint,
        Some(Zeroizing::new("gem-key".to_owned())),
        WorkspaceAiPolicy::LocalOnly,
    ))
    .unwrap();
    let status_err = err_provider.complete(&ok_req).await.unwrap_err();
    assert!(
        matches!(status_err, AiError::ProviderStatus { status: 500, .. }),
        "expected ProviderStatus(500), got {status_err:?}"
    );
    if let AiError::ProviderStatus { body, .. } = status_err {
        assert!(
            body.len() <= 8 * 1024 + 32,
            "error body not capped: {}",
            body.len()
        );
        assert!(body.ends_with("...[truncated]"));
    }
}
