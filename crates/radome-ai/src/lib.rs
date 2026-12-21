//! BYOK AI provider abstraction, compile-time-enforced multi-stage secret scrubbing,
//! schema-only JSON reduction, workflow prompt builders, and policy-enforced HTTP transport.

use std::fmt::Write as _;

use aho_corasick::{AhoCorasick, MatchKind};
use base64::Engine as _;
use base64::engine::general_purpose::{
    STANDARD as B64, STANDARD_NO_PAD as B64_STD_NO_PAD, URL_SAFE as B64_URL_PADDED,
    URL_SAFE_NO_PAD as B64_URL,
};
use radome_core::WorkspaceAiPolicy;
use radome_crypto::SecretString;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use url::{Host, Url};
use zeroize::Zeroizing;

pub mod provider;

pub use provider::{
    AiChunkStream, AiCompletionResponse, AiProvider, AiStreamChunk, AiTokenUsage, HttpAiProvider,
    HttpAiProviderConfig,
};

/// Errors produced by `radome-ai`.
#[derive(Debug, Error)]
pub enum AiError {
    #[error("AI features are disabled by workspace policy")]
    PolicyDisabled,
    #[error("workspace policy `local_only` blocks non-loopback endpoint: {0}")]
    CloudBlockedByPolicy(String),
    #[error("unsupported AI endpoint scheme `{0}` (only `http` and `https` are permitted)")]
    UnsupportedScheme(String),
    #[error("invalid endpoint URL: {0}")]
    InvalidEndpoint(#[from] url::ParseError),
    #[error("secret scrubber initialization failed: {0}")]
    ScrubberBuild(String),
    #[error("missing API key for provider `{0:?}`")]
    MissingApiKey(ProviderKind),
    #[error("invalid AI model identifier: {0}")]
    InvalidModel(String),
    #[error("AI HTTP transport error: {0}")]
    Http(String),
    #[error("AI redirect blocked: {0}")]
    RedirectBlocked(String),
    #[error("AI provider returned HTTP {status}: {body}")]
    ProviderStatus { status: u16, body: String },
    #[error("failed to parse AI provider response: {0}")]
    ResponseParse(String),
}

/// Supported BYOK and local AI provider kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    OpenAi,
    OpenRouter,
    Anthropic,
    Gemini,
    Ollama,
    OpenAiCompatible,
}

/// Built-in practical AI assistant workflows defined in the PRD.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiWorkflowKind {
    GenerateRequest,
    GenerateTestsAndSchema,
    DiagnoseError,
    GenerateMockAndFuzz,
    SynthesizeOpenApi,
}

/// Prompt payload that can ONLY be constructed after passing through `SecretScrubber`.
///
/// This type intentionally does not implement `serde::Deserialize`, so untrusted JSON
/// cannot bypass the scrubber:
///
/// ```compile_fail
/// use radome_ai::ScrubbedPromptRequest;
///
/// let _: ScrubbedPromptRequest =
///     serde_json::from_str(r#"{"model":"m","prompt":"raw","redaction_count":0}"#).unwrap();
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScrubbedPromptRequest {
    model: String,
    prompt: String,
    redaction_count: usize,
}

impl ScrubbedPromptRequest {
    pub fn model(&self) -> &str {
        &self.model
    }

    pub fn prompt(&self) -> &str {
        &self.prompt
    }

    pub const fn redaction_count(&self) -> usize {
        self.redaction_count
    }

    /// Formats a provider-specific JSON request body using the already-scrubbed prompt.
    pub fn to_provider_body(&self, provider: ProviderKind) -> serde_json::Value {
        match provider {
            ProviderKind::OpenAi | ProviderKind::OpenRouter | ProviderKind::OpenAiCompatible => {
                serde_json::json!({
                    "model": self.model,
                    "messages": [{ "role": "user", "content": self.prompt }]
                })
            }
            ProviderKind::Anthropic => serde_json::json!({
                "model": self.model,
                "max_tokens": 2048,
                "messages": [{ "role": "user", "content": self.prompt }]
            }),
            ProviderKind::Gemini => serde_json::json!({
                "contents": [{ "parts": [{ "text": self.prompt }] }]
            }),
            ProviderKind::Ollama => serde_json::json!({
                "model": self.model,
                "stream": false,
                "messages": [{ "role": "user", "content": self.prompt }]
            }),
        }
    }
}

/// Validates workspace AI policy and enforces that `endpoint` uses `http` or `https`.
pub(crate) fn validate_endpoint_policy(
    policy: WorkspaceAiPolicy,
    endpoint: &Url,
) -> Result<(), AiError> {
    if policy == WorkspaceAiPolicy::Disabled {
        return Err(AiError::PolicyDisabled);
    }
    let scheme = endpoint.scheme();
    if !matches!(scheme, "http" | "https") {
        return Err(AiError::UnsupportedScheme(scheme.to_owned()));
    }
    if policy == WorkspaceAiPolicy::LocalOnly && !is_loopback_endpoint(endpoint) {
        return Err(AiError::CloudBlockedByPolicy(endpoint.to_string()));
    }
    Ok(())
}

/// Multi-stage secret scrubber enforcing `WorkspaceAiPolicy` and redacting:
/// 1. Known vault/keyring secrets (plaintext, standard/URL-safe Base64 with or without padding, form-urlencoded, and RFC 3986 `%20` percent-encoded variants, all held in `Zeroizing<String>`)
/// 2. PEM private key blocks (labels containing `PRIVATE KEY`, including PGP private key blocks; truncated blocks are redacted to end of input)
/// 3. Sensitive HTTP headers in line, curl/quoted, YAML-flow, bullet, and JSON string/array contexts (`Authorization`, `Proxy-Authorization`, `Cookie`, `Set-Cookie`, `X-Api-Key`, `X-Auth-Token`, `X-Amz-Security-Token`)
/// 4. Heuristic tokens (JWTs/JWEs `eyJ...`, `sk-`, `ghp_`, `github_pat_`, `xox*`, `AIza...`, `AKIA`/`ASIA` access key IDs, and high-entropy secrets)
#[derive(Debug, Default)]
pub struct SecretScrubber {
    known_secrets: Vec<(String, SecretString)>,
}

