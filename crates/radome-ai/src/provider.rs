//! BYOK and local HTTP AI provider transport (`HttpAiProvider`) enforcing
//! compile-time `ScrubbedPromptRequest` inputs, `SecretString` API keys,
//! `WorkspaceAiPolicy` re-validation, and strict redirect blocking.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use futures_util::{Stream, StreamExt};
use radome_core::WorkspaceAiPolicy;
use radome_crypto::SecretString;
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::{AiError, ProviderKind, ScrubbedPromptRequest, validate_endpoint_policy};

const DEFAULT_TIMEOUT_SECS: u64 = 60;
const ANTHROPIC_API_VERSION: &str = "2023-06-01";
const MAX_ERROR_BODY_BYTES: usize = 8 * 1024;

/// Token accounting metadata returned by an AI provider, when available.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiTokenUsage {
    pub prompt_tokens: Option<u64>,
    pub completion_tokens: Option<u64>,
    pub total_tokens: Option<u64>,
}

/// Completed non-streaming AI response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiCompletionResponse {
    pub content: String,
    pub model: String,
    pub usage: Option<AiTokenUsage>,
    pub redaction_count: usize,
}

/// Incremental delta emitted by streaming AI completions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiStreamChunk {
    pub delta: String,
    pub done: bool,
}

/// Boxed stream of incremental AI response chunks.
pub type AiChunkStream = Pin<Box<dyn Stream<Item = Result<AiStreamChunk, AiError>> + Send>>;

/// Configuration for [`HttpAiProvider`].
///
/// API keys are held exclusively in [`SecretString`] (`Zeroizing<String>`) and
/// are redacted from [`std::fmt::Debug`] output.
#[derive(Clone)]
pub struct HttpAiProviderConfig {
    pub provider: ProviderKind,
    pub endpoint: Url,
    pub api_key: Option<SecretString>,
    pub policy: WorkspaceAiPolicy,
    pub timeout_secs: u64,
}

impl std::fmt::Debug for HttpAiProviderConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpAiProviderConfig")
            .field("provider", &self.provider)
            .field("endpoint", &self.endpoint.as_str())
            .field(
                "api_key",
                &self.api_key.as_ref().map(|_| "[REDACTED:API_KEY]"),
            )
            .field("policy", &self.policy)
            .field("timeout_secs", &self.timeout_secs)
            .finish()
    }
}

impl HttpAiProviderConfig {
    pub const fn new(
        provider: ProviderKind,
        endpoint: Url,
        api_key: Option<SecretString>,
        policy: WorkspaceAiPolicy,
    ) -> Self {
        Self {
            provider,
            endpoint,
            api_key,
            policy,
            timeout_secs: DEFAULT_TIMEOUT_SECS,
        }
    }

    /// Convenience constructor for a local Ollama instance (`http://127.0.0.1:11434/api/chat`).
    pub fn local_ollama(policy: WorkspaceAiPolicy) -> Result<Self, AiError> {
        let endpoint = Url::parse("http://127.0.0.1:11434/api/chat")?;
        Ok(Self::new(ProviderKind::Ollama, endpoint, None, policy))
    }
}

/// Async AI provider trait. Every entry point accepts ONLY [`ScrubbedPromptRequest`],
/// guaranteeing at compile time that prompts passed through [`crate::SecretScrubber`].
pub trait AiProvider: Send + Sync {
    /// Sends a scrubbed prompt and awaits the complete provider response.
    fn complete<'a>(
        &'a self,
        request: &'a ScrubbedPromptRequest,
    ) -> Pin<Box<dyn Future<Output = Result<AiCompletionResponse, AiError>> + Send + 'a>>;

    /// Sends a scrubbed prompt and returns a stream of incremental response chunks.
    fn stream_complete<'a>(
        &'a self,
        request: &'a ScrubbedPromptRequest,
    ) -> Pin<Box<dyn Future<Output = Result<AiChunkStream, AiError>> + Send + 'a>>;
}