impl SecretScrubber {
    pub fn new(known_secrets: Vec<(String, SecretString)>) -> Self {
        Self { known_secrets }
    }

    /// Validates workspace policy against `endpoint` and redacts sensitive material.
    pub fn scrub(
        &self,
        policy: WorkspaceAiPolicy,
        endpoint: &Url,
        model: impl Into<String>,
        raw_prompt: &str,
    ) -> Result<ScrubbedPromptRequest, AiError> {
        validate_endpoint_policy(policy, endpoint)?;

        let mut redaction_count = 0usize;

        // Stage 1: Known secrets (plaintext, standard/URL-safe Base64, form + RFC 3986 percent-encoded).
        let stage1 = self.scrub_known_secrets(raw_prompt, &mut redaction_count)?;
        // Stage 2: PEM / PGP private key blocks.
        let stage2 = redact_pem_blocks(&stage1, &mut redaction_count);
        // Stage 3: Sensitive HTTP headers in lines and embedded string contexts, then JSON keys.
        let stage3 = redact_sensitive_headers(&stage2, &mut redaction_count);
        let stage3 = redact_json_sensitive_headers(&stage3, &mut redaction_count);
        // Stage 4: Heuristic tokens + Shannon high-entropy secrets.
        let stage4 = redact_heuristic_tokens(&stage3, &mut redaction_count);

        Ok(ScrubbedPromptRequest {
            model: model.into(),
            prompt: stage4,
            redaction_count,
        })
    }

    fn scrub_known_secrets(
        &self,
        input: &str,
        redaction_count: &mut usize,
    ) -> Result<String, AiError> {
        let mut patterns: Vec<Zeroizing<String>> = Vec::new();
        let mut replacements: Vec<String> = Vec::new();

        for (name, secret) in &self.known_secrets {
            let val = secret.as_str();
            if val.len() < 4 {
                continue;
            }
            let tag = format!("[REDACTED:{name}]");
            let form_encoded: String =
                url::form_urlencoded::byte_serialize(val.as_bytes()).collect();
            let pct_upper = percent_encode_rfc3986(val.as_bytes(), true);
            let pct_lower = percent_encode_rfc3986(val.as_bytes(), false);
            let variants: [Zeroizing<String>; 8] = [
                Zeroizing::new(val.to_owned()),
                Zeroizing::new(B64.encode(val.as_bytes())),
                Zeroizing::new(B64_STD_NO_PAD.encode(val.as_bytes())),
                Zeroizing::new(B64_URL_PADDED.encode(val.as_bytes())),
                Zeroizing::new(B64_URL.encode(val.as_bytes())),
                Zeroizing::new(form_encoded),
                pct_upper,
                pct_lower,
            ];
            for pattern in variants {
                if !pattern.is_empty() && !patterns.iter().any(|p| p.as_str() == pattern.as_str()) {
                    patterns.push(pattern);
                    replacements.push(tag.clone());
                }
            }
        }

        if patterns.is_empty() {
            return Ok(input.to_owned());
        }

        let ac = AhoCorasick::builder()
            .match_kind(MatchKind::LeftmostLongest)
            .build(patterns.iter().map(|p| p.as_str()))
            .map_err(|err| AiError::ScrubberBuild(err.to_string()))?;
        let mut out = String::with_capacity(input.len());
        let mut last = 0usize;
        for mat in ac.find_iter(input) {
            out.push_str(&input[last..mat.start()]);
            out.push_str(&replacements[mat.pattern().as_usize()]);
            last = mat.end();
            *redaction_count += 1;
        }
        out.push_str(&input[last..]);
        Ok(out)
    }
}

fn percent_encode_rfc3986(bytes: &[u8], uppercase: bool) -> Zeroizing<String> {
    let mut out = Zeroizing::new(String::with_capacity(bytes.len() * 3));
    for &b in bytes {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else if uppercase {
            let _ = write!(&mut *out, "%{b:02X}");
        } else {
            let _ = write!(&mut *out, "%{b:02x}");
        }
    }
    out
}

/// Builds a focused system+user prompt for one of the 5 built-in AI workflows.
pub fn build_workflow_prompt(workflow: AiWorkflowKind, context: &str) -> String {
    let instruction = match workflow {
        AiWorkflowKind::GenerateRequest => {
            "Convert the following API documentation or code snippet into a structured Radome HTTP request YAML."
        }
        AiWorkflowKind::GenerateTestsAndSchema => {
            "Generate declarative Radome assertions and a JSON Schema from this response structure."
        }
        AiWorkflowKind::DiagnoseError => {
            "Diagnose the root cause and concrete fix for this failed API exchange."
        }
        AiWorkflowKind::GenerateMockAndFuzz => {
            "Generate realistic mock payloads and boundary/fuzz test cases for this schema."
        }
        AiWorkflowKind::SynthesizeOpenApi => {
            "Synthesize an OpenAPI 3.1 path operation definition from this observed API exchange."
        }
    };
    format!("{instruction}\n\n---\n{context}")
}

/// Converts a JSON value into a schema-only type skeleton without any raw values.
pub fn to_schema_only_json(value: &serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Null => serde_json::Value::String("null".to_owned()),
        serde_json::Value::Bool(_) => serde_json::Value::String("boolean".to_owned()),
        serde_json::Value::Number(n) => {
            if n.is_i64() || n.is_u64() {
                serde_json::Value::String("integer".to_owned())
            } else {
                serde_json::Value::String("number".to_owned())
            }
        }
        serde_json::Value::String(_) => serde_json::Value::String("string".to_owned()),
        serde_json::Value::Array(items) => {
            let elem = items.first().map_or_else(
                || serde_json::Value::String("unknown".to_owned()),
                to_schema_only_json,
            );
            serde_json::json!({
                "type": "array",
                "length": items.len(),
                "item": elem,
            })
        }
        serde_json::Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (k, v) in map {
                out.insert(k.clone(), to_schema_only_json(v));
            }
            serde_json::Value::Object(out)
        }
    }
}

const PEM_BEGIN: &str = "-----BEGIN ";
const PEM_END: &str = "-----END ";
const PEM_DELIMITER: &str = "-----";
const PEM_PRIVATE_KEY_MARKER: &str = "PRIVATE KEY";

fn redact_pem_blocks(input: &str, count: &mut usize) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find(PEM_BEGIN) {
        let label_start = start + PEM_BEGIN.len();
        let Some(label_len) = rest[label_start..].find(PEM_DELIMITER) else {
            out.push_str(&rest[..label_start]);
            rest = &rest[label_start..];
            continue;
        };
        let label = &rest[label_start..label_start + label_len];
        if !label.contains(PEM_PRIVATE_KEY_MARKER) {
            out.push_str(&rest[..label_start]);
            rest = &rest[label_start..];
            continue;
        }
        let header_end = label_start + label_len + PEM_DELIMITER.len();
        out.push_str(&rest[..start]);
        out.push_str("[REDACTED:PEM_PRIVATE_KEY]");
        *count += 1;
        match find_pem_private_key_end(rest, header_end, label) {
            Some(block_end) => rest = &rest[block_end..],
            None => rest = "",
        }
    }
    out.push_str(rest);
    out
}

fn find_pem_private_key_end(rest: &str, from: usize, expected_label: &str) -> Option<usize> {
    let mut search = from;
    while let Some(rel) = rest[search..].find(PEM_END) {
        let label_start = search + rel + PEM_END.len();
        let label_len = rest[label_start..].find(PEM_DELIMITER)?;
        let label = &rest[label_start..label_start + label_len];
        let end = label_start + label_len + PEM_DELIMITER.len();
        if label == expected_label {
            return Some(end);
        }
        search = end;
    }
    None
}

const SENSITIVE_HEADER_NAMES: [&str; 7] = [
    "x-amz-security-token",
    "proxy-authorization",
    "authorization",
    "x-auth-token",
    "set-cookie",
    "x-api-key",
    "cookie",
];

fn redact_sensitive_headers(input: &str, count: &mut usize) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut idx = 0usize;

    while idx < bytes.len() {
        if let Some(matched) = match_sensitive_header(input, idx) {
            out.push_str(&input[idx..=matched.colon]);
            out.push_str(" [REDACTED:HEADER]");
            *count += 1;
            idx = matched.value_end;
            continue;
        }
        match input[idx..].chars().next() {
            Some(ch) => {
                out.push(ch);
                idx += ch.len_utf8();
            }
            None => break,
        }
    }
    out
}

struct SensitiveHeaderMatch {
    colon: usize,
    value_end: usize,
}

fn match_sensitive_header(input: &str, idx: usize) -> Option<SensitiveHeaderMatch> {
    let bytes = input.as_bytes();
    if idx > 0 {
        let prev = input[..idx].chars().next_back()?;
        if prev.is_ascii_alphanumeric() || prev == '_' {
            return None;
        }
    }

    let mut best_end = None;
    for name in SENSITIVE_HEADER_NAMES {
        let end = idx + name.len();
        if end <= bytes.len()
            && bytes[idx..end].eq_ignore_ascii_case(name.as_bytes())
            && best_end.is_none_or(|best| end > best)
        {
            best_end = Some(end);
        }
    }
    let name_end = best_end?;

    if bytes
        .get(name_end)
        .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
    {
        return None;
    }
    let mut cursor = name_end;
    while cursor < bytes.len() && matches!(bytes[cursor], b' ' | b'\t') {
        cursor += 1;
    }
    if bytes.get(cursor) != Some(&b':') {
        return None;
    }
    let colon = cursor;
    cursor += 1;
    while cursor < bytes.len() && matches!(bytes[cursor], b' ' | b'\t') {
        cursor += 1;
    }
    let value_start = cursor;
    let value_end = find_sensitive_header_value_end(bytes, value_start);
    Some(SensitiveHeaderMatch { colon, value_end })
}

fn find_sensitive_header_value_end(bytes: &[u8], value_start: usize) -> usize {
    let Some(&first) = bytes.get(value_start) else {
        return value_start;
    };
    if matches!(first, b'"' | b'\'') {
        if bytes
            .get(value_start + 1)
            .is_some_and(|next| !is_header_value_boundary(*next))
        {
            let mut cursor = value_start + 1;
            while cursor < bytes.len() {
                if bytes[cursor] == b'\\' && cursor + 1 < bytes.len() {
                    cursor += 2;
                    continue;
                }
                if bytes[cursor] == first {
                    return cursor + 1;
                }
                if is_header_value_boundary(bytes[cursor]) {
                    return cursor;
                }
                cursor += 1;
            }
            return cursor;
        }
        return value_start;
    }
    let mut cursor = value_start;
    while cursor < bytes.len() {
        if bytes[cursor] == b'\\' && cursor + 1 < bytes.len() {
            cursor += 2;
            continue;
        }
        if is_header_value_boundary(bytes[cursor]) {
            break;
        }
        cursor += 1;
    }
    cursor
}