/// Production BYOK and local HTTP transport implementing [`AiProvider`].
///
/// Security invariants enforced on every call:
/// - Accepts ONLY [`ScrubbedPromptRequest`].
/// - Stores API keys exclusively in [`SecretString`] (`Zeroizing<String>`).
/// - Disables HTTP redirects (`reqwest::redirect::Policy::none()`) so a `LocalOnly`
///   loopback endpoint can never redirect traffic to an external cloud host.
/// - Re-validates [`WorkspaceAiPolicy`] and endpoint scheme (`http`/`https`) before
///   every outbound request.
pub struct HttpAiProvider {
    config: HttpAiProviderConfig,
    client: reqwest::Client,
}

impl std::fmt::Debug for HttpAiProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpAiProvider")
            .field("config", &self.config)
            .finish_non_exhaustive()
    }
}

impl HttpAiProvider {
    /// Creates a new [`HttpAiProvider`] with redirects strictly disabled.
    pub fn new(config: HttpAiProviderConfig) -> Result<Self, AiError> {
        validate_endpoint_policy(config.policy, &config.endpoint)?;
        let timeout = Duration::from_secs(config.timeout_secs.max(1));
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(timeout)
            .build()
            .map_err(|err| AiError::Http(err.to_string()))?;

        Ok(Self { config, client })
    }

    /// Returns the provider kind configured for this transport.
    pub const fn provider(&self) -> ProviderKind {
        self.config.provider
    }

    /// Returns the workspace policy enforced by this transport.
    pub const fn policy(&self) -> WorkspaceAiPolicy {
        self.config.policy
    }

    fn build_request_url(&self, model: &str, streaming: bool) -> Result<Url, AiError> {
        let mut url = self.config.endpoint.clone();
        let path = url.path().trim_end_matches('/');

        match self.config.provider {
            ProviderKind::OpenAi | ProviderKind::OpenRouter | ProviderKind::OpenAiCompatible => {
                if !path.ends_with("/chat/completions") {
                    let new_path = if path.ends_with("/v1") {
                        format!("{path}/chat/completions")
                    } else if path.is_empty() {
                        "/v1/chat/completions".to_owned()
                    } else {
                        format!("{path}/v1/chat/completions")
                    };
                    url.set_path(&new_path);
                }
            }
            ProviderKind::Anthropic => {
                if !path.ends_with("/messages") {
                    let new_path = if path.ends_with("/v1") {
                        format!("{path}/messages")
                    } else if path.is_empty() {
                        "/v1/messages".to_owned()
                    } else {
                        format!("{path}/v1/messages")
                    };
                    url.set_path(&new_path);
                }
            }
            ProviderKind::Gemini => {
                validate_gemini_model(model)?;
                let action = if streaming {
                    "streamGenerateContent"
                } else {
                    "generateContent"
                };
                if !path.contains(":generateContent") && !path.contains(":streamGenerateContent") {
                    let prefix = if path.is_empty() {
                        "/v1beta".to_owned()
                    } else if path.ends_with("/v1beta") || path.ends_with("/v1") {
                        path.to_owned()
                    } else {
                        format!("{path}/v1beta")
                    };
                    url.set_path(&format!("{prefix}/models/{model}:{action}"));
                }
                if streaming {
                    let has_alt = url.query_pairs().any(|(k, _)| k == "alt");
                    if !has_alt {
                        url.query_pairs_mut().append_pair("alt", "sse");
                    }
                }
            }
            ProviderKind::Ollama => {
                if !path.ends_with("/api/chat") {
                    let new_path = if path.is_empty() {
                        "/api/chat".to_owned()
                    } else {
                        format!("{path}/api/chat")
                    };
                    url.set_path(&new_path);
                }
            }
        }

        // Re-validate the resolved URL before sending.
        validate_endpoint_policy(self.config.policy, &url)?;
        Ok(url)
    }