fn is_header_value_boundary(byte: u8) -> bool {
    matches!(byte, b'\n' | b'\r' | b'"' | b'\'' | b',' | b'}' | b']')
}

fn redact_json_sensitive_headers(input: &str, count: &mut usize) -> String {
    let mut out = String::with_capacity(input.len());
    let mut idx = 0usize;
    while idx < input.len() {
        let slice = &input[idx..];
        let Some(ch) = slice.chars().next() else {
            break;
        };
        if ch != '"' {
            out.push(ch);
            idx += ch.len_utf8();
            continue;
        }
        let Some(close_quote) = find_json_string_end(input, idx) else {
            out.push_str(slice);
            break;
        };
        let key = &input[idx + 1..close_quote];
        let is_sensitive = SENSITIVE_HEADER_NAMES
            .iter()
            .any(|sensitive| key.eq_ignore_ascii_case(sensitive));
        if is_sensitive
            && let Some((value_start, value_end, replacement)) =
                json_sensitive_value_after_key(input, close_quote + 1)
        {
            out.push_str(&input[idx..value_start]);
            out.push_str(replacement);
            *count += 1;
            idx = value_end;
            continue;
        }
        out.push_str(&input[idx..=close_quote]);
        idx = close_quote + 1;
    }
    out
}

fn find_json_string_end(input: &str, start: usize) -> Option<usize> {
    let bytes = input.as_bytes();
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'"' => return Some(i),
            _ => i += 1,
        }
    }
    None
}

fn json_sensitive_value_after_key(
    input: &str,
    from: usize,
) -> Option<(usize, usize, &'static str)> {
    let bytes = input.as_bytes();
    let mut i = from;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if bytes.get(i).copied() != Some(b':') {
        return None;
    }
    i += 1;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    match bytes.get(i).copied()? {
        b'"' => {
            let close = find_json_string_end(input, i)?;
            Some((i, close + 1, "\"[REDACTED:HEADER]\""))
        }
        b'[' => {
            let end = find_json_array_end(input, i)?;
            if input[i + 1..end - 1].trim().is_empty() {
                return None;
            }
            Some((i, end, "[\"[REDACTED:HEADER]\"]"))
        }
        _ => None,
    }
}

fn find_json_array_end(input: &str, start: usize) -> Option<usize> {
    let bytes = input.as_bytes();
    let mut depth = 0usize;
    let mut i = start;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                i = find_json_string_end(input, i)? + 1;
                continue;
            }
            b'[' => depth += 1,
            b']' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn redact_heuristic_tokens(input: &str, count: &mut usize) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut idx = 0usize;

    // Reusable per-run suffix metadata for JWT validation. Precomputing it
    // once per delimiter-free run keeps the scan linear even for adversarial
    // inputs such as long runs of `=` / `-` or repeated `eyJ` prefixes.
    let mut jwt_valid: Vec<bool> = Vec::new();
    let mut jwt_dots: Vec<u8> = Vec::new();
    let mut jwt_double_dot: Vec<bool> = Vec::new();

    while idx < bytes.len() {
        if is_token_delimiter_byte(bytes[idx]) {
            // Delimiters are ASCII, so byte and char indices coincide here.
            out.push(char::from(bytes[idx]));
            idx += 1;
            continue;
        }

        // Find the maximal delimiter-free run once instead of rescanning the
        // remaining suffix at every token boundary.
        let run_start = idx;
        let mut run_end = run_start;
        while run_end < bytes.len() && !is_token_delimiter_byte(bytes[run_end]) {
            run_end += 1;
        }
        let run = &input[run_start..run_end];
        let run_len = run.len();

        // `looks_like_jwt` accepts base64url bytes, '.', and 3 or 5 non-empty
        // dot-separated segments (length >= 24). Compute that suffix predicate
        // for every position in one reverse pass.
        let jwt_meta_ready = run.contains("eyJ");
        if jwt_meta_ready {
            jwt_valid.resize(run_len, false);
            jwt_dots.resize(run_len, 0);
            jwt_double_dot.resize(run_len, false);
            let run_bytes = run.as_bytes();
            let mut valid_tail = true;
            let mut dots_tail: u8 = 0;
            let mut double_dot_tail = false;
            for rel in (0..run_len).rev() {
                let b = run_bytes[rel];
                if !(b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.')) {
                    valid_tail = false;
                } else if b == b'.' {
                    dots_tail = dots_tail.saturating_add(1).min(5);
                    if rel + 1 < run_len && run_bytes[rel + 1] == b'.' {
                        double_dot_tail = true;
                    }
                }
                jwt_valid[rel] = valid_tail;
                jwt_dots[rel] = dots_tail;
                jwt_double_dot[rel] = double_dot_tail;
            }
        }
        let run_ends_with_dot = run.as_bytes().last() == Some(&b'.');

        let mut pos = run_start;
        while pos < run_end {
            let candidate = &input[pos..run_end];
            let at_token_boundary = pos == run_start
                || input[..pos]
                    .chars()
                    .next_back()
                    .is_none_or(|prev| !(prev.is_ascii_alphanumeric() || prev == '_'));

            if at_token_boundary {
                let tok_len = run_end - pos;
                let is_jwt = if jwt_meta_ready && candidate.starts_with("eyJ") && tok_len >= 24 {
                    let rel = pos - run_start;
                    let dots = jwt_dots[rel];
                    jwt_valid[rel]
                        && (dots == 2 || dots == 4)
                        && !jwt_double_dot[rel]
                        && !run_ends_with_dot
                } else {
                    false
                };

                let matched_tag = if is_jwt {
                    Some(("[REDACTED:JWT]", 24usize))
                } else if is_aws_access_key_id(candidate) {
                    Some(("[REDACTED:TOKEN]", 20usize))
                } else if candidate.starts_with("sk-")
                    || candidate.starts_with("ghp_")
                    || is_github_pat(candidate)
                    || is_slack_token(candidate)
                    || is_google_api_key(candidate)
                {
                    Some(("[REDACTED:TOKEN]", 12usize))
                } else if looks_like_high_entropy_secret(candidate) {
                    Some(("[REDACTED:HIGH_ENTROPY]", 28usize))
                } else {
                    None
                };

                if let Some((tag, min_len)) = matched_tag
                    && tok_len >= min_len
                {
                    out.push_str(tag);
                    *count += 1;
                    break;
                }
            }

            if let Some(ch) = candidate.chars().next() {
                out.push(ch);
                pos += ch.len_utf8();
            } else {
                break;
            }
        }
        idx = run_end;
    }
    out
}