    fn build_headers(&self) -> Result<HeaderMap, AiError> {
        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));

        match self.config.provider {
            ProviderKind::OpenAi | ProviderKind::OpenRouter => {
                let key = self.require_api_key()?;
                let auth = zeroize::Zeroizing::new(format!("Bearer {}", key.as_str()));
                let val = HeaderValue::from_str(&auth)
                    .map_err(|err| AiError::Http(format!("invalid authorization header: {err}")))?;
                headers.insert(AUTHORIZATION, val);
            }
            ProviderKind::OpenAiCompatible => {
                if let Some(key) = self.non_empty_api_key() {
                    let auth = zeroize::Zeroizing::new(format!("Bearer {}", key.as_str()));
                    let val = HeaderValue::from_str(&auth).map_err(|err| {
                        AiError::Http(format!("invalid authorization header: {err}"))
                    })?;
                    headers.insert(AUTHORIZATION, val);
                }
            }
            ProviderKind::Anthropic => {
                let key = self.require_api_key()?;
                let val = HeaderValue::from_str(key.as_str())
                    .map_err(|err| AiError::Http(format!("invalid x-api-key header: {err}")))?;
                headers.insert(HeaderName::from_static("x-api-key"), val);
                headers.insert(
                    HeaderName::from_static("anthropic-version"),
                    HeaderValue::from_static(ANTHROPIC_API_VERSION),
                );
            }
            ProviderKind::Gemini => {
                let key = self.require_api_key()?;
                let val = HeaderValue::from_str(key.as_str()).map_err(|err| {
                    AiError::Http(format!("invalid x-goog-api-key header: {err}"))
                })?;
                headers.insert(HeaderName::from_static("x-goog-api-key"), val);
            }
            ProviderKind::Ollama => {
                // Local Ollama requires no API key; optionally pass Bearer if configured.
                if let Some(key) = self.non_empty_api_key() {
                    let auth = zeroize::Zeroizing::new(format!("Bearer {}", key.as_str()));
                    let val = HeaderValue::from_str(&auth).map_err(|err| {
                        AiError::Http(format!("invalid authorization header: {err}"))
                    })?;
                    headers.insert(AUTHORIZATION, val);
                }
            }
        }

        Ok(headers)
    }

    fn non_empty_api_key(&self) -> Option<&SecretString> {
        self.config
            .api_key
            .as_ref()
            .filter(|k| !k.as_str().trim().is_empty())
    }

    fn require_api_key(&self) -> Result<&SecretString, AiError> {
        self.non_empty_api_key()
            .ok_or(AiError::MissingApiKey(self.config.provider))
    }

    fn build_body(&self, request: &ScrubbedPromptRequest, streaming: bool) -> serde_json::Value {
        let mut body = request.to_provider_body(self.config.provider);
        match self.config.provider {
            ProviderKind::OpenAi
            | ProviderKind::OpenRouter
            | ProviderKind::OpenAiCompatible
            | ProviderKind::Anthropic
            | ProviderKind::Ollama => {
                if let Some(obj) = body.as_object_mut() {
                    obj.insert("stream".to_owned(), serde_json::Value::Bool(streaming));
                }
            }
            ProviderKind::Gemini => {}
        }
        body
    }

    async fn send_raw(
        &self,
        request: &ScrubbedPromptRequest,
        streaming: bool,
    ) -> Result<reqwest::Response, AiError> {
        // Re-validate workspace policy right before every network call.
        validate_endpoint_policy(self.config.policy, &self.config.endpoint)?;
        let url = self.build_request_url(request.model(), streaming)?;
        let headers = self.build_headers()?;
        let body = self.build_body(request, streaming);

        let response = self
            .client
            .post(url)
            .headers(headers)
            .json(&body)
            .send()
            .await
            .map_err(|err| AiError::Http(err.to_string()))?;

        let status = response.status();
        if status.is_redirection() {
            let location = response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("<missing>");
            return Err(AiError::RedirectBlocked(format!(
                "HTTP {} redirect to `{location}` blocked by AI transport policy",
                status.as_u16()
            )));
        }

        if !status.is_success() {
            let err_body = read_capped_error_body(response, MAX_ERROR_BODY_BYTES).await;
            return Err(AiError::ProviderStatus {
                status: status.as_u16(),
                body: err_body,
            });
        }

        Ok(response)
    }
}

impl AiProvider for HttpAiProvider {
    fn complete<'a>(
        &'a self,
        request: &'a ScrubbedPromptRequest,
    ) -> Pin<Box<dyn Future<Output = Result<AiCompletionResponse, AiError>> + Send + 'a>> {
        Box::pin(async move {
            let response = self.send_raw(request, false).await?;
            let json: serde_json::Value = response
                .json()
                .await
                .map_err(|err| AiError::ResponseParse(err.to_string()))?;
            parse_completion_response(
                self.config.provider,
                request.model(),
                request.redaction_count(),
                &json,
            )
        })
    }

    fn stream_complete<'a>(
        &'a self,
        request: &'a ScrubbedPromptRequest,
    ) -> Pin<Box<dyn Future<Output = Result<AiChunkStream, AiError>> + Send + 'a>> {
        Box::pin(async move {
            let response = self.send_raw(request, true).await?;
            let provider = self.config.provider;
            let byte_stream = response.bytes_stream();

            let chunk_stream = futures_util::stream::unfold(
                StreamState {
                    provider,
                    byte_stream: Box::pin(byte_stream),
                    buffer: Vec::new(),
                    pending: std::collections::VecDeque::new(),
                    finished: false,
                },
                |mut state| async move {
                    loop {
                        if let Some(item) = state.pending.pop_front() {
                            return Some((item, state));
                        }
                        if state.finished {
                            return None;
                        }
                        match state.byte_stream.next().await {
                            Some(Ok(bytes)) => {
                                state.buffer.extend_from_slice(&bytes);
                                drain_buffered_lines(&mut state, false);
                            }
                            Some(Err(err)) => {
                                state.finished = true;
                                return Some((Err(AiError::Http(err.to_string())), state));
                            }
                            None => {
                                state.finished = true;
                                drain_buffered_lines(&mut state, true);
                                if let Some(item) = state.pending.pop_front() {
                                    return Some((item, state));
                                }
                                return None;
                            }
                        }
                    }
                },
            );

            Ok(Box::pin(chunk_stream) as AiChunkStream)
        })
    }
}

fn validate_gemini_model(model: &str) -> Result<(), AiError> {
    if model.is_empty()
        || model.contains("..")
        || !model
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err(AiError::InvalidModel(model.to_owned()));
    }
    Ok(())
}

async fn read_capped_error_body(mut response: reqwest::Response, max_bytes: usize) -> String {
    let mut buf = Vec::new();
    let mut truncated = false;
    while let Ok(Some(chunk)) = response.chunk().await {
        let remaining = max_bytes.saturating_sub(buf.len());
        if chunk.len() > remaining {
            buf.extend_from_slice(&chunk[..remaining]);
            truncated = true;
            break;
        }
        buf.extend_from_slice(&chunk);
        if buf.len() >= max_bytes {
            break;
        }
    }
    let mut text = String::from_utf8_lossy(&buf).into_owned();
    if truncated {
        text.push_str("...[truncated]");
    }
    text
}

struct StreamState<S> {
    provider: ProviderKind,
    byte_stream: Pin<Box<S>>,
    buffer: Vec<u8>,
    pending: std::collections::VecDeque<Result<AiStreamChunk, AiError>>,
    finished: bool,
}

fn drain_buffered_lines<S>(state: &mut StreamState<S>, flush_remaining: bool) {
    while let Some(pos) = state.buffer.iter().position(|&b| b == b'\n') {
        let mut line_bytes: Vec<u8> = state.buffer.drain(..=pos).collect();
        if line_bytes.ends_with(b"\n") {
            line_bytes.pop();
        }
        if line_bytes.ends_with(b"\r") {
            line_bytes.pop();
        }
        let line = String::from_utf8_lossy(&line_bytes);
        process_stream_line(state.provider, line.trim(), &mut state.pending);
    }
    if flush_remaining && !state.buffer.is_empty() {
        let rem_bytes = std::mem::take(&mut state.buffer);
        let rem = String::from_utf8_lossy(&rem_bytes);
        let trimmed = rem.trim();
        if !trimmed.is_empty() {
            process_stream_line(state.provider, trimmed, &mut state.pending);
        }
    }
}