const fn is_token_delimiter_byte(byte: u8) -> bool {
    byte.is_ascii_whitespace()
        || matches!(byte, b'"' | b'\'' | b',' | b'}' | b']' | b')' | b'&' | b';')
}

fn is_aws_access_key_id(slice: &str) -> bool {
    (slice.starts_with("AKIA") || slice.starts_with("ASIA"))
        && slice.as_bytes().get(4..20).is_some_and(|suffix| {
            suffix
                .iter()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
        })
}

fn has_prefixed_body(
    slice: &str,
    prefix: &str,
    body_len: usize,
    allowed: impl Fn(u8) -> bool,
) -> bool {
    slice.starts_with(prefix)
        && slice
            .as_bytes()
            .get(prefix.len()..prefix.len() + body_len)
            .is_some_and(|body| body.iter().copied().all(allowed))
}

fn is_github_pat(slice: &str) -> bool {
    has_prefixed_body(slice, "github_pat_", 20, |byte| {
        byte.is_ascii_alphanumeric() || byte == b'_'
    })
}

fn is_slack_token(slice: &str) -> bool {
    ["xoxb-", "xoxp-", "xoxa-", "xoxr-", "xoxs-"]
        .iter()
        .any(|prefix| {
            has_prefixed_body(slice, prefix, 10, |byte| {
                byte.is_ascii_alphanumeric() || byte == b'-'
            })
        })
}

fn is_google_api_key(slice: &str) -> bool {
    has_prefixed_body(slice, "AIza", 35, |byte| {
        byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-'
    })
}

fn looks_like_high_entropy_secret(token: &str) -> bool {
    if token.len() < 28 || token.len() > 256 {
        return false;
    }
    if token.starts_with("[REDACTED:")
        || token.contains("://")
        || token.starts_with('/')
        || token.starts_with('.')
        || token.contains('=')
    {
        return false;
    }
    if !token
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'+' | b'/'))
    {
        return false;
    }

    let mut has_lower = false;
    let mut has_upper = false;
    let mut has_digit = false;
    for b in token.bytes() {
        if b.is_ascii_lowercase() {
            has_lower = true;
        } else if b.is_ascii_uppercase() {
            has_upper = true;
        } else if b.is_ascii_digit() {
            has_digit = true;
        }
    }

    let class_count = usize::from(has_lower) + usize::from(has_upper) + usize::from(has_digit);
    if class_count < 3 {
        return false;
    }

    shannon_entropy(token.as_bytes()) >= 4.2
}

fn shannon_entropy(bytes: &[u8]) -> f64 {
    if bytes.is_empty() {
        return 0.0;
    }
    let mut counts = [0u32; 256];
    for &b in bytes {
        counts[usize::from(b)] += 1;
    }
    #[allow(clippy::cast_precision_loss)]
    let len = bytes.len() as f64;
    let mut entropy = 0.0f64;
    for count in counts {
        if count > 0 {
            let p = f64::from(count) / len;
            entropy -= p * p.log2();
        }
    }
    entropy
}