fn process_stream_line(
    provider: ProviderKind,
    line: &str,
    pending: &mut std::collections::VecDeque<Result<AiStreamChunk, AiError>>,
) {
    if line.is_empty() || line.starts_with(':') || line.starts_with("event:") {
        return;
    }

    match provider {
        ProviderKind::Ollama => match serde_json::from_str::<serde_json::Value>(line) {
            Ok(val) => {
                let delta = val
                    .get("message")
                    .and_then(|m| m.get("content"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_owned();
                let done = val
                    .get("done")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false);
                if !delta.is_empty() || done {
                    pending.push_back(Ok(AiStreamChunk { delta, done }));
                }
            }
            Err(err) => pending.push_back(Err(AiError::ResponseParse(err.to_string()))),
        },
        ProviderKind::OpenAi
        | ProviderKind::OpenRouter
        | ProviderKind::OpenAiCompatible
        | ProviderKind::Anthropic
        | ProviderKind::Gemini => {
            let Some(data) = line.strip_prefix("data:").map(str::trim) else {
                return;
            };
            if data.is_empty() {
                return;
            }
            if data == "[DONE]" {
                pending.push_back(Ok(AiStreamChunk {
                    delta: String::new(),
                    done: true,
                }));
                return;
            }
            match serde_json::from_str::<serde_json::Value>(data) {
                Ok(val) => {
                    if let Some(chunk) = extract_sse_chunk(provider, &val) {
                        pending.push_back(Ok(chunk));
                    }
                }
                Err(err) => pending.push_back(Err(AiError::ResponseParse(err.to_string()))),
            }
        }
    }
}

fn extract_sse_chunk(provider: ProviderKind, val: &serde_json::Value) -> Option<AiStreamChunk> {
    match provider {
        ProviderKind::OpenAi | ProviderKind::OpenRouter | ProviderKind::OpenAiCompatible => {
            let choice = val
                .get("choices")
                .and_then(serde_json::Value::as_array)
                .and_then(|arr| arr.first())?;
            let delta = choice
                .get("delta")
                .and_then(|d| d.get("content"))
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_owned();
            let done = choice.get("finish_reason").is_some_and(|r| !r.is_null());
            if delta.is_empty() && !done {
                None
            } else {
                Some(AiStreamChunk { delta, done })
            }
        }
        ProviderKind::Anthropic => {
            let event_type = val.get("type").and_then(serde_json::Value::as_str)?;
            match event_type {
                "content_block_delta" => {
                    let delta = val
                        .get("delta")
                        .and_then(|d| d.get("text"))
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("")
                        .to_owned();
                    Some(AiStreamChunk { delta, done: false })
                }
                "message_stop" => Some(AiStreamChunk {
                    delta: String::new(),
                    done: true,
                }),
                _ => None,
            }
        }
        ProviderKind::Gemini => {
            let text = extract_gemini_text(val);
            let done = val
                .get("candidates")
                .and_then(serde_json::Value::as_array)
                .and_then(|arr| arr.first())
                .and_then(|c| c.get("finishReason"))
                .is_some_and(|r| !r.is_null());
            if text.is_empty() && !done {
                None
            } else {
                Some(AiStreamChunk { delta: text, done })
            }
        }
        ProviderKind::Ollama => None,
    }
}

fn parse_completion_response(
    provider: ProviderKind,
    requested_model: &str,
    redaction_count: usize,
    json: &serde_json::Value,
) -> Result<AiCompletionResponse, AiError> {
    let model = json
        .get("model")
        .and_then(serde_json::Value::as_str)
        .unwrap_or(requested_model)
        .to_owned();

    let (content, usage) = match provider {
        ProviderKind::OpenAi | ProviderKind::OpenRouter | ProviderKind::OpenAiCompatible => {
            let content = json
                .get("choices")
                .and_then(serde_json::Value::as_array)
                .and_then(|arr| arr.first())
                .and_then(|c| c.get("message"))
                .and_then(|m| m.get("content"))
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| {
                    AiError::ResponseParse("missing OpenAI choices[0].message.content".to_owned())
                })?
                .to_owned();
            let usage = json.get("usage").map(|u| AiTokenUsage {
                prompt_tokens: u.get("prompt_tokens").and_then(serde_json::Value::as_u64),
                completion_tokens: u
                    .get("completion_tokens")
                    .and_then(serde_json::Value::as_u64),
                total_tokens: u.get("total_tokens").and_then(serde_json::Value::as_u64),
            });
            (content, usage)
        }
        ProviderKind::Anthropic => {
            let blocks = json
                .get("content")
                .and_then(serde_json::Value::as_array)
                .ok_or_else(|| {
                    AiError::ResponseParse("missing Anthropic content array".to_owned())
                })?;
            let content: String = blocks
                .iter()
                .filter(|b| b.get("type").and_then(serde_json::Value::as_str) == Some("text"))
                .filter_map(|b| b.get("text").and_then(serde_json::Value::as_str))
                .collect();
            let usage = json.get("usage").map(|u| {
                let prompt = u.get("input_tokens").and_then(serde_json::Value::as_u64);
                let completion = u.get("output_tokens").and_then(serde_json::Value::as_u64);
                AiTokenUsage {
                    prompt_tokens: prompt,
                    completion_tokens: completion,
                    total_tokens: prompt.and_then(|p| completion.map(|c| p.saturating_add(c))),
                }
            });
            (content, usage)
        }
        ProviderKind::Gemini => {
            let content = extract_gemini_text(json);
            if content.is_empty()
                && json
                    .get("candidates")
                    .and_then(serde_json::Value::as_array)
                    .is_none_or(Vec::is_empty)
            {
                return Err(AiError::ResponseParse(
                    "missing Gemini candidates[0].content.parts".to_owned(),
                ));
            }
            let usage = json.get("usageMetadata").map(|u| AiTokenUsage {
                prompt_tokens: u
                    .get("promptTokenCount")
                    .and_then(serde_json::Value::as_u64),
                completion_tokens: u
                    .get("candidatesTokenCount")
                    .and_then(serde_json::Value::as_u64),
                total_tokens: u.get("totalTokenCount").and_then(serde_json::Value::as_u64),
            });
            (content, usage)
        }
        ProviderKind::Ollama => {
            let content = json
                .get("message")
                .and_then(|m| m.get("content"))
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| AiError::ResponseParse("missing Ollama message.content".to_owned()))?
                .to_owned();
            let prompt = json
                .get("prompt_eval_count")
                .and_then(serde_json::Value::as_u64);
            let completion = json.get("eval_count").and_then(serde_json::Value::as_u64);
            let usage = (prompt.is_some() || completion.is_some()).then(|| AiTokenUsage {
                prompt_tokens: prompt,
                completion_tokens: completion,
                total_tokens: prompt.and_then(|p| completion.map(|c| p.saturating_add(c))),
            });
            (content, usage)
        }
    };

    Ok(AiCompletionResponse {
        content,
        model,
        usage,
        redaction_count,
    })
}

fn extract_gemini_text(json: &serde_json::Value) -> String {
    json.get("candidates")
        .and_then(serde_json::Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|c| c.get("content"))
        .and_then(|c| c.get("parts"))
        .and_then(serde_json::Value::as_array)
        .map(|parts| {
            parts
                .iter()
                .filter_map(|p| p.get("text").and_then(serde_json::Value::as_str))
                .collect::<String>()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn usage_total_tokens_saturate_instead_of_overflowing() {
        let anthropic = json!({
            "content": [{ "type": "text", "text": "ok" }],
            "usage": { "input_tokens": u64::MAX, "output_tokens": u64::MAX }
        });
        let parsed =
            parse_completion_response(ProviderKind::Anthropic, "claude-test", 0, &anthropic)
                .unwrap();
        let usage = parsed.usage.expect("usage present");
        assert_eq!(usage.prompt_tokens, Some(u64::MAX));
        assert_eq!(usage.completion_tokens, Some(u64::MAX));
        assert_eq!(usage.total_tokens, Some(u64::MAX));

        let ollama = json!({
            "message": { "role": "assistant", "content": "ok" },
            "prompt_eval_count": u64::MAX,
            "eval_count": 1
        });
        let parsed =
            parse_completion_response(ProviderKind::Ollama, "llama-test", 0, &ollama).unwrap();
        let usage = parsed.usage.expect("usage present");
        assert_eq!(usage.prompt_tokens, Some(u64::MAX));
        assert_eq!(usage.completion_tokens, Some(1));
        assert_eq!(usage.total_tokens, Some(u64::MAX));
    }
}