pub(crate) fn is_loopback_endpoint(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(domain)) => domain.eq_ignore_ascii_case("localhost"),
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use zeroize::Zeroizing;

    use super::*;

    #[test]
    fn local_only_blocks_cloud_and_scrubs_multi_stage() {
        let scrubber = SecretScrubber::new(vec![(
            "MY_KEY".to_owned(),
            Zeroizing::new("super-secret-value-99".to_owned()),
        )]);

        let cloud = Url::parse(&format!("{}://{}/v1/chat", "https", "cloud-ai.example")).unwrap();
        let err = scrubber
            .scrub(WorkspaceAiPolicy::LocalOnly, &cloud, "model-a", "hello")
            .unwrap_err();
        assert!(matches!(err, AiError::CloudBlockedByPolicy(_)));

        let local = Url::parse(&format!("{}://{}:11434/api/chat", "http", "127.0.0.1")).unwrap();
        let raw = "Authorization: Bearer abc\nkey=super-secret-value-99\njwt=eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjMifQ.signaturepart\ntoken=ghp_1234567890abcdef";
        let req = scrubber
            .scrub(WorkspaceAiPolicy::LocalOnly, &local, "llama3", raw)
            .unwrap();

        assert!(!req.prompt().contains("super-secret-value-99"));
        assert!(!req.prompt().contains("eyJhbGci"));
        assert!(!req.prompt().contains("ghp_1234567890abcdef"));
        assert!(req.prompt().contains("[REDACTED:HEADER]"));
        assert!(req.prompt().contains("[REDACTED:MY_KEY]"));
        assert!(req.prompt().contains("[REDACTED:JWT]"));
        assert!(req.prompt().contains("[REDACTED:TOKEN]"));
        assert!(req.redaction_count() >= 4);
    }

    #[test]
    fn scrubber_rejects_non_http_schemes_even_for_localhost() {
        let scrubber = SecretScrubber::default();
        for bad in [
            "file://localhost/etc/passwd",
            "ftp://127.0.0.1/data",
            "ws://localhost:11434/ws",
        ] {
            let url = Url::parse(bad).unwrap();
            let err = scrubber
                .scrub(WorkspaceAiPolicy::LocalOnly, &url, "m", "hello")
                .unwrap_err();
            assert!(
                matches!(err, AiError::UnsupportedScheme(_)),
                "expected UnsupportedScheme for {bad}, got {err:?}"
            );
            let err_cloud = scrubber
                .scrub(WorkspaceAiPolicy::CloudAllowed, &url, "m", "hello")
                .unwrap_err();
            assert!(matches!(err_cloud, AiError::UnsupportedScheme(_)));
        }
    }

    #[test]
    fn schema_only_strips_pii_values() {
        let input = serde_json::json!({
            "email": "alice@example.invalid",
            "age": 32,
            "roles": ["admin", "editor"]
        });
        let schema = to_schema_only_json(&input);
        let text = schema.to_string();
        assert!(!text.contains("alice@example.invalid"));
        assert!(!text.contains("admin"));
        assert_eq!(schema["email"], "string");
        assert_eq!(schema["age"], "integer");
        assert_eq!(schema["roles"]["length"], 2);
    }

    #[test]
    fn pem_and_pgp_private_keys_redacted() {
        let mut count = 0usize;
        let input = "before\n-----BEGIN PRIVATE KEY-----\nMIIEvQIBADANBgkqhkiG9w0BAQEFAASC\n";
        let out = redact_pem_blocks(input, &mut count);
        assert!(out.starts_with("before\n"));
        assert!(out.contains("[REDACTED:PEM_PRIVATE_KEY]"));
        assert!(!out.contains("MIIEvQIBADANBgkqhkiG9w0BAQEFAASC"));
        assert_eq!(count, 1);

        let mut pgp_count = 0usize;
        let pgp = "start\n-----BEGIN PGP PRIVATE KEY BLOCK-----\nlQOYBF...\n-----END PGP PRIVATE KEY BLOCK-----\nend";
        let out_pgp = redact_pem_blocks(pgp, &mut pgp_count);
        assert!(out_pgp.contains("[REDACTED:PEM_PRIVATE_KEY]"));
        assert!(!out_pgp.contains("lQOYBF"));
        assert!(out_pgp.ends_with("\nend"));
        assert_eq!(pgp_count, 1);
    }

    #[test]
    fn pem_public_key_preserved_before_private_key() {
        let mut count = 0usize;
        let public = "-----BEGIN PUBLIC KEY-----\nPUBLICDATA123\n-----END PUBLIC KEY-----";
        let private =
            "-----BEGIN RSA PRIVATE KEY-----\nPRIVATEDATA456\n-----END RSA PRIVATE KEY-----";
        let input = format!("{public}\n{private}\nafter");
        let out = redact_pem_blocks(&input, &mut count);
        assert!(out.contains(public));
        assert!(out.contains("[REDACTED:PEM_PRIVATE_KEY]"));
        assert!(!out.contains("PRIVATEDATA456"));
        assert!(out.ends_with("after"));
        assert_eq!(count, 1);
    }

    #[test]
    fn json_sensitive_header_values_and_arrays_redacted() {
        let scrubber = SecretScrubber::default();
        let endpoint = Url::parse("http://127.0.0.1:11434/v1/chat").unwrap();
        let raw = concat!(
            r#"{"headers":{"Authorization":"Bearer zzz-secret","Cookie":["session=abc","csrf=def"],"#,
            r#""X-Api-Key":"key-123","proxy-authorization":"Basic xyz","Set-Cookie":"sid=1","#,
            r#""X-Trace":"keep-me","authorization_url":"https://auth.example/authorize","#,
            r#""nested":{"authorization":"Bearer nested-secret","Cookie":"escaped=\"quoted-secret\"; a=b"}}}"#
        );
        let req = scrubber
            .scrub(WorkspaceAiPolicy::CloudAllowed, &endpoint, "m", raw)
            .unwrap();
        let prompt = req.prompt();
        assert!(!prompt.contains("zzz-secret"));
        assert!(!prompt.contains("session=abc"));
        assert!(!prompt.contains("csrf=def"));
        assert!(!prompt.contains("key-123"));
        assert!(!prompt.contains("Basic xyz"));
        assert!(!prompt.contains("sid=1"));
        assert!(!prompt.contains("nested-secret"));
        assert!(!prompt.contains("quoted-secret"));
        assert!(prompt.contains(r#""Cookie":["[REDACTED:HEADER]"]"#));
        assert!(prompt.contains(r#""X-Trace":"keep-me""#));
        assert!(prompt.contains(r#""authorization_url":"https://auth.example/authorize""#));
        assert_eq!(prompt.matches("[REDACTED:HEADER]").count(), 7);
        assert_eq!(req.redaction_count(), 7);
    }

    #[test]
    fn crlf_header_line_redacted() {
        let mut count = 0usize;
        let input =
            "GET / HTTP/1.1\r\nAuthorization: Bearer crlf-secret\r\nX-Trace: keep\r\n\r\nbody";
        let out = redact_sensitive_headers(input, &mut count);
        assert!(!out.contains("crlf-secret"));
        assert!(out.contains("GET / HTTP/1.1\r\n"));
        assert!(out.contains("Authorization: [REDACTED:HEADER]\r\n"));
        assert!(out.contains("X-Trace: keep\r\n\r\nbody"));
        assert_eq!(count, 1);
    }

    #[test]
    fn token_heuristics_cover_aws_github_slack_google_delimiters_and_high_entropy() {
        let mut count = 0usize;
        let google_key = "AIzaSyA1234567890abcdefghijklmnopqrstuv";
        let gh_pat = "github_pat_11AAAAAA0123456789abcdefghij";
        let slack_p = "xoxp-12345678901-abcdef123456";
        let high_ent = "q8K9mP2vX7nR4wL6zB3tY5cF1hJ0dS8u";
        let input = format!(
            concat!(
                "words risk-assessment-framework task-management-guide; ",
                "k1=sk-proj-AbCdEf1234567890&k2=ghp_1234567890abcdef; ",
                "k3=AKIAIOSFODNN7EXAMPLE k4=xAKIAIOSFODNN7EXAMPLE short=sk-short ",
                "k5=ASIAIOSFODNN7EXAMPLE k6={gh_pat} k7={slack_p} k8={google_key} ",
                "k9={high_ent} ",
                "jwt=eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjMifQ.signaturepart"
            ),
            gh_pat = gh_pat,
            slack_p = slack_p,
            google_key = google_key,
            high_ent = high_ent,
        );
        let out = redact_heuristic_tokens(&input, &mut count);
        assert!(out.contains("risk-assessment-framework"));
        assert!(out.contains("task-management-guide"));
        assert!(out.contains("short=sk-short"));
        assert!(out.contains("k4=xAKIAIOSFODNN7EXAMPLE"));
        assert!(out.contains("k1=[REDACTED:TOKEN]&k2=[REDACTED:TOKEN];"));
        assert!(out.contains("k3=[REDACTED:TOKEN]"));
        assert!(out.contains("k5=[REDACTED:TOKEN]"));
        assert!(out.contains("k6=[REDACTED:TOKEN]"));
        assert!(out.contains("k7=[REDACTED:TOKEN]"));
        assert!(out.contains("k8=[REDACTED:TOKEN]"));
        assert!(out.contains("k9=[REDACTED:HIGH_ENTROPY]"));
        assert!(out.contains("jwt=[REDACTED:JWT]"));
        assert!(!out.contains(google_key));
        assert!(!out.contains(gh_pat));
        assert!(!out.contains(slack_p));
        assert!(!out.contains(high_ent));
        assert_eq!(count, 9);
    }

    #[test]
    fn token_heuristics_scan_long_boundary_runs_in_linear_time() {
        use std::time::Instant;

        let long_boundary = "=".repeat(100_000);
        let token = "sk-proj-AbCdEf1234567890";
        let input = format!("{long_boundary}{token}");
        let mut count = 0usize;
        let start = Instant::now();
        let out = redact_heuristic_tokens(&input, &mut count);
        let elapsed = start.elapsed();
        assert_eq!(count, 1);
        assert!(out.starts_with(&long_boundary));
        assert!(out.ends_with("[REDACTED:TOKEN]"));
        assert!(!out.contains(token));
        assert!(
            elapsed.as_secs() < 2,
            "long boundary run scan took too long: {elapsed:?}"
        );

        // Pure boundary characters must be preserved without over-redaction.
        let bare = "=".repeat(100_000);
        let mut bare_count = 0usize;
        let start = Instant::now();
        let bare_out = redact_heuristic_tokens(&bare, &mut bare_count);
        let elapsed = start.elapsed();
        assert_eq!(bare_out, bare);
        assert_eq!(bare_count, 0);
        assert!(
            elapsed.as_secs() < 2,
            "bare boundary run scan took too long: {elapsed:?}"
        );

        // JWT detection also stays linear on long boundary prefixes.
        let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjMifQ.signaturepart";
        let jwt_input = format!("{}{jwt}", "-".repeat(100_000));
        let mut jwt_count = 0usize;
        let start = Instant::now();
        let jwt_out = redact_heuristic_tokens(&jwt_input, &mut jwt_count);
        let elapsed = start.elapsed();
        assert_eq!(jwt_count, 1);
        assert!(jwt_out.ends_with("[REDACTED:JWT]"));
        assert!(!jwt_out.contains(jwt));
        assert!(
            elapsed.as_secs() < 2,
            "long JWT boundary scan took too long: {elapsed:?}"
        );

        // Five-segment JWE-shaped tokens remain detected; malformed shapes do not.
        let five_segment =
            "eyJhbGciOiJSU0EtT0FFUCJ9.encryptedkey12345.iv1234567890.ciphertext1234.tag12345";
        let mut five_segment_count = 0usize;
        let five_segment_out = redact_heuristic_tokens(five_segment, &mut five_segment_count);
        assert_eq!(five_segment_count, 1);
        assert_eq!(five_segment_out, "[REDACTED:JWT]");
        let malformed = "eyJhbGciOiJIUzI1NiJ9..signaturepart";
        let mut malformed_count = 0usize;
        let malformed_out = redact_heuristic_tokens(malformed, &mut malformed_count);
        assert_eq!(malformed_count, 0);
        assert_eq!(malformed_out, malformed);
    }

    #[test]
    fn known_secret_variants_including_rfc3986_percent20_redacted() {
        let secret = "p@ss/w0rd+with space";
        let scrubber = SecretScrubber::new(vec![(
            "VAR_KEY".to_owned(),
            Zeroizing::new(secret.to_owned()),
        )]);
        let endpoint = Url::parse("http://127.0.0.1:11434/v1").unwrap();

        let b64 = B64.encode(secret.as_bytes());
        let b64_url = B64_URL.encode(secret.as_bytes());
        let form_pct: String = url::form_urlencoded::byte_serialize(secret.as_bytes()).collect();
        let rfc3986_pct = "p%40ss%2Fw0rd%2Bwith%20space";
        let rfc3986_lower = "p%40ss%2fw0rd%2bwith%20space";

        let raw = format!(
            "a={secret} b={b64} c={b64_url} d={form_pct} e={rfc3986_pct} f={rfc3986_lower}"
        );
        let req = scrubber
            .scrub(WorkspaceAiPolicy::CloudAllowed, &endpoint, "m", &raw)
            .unwrap();
        let prompt = req.prompt();
        assert!(!prompt.contains(secret));
        assert!(!prompt.contains(&b64));
        assert!(!prompt.contains(&b64_url));
        assert!(!prompt.contains(&form_pct));
        assert!(!prompt.contains(rfc3986_pct));
        assert!(!prompt.contains(rfc3986_lower));
        assert_eq!(prompt.matches("[REDACTED:VAR_KEY]").count(), 6);
        assert_eq!(req.redaction_count(), 6);
    }

    #[test]
    fn loopback_policy_matrix() {
        let scrubber = SecretScrubber::new(vec![(
            "CLOUD_KEY".to_owned(),
            Zeroizing::new("cloud-secret-value-77".to_owned()),
        )]);

        for allowed in [
            "http://127.0.0.1:11434/v1/chat",
            "http://127.0.0.2:8080/api",
            "http://[::1]:11434/api/chat",
            "http://localhost:11434/api/chat",
        ] {
            let url = Url::parse(allowed).unwrap();
            let req = scrubber
                .scrub(WorkspaceAiPolicy::LocalOnly, &url, "m", "hello")
                .unwrap();
            assert_eq!(req.prompt(), "hello");
        }

        for blocked in [
            "http://localhost.evil.com/v1",
            "http://127.0.0.1.evil.com/v1",
            "https://api.openai.com/v1/chat",
        ] {
            let url = Url::parse(blocked).unwrap();
            let err = scrubber
                .scrub(WorkspaceAiPolicy::LocalOnly, &url, "m", "hello")
                .unwrap_err();
            assert!(matches!(err, AiError::CloudBlockedByPolicy(_)));
        }

        let localhost = Url::parse("http://localhost:11434/api/chat").unwrap();
        let err = scrubber
            .scrub(WorkspaceAiPolicy::Disabled, &localhost, "m", "hello")
            .unwrap_err();
        assert!(matches!(err, AiError::PolicyDisabled));

        let cloud = Url::parse("https://api.openai.com/v1/chat").unwrap();
        let raw = "key=cloud-secret-value-77 token=sk-proj-AbCdEf1234567890";
        let req = scrubber
            .scrub(WorkspaceAiPolicy::CloudAllowed, &cloud, "gpt-test", raw)
            .unwrap();
        assert!(!req.prompt().contains("cloud-secret-value-77"));
        assert!(!req.prompt().contains("sk-proj-AbCdEf1234567890"));
        assert!(req.prompt().contains("[REDACTED:CLOUD_KEY]"));
        assert!(req.prompt().contains("[REDACTED:TOKEN]"));
    }

    #[test]
    fn disabled_policy_always_rejected() {
        let scrubber = SecretScrubber::default();
        let local = Url::parse("http://localhost:11434/v1").unwrap();
        let cloud = Url::parse("https://api.openai.com/v1").unwrap();
        assert!(matches!(
            scrubber.scrub(WorkspaceAiPolicy::Disabled, &local, "m", "hello"),
            Err(AiError::PolicyDisabled)
        ));
        assert!(matches!(
            scrubber.scrub(WorkspaceAiPolicy::Disabled, &cloud, "m", "hello"),
            Err(AiError::PolicyDisabled)
        ));
    }

    #[test]
    fn cloud_allowed_scrubs_known_secret_and_overlap() {
        let scrubber = SecretScrubber::new(vec![
            (
                "SHORT".to_owned(),
                Zeroizing::new("super-secret".to_owned()),
            ),
            (
                "LONG".to_owned(),
                Zeroizing::new("super-secret-value-99".to_owned()),
            ),
        ]);
        let cloud = Url::parse("https://api.openai.com/v1/chat").unwrap();
        let raw = "a=super-secret-value-99&b=super-secret";
        let req = scrubber
            .scrub(WorkspaceAiPolicy::CloudAllowed, &cloud, "gpt-test", raw)
            .unwrap();
        assert!(!req.prompt().contains("super-secret"));
        assert!(req.prompt().contains("[REDACTED:LONG]"));
        assert!(req.prompt().contains("[REDACTED:SHORT]"));
        assert_eq!(req.redaction_count(), 2);
    }

    #[test]
    fn schema_only_nested_and_empty() {
        let input = serde_json::json!({
            "user": {
                "name": "alice",
                "active": true,
                "score": 1.5,
                "deleted": null
            },
            "empty": [],
            "counts": [1, 2, 3]
        });
        let schema = to_schema_only_json(&input);
        assert_eq!(schema["user"]["name"], "string");
        assert_eq!(schema["user"]["active"], "boolean");
        assert_eq!(schema["user"]["score"], "number");
        assert_eq!(schema["user"]["deleted"], "null");
        assert_eq!(schema["empty"]["type"], "array");
        assert_eq!(schema["empty"]["length"], 0);
        assert_eq!(schema["empty"]["item"], "unknown");
        assert_eq!(schema["counts"]["length"], 3);
        assert_eq!(schema["counts"]["item"], "integer");
        assert!(!schema.to_string().contains("alice"));
    }
}
