//! Importers (cURL, Insomnia v4/v5, Postman v2.1, Bruno `.bru`, `OpenAPI` 3.0/3.1,
//! HAR 1.2) and multi-language code snippet generators with automatic secret masking.

use std::fmt::Write as _;

use radome_core::{HeaderItem, HttpSpec, ProtocolKind, RequestSpec};
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub mod export;
pub mod migration;
pub use export::{
    ExportEnvironmentEntry, ExportFormat, ExportOptions, ExportOutput, ExportRequestEntry,
    export_collection, export_har_12, export_insomnia_v4, export_openapi_31, export_postman_v21,
};
pub use migration::{
    DetectedSecret, MigratedRequest, MigrationBundle, detect_import_format, looks_like_secret_key,
    parse_migration_bundle, translate_template_syntax,
};

/// Errors produced by `radome-compat`.
#[derive(Debug, Error)]
pub enum CompatError {
    #[error("unsupported import format: {0}")]
    UnsupportedFormat(String),
    #[error("failed to parse cURL command: {0}")]
    CurlParse(String),
    #[error("failed to parse Bruno .bru file: {0}")]
    BrunoParse(String),
    #[error("invalid JSON payload: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid YAML payload: {0}")]
    Yaml(#[from] serde_yaml_ng::Error),
}

/// Supported external collection import formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportFormat {
    Auto,
    InsomniaV4,
    InsomniaV5,
    PostmanV21,
    PostmanEnvironment,
    Bruno,
    OpenApi3,
    Har12,
    Curl,
}

/// Target programming languages for code snippet generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnippetLanguage {
    Curl,
    RustReqwest,
    GoNetHttp,
    TypeScriptFetch,
    PythonHttpx,
    Swift,
    Kotlin,
}

/// Unified importer dispatching across all supported `ImportFormat` variants.
pub fn import_collection(
    format: ImportFormat,
    input: &str,
) -> Result<Vec<RequestSpec>, CompatError> {
    let resolved = match format {
        ImportFormat::Auto => detect_import_format(input)?,
        other => other,
    };
    match resolved {
        ImportFormat::Auto => Err(CompatError::UnsupportedFormat(
            "could not resolve auto format".to_owned(),
        )),
        ImportFormat::Curl => Ok(vec![import_curl(input)?]),
        ImportFormat::InsomniaV4 => import_insomnia_v4(input),
        ImportFormat::InsomniaV5 => import_insomnia_v5(input),
        ImportFormat::PostmanV21 => import_postman_v21(input),
        ImportFormat::PostmanEnvironment => Ok(Vec::new()),
        ImportFormat::Bruno => Ok(vec![import_bruno(input)?]),
        ImportFormat::OpenApi3 => import_openapi3(input),
        ImportFormat::Har12 => import_har_12(input),
    }
}

/// Parses a single or multi-line `curl` command into a `RequestSpec`.
#[allow(clippy::too_many_lines)]
pub fn import_curl(command: &str) -> Result<RequestSpec, CompatError> {
    let tokens = tokenize_shell(command)?;
    if tokens.is_empty() {
        return Err(CompatError::CurlParse("empty command".to_owned()));
    }

    let mut idx = usize::from(tokens[0].eq_ignore_ascii_case("curl"));
    let mut explicit_method: Option<String> = None;
    let mut head_request = false;
    let mut get_request = false;
    let mut url: Option<String> = None;
    let mut headers: Vec<HeaderItem> = Vec::new();
    let mut data_parts: Vec<String> = Vec::new();

    while idx < tokens.len() {
        let tok = &tokens[idx];
        // Long options may embed their value as `--flag=value`; short options may
        // attach their value directly (`-XPOST`, `-H'X-A: b'`).
        let (flag, inline_value) = if tok.starts_with("--") {
            match tok.split_once('=') {
                Some((name, value)) => (name, Some(value)),
                None => (tok.as_str(), None),
            }
        } else if let Some((short_flag, attached)) = split_attached_short_flag(tok) {
            (short_flag, Some(attached))
        } else {
            (tok.as_str(), None)
        };

        match flag {
            "-X" | "--request" => {
                if let Some(m) = take_flag_value(&tokens, &mut idx, inline_value) {
                    explicit_method = Some(m.to_ascii_uppercase());
                }
            }
            "-H" | "--header" => {
                if let Some(raw_hdr) = take_flag_value(&tokens, &mut idx, inline_value)
                    && let Some((k, v)) = raw_hdr.split_once(':')
                {
                    headers.push(HeaderItem {
                        name: k.trim().to_owned(),
                        value: v.trim().to_owned(),
                        enabled: true,
                    });
                }
            }
            "-d" | "--data" | "--data-raw" | "--data-binary" | "--data-urlencode" => {
                if let Some(d) = take_flag_value(&tokens, &mut idx, inline_value) {
                    data_parts.push(d);
                }
            }
            "-I" | "--head" => {
                head_request = true;
            }
            "-G" | "--get" => {
                get_request = true;
            }
            "--url" => {
                if let Some(u) = take_flag_value(&tokens, &mut idx, inline_value) {
                    url = Some(u);
                }
            }
            flag if flag.starts_with('-') => {
                if inline_value.is_none()
                    && (is_curl_value_taking_flag(flag)
                        || (!is_curl_boolean_flag(flag)
                            && should_consume_unknown_flag_value(&tokens, idx)))
                {
                    idx += 1;
                }
            }
            positional => {
                if url.is_none() {
                    url = Some(positional.to_owned());
                }
            }
        }
        idx += 1;
    }

    let mut final_url = url.ok_or_else(|| CompatError::CurlParse("missing URL".to_owned()))?;
    let body = if data_parts.is_empty() {
        None
    } else if get_request {
        final_url = append_query_string(&final_url, &data_parts.join("&"));
        None
    } else {
        Some(data_parts.join("&"))
    };
    let final_method = if let Some(method) = explicit_method {
        method
    } else if get_request {
        "GET".to_owned()
    } else if head_request {
        "HEAD".to_owned()
    } else if !data_parts.is_empty() {
        "POST".to_owned()
    } else {
        "GET".to_owned()
    };
    let mut spec = RequestSpec::new_http(
        format!("{final_method} {final_url}"),
        final_method,
        final_url,
    );
    if let Some(http) = spec.http.as_mut() {
        http.headers = headers;
        http.body = body;
    }
    Ok(spec)
}

/// Splits an attached short-option value such as `-XPOST` or `-H'X-A: b'`
/// (already unquoted by the tokenizer) into its canonical flag and attached value.
fn split_attached_short_flag(token: &str) -> Option<(&'static str, &str)> {
    let rest = token.strip_prefix('-')?;
    if rest.is_empty() || rest.starts_with('-') {
        return None;
    }
    let first = rest.chars().next()?;
    let flag = match first {
        'X' => "-X",
        'H' => "-H",
        'd' => "-d",
        'u' => "-u",
        'A' => "-A",
        'b' => "-b",
        'c' => "-c",
        'e' => "-e",
        'o' => "-o",
        'm' => "-m",
        'x' => "-x",
        'U' => "-U",
        'K' => "-K",
        'w' => "-w",
        'T' => "-T",
        'F' => "-F",
        _ => return None,
    };
    let attached = &rest[first.len_utf8()..];
    if attached.is_empty() {
        return None;
    }
    Some((flag, attached))
}

/// Appends a raw query string to a URL, preserving any existing query and fragment.
fn append_query_string(url: &str, query: &str) -> String {
    let (without_fragment, fragment) = match url.split_once('#') {
        Some((before, frag)) => (before, Some(frag)),
        None => (url, None),
    };
    let mut rebuilt = without_fragment.to_owned();
    if rebuilt.contains('?') {
        if !rebuilt.ends_with('?') && !rebuilt.ends_with('&') {
            rebuilt.push('&');
        }
    } else {
        rebuilt.push('?');
    }
    rebuilt.push_str(query);
    if let Some(frag) = fragment {
        rebuilt.push('#');
        rebuilt.push_str(frag);
    }
    rebuilt
}

fn percent_encode_query_component(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

fn take_flag_value(
    tokens: &[String],
    idx: &mut usize,
    inline_value: Option<&str>,
) -> Option<String> {
    if let Some(value) = inline_value {
        Some(value.to_owned())
    } else {
        *idx += 1;
        tokens.get(*idx).cloned()
    }
}

fn looks_like_url(token: &str) -> bool {
    let lower = token.to_ascii_lowercase();
    lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("ws://")
        || lower.starts_with("wss://")
}

/// For an unknown flag without an inline `=value`, consumes the immediately
/// following non-flag token if it does not itself look like a URL and a later
/// token provides the URL.
fn should_consume_unknown_flag_value(tokens: &[String], flag_idx: usize) -> bool {
    let Some(next) = tokens.get(flag_idx + 1) else {
        return false;
    };
    if next.starts_with('-') || looks_like_url(next) {
        return false;
    }
    tokens[flag_idx + 2..]
        .iter()
        .any(|later| looks_like_url(later))
}

fn is_curl_boolean_flag(flag: &str) -> bool {
    matches!(
        flag,
        "-s" | "--silent"
            | "-S"
            | "--show-error"
            | "-L"
            | "--location"
            | "-k"
            | "--insecure"
            | "-i"
            | "--include"
            | "-I"
            | "--head"
            | "-v"
            | "--verbose"
            | "-f"
            | "--fail"
            | "-G"
            | "--get"
            | "-4"
            | "--ipv4"
            | "-6"
            | "--ipv6"
            | "--compressed"
            | "--http1.1"
            | "--http2"
            | "--http3"
            | "-N"
            | "--no-buffer"
    )
}

fn is_curl_value_taking_flag(flag: &str) -> bool {
    matches!(
        flag,
        "-u" | "--user"
            | "-A"
            | "--user-agent"
            | "-b"
            | "--cookie"
            | "-c"
            | "--cookie-jar"
            | "-e"
            | "--referer"
            | "-o"
            | "--output"
            | "-m"
            | "--max-time"
            | "--connect-timeout"
            | "--retry"
            | "--retry-delay"
            | "--max-redirs"
            | "-x"
            | "--proxy"
            | "-U"
            | "--proxy-user"
            | "--cacert"
            | "--capath"
            | "--cert"
            | "--key"
            | "--resolve"
            | "--interface"
            | "--unix-socket"
            | "--oauth2-bearer"
            | "--aws-sigv4"
            | "--dns-servers"
            | "--ciphers"
            | "--tls-max"
            | "--proto"
            | "--limit-rate"
            | "-K"
            | "--config"
            | "-w"
            | "--write-out"
            | "-T"
            | "--upload-file"
            | "-F"
            | "--form"
    )
}

/// Imports requests from an Insomnia v4 JSON export.
pub fn import_insomnia_v4(json_str: &str) -> Result<Vec<RequestSpec>, CompatError> {
    let root: serde_json::Value = serde_json::from_str(json_str)?;
    let resources = root
        .get("resources")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| {
            CompatError::UnsupportedFormat("missing Insomnia resources array".to_owned())
        })?;

    let mut out = Vec::new();
    for res in resources {
        if res.get("_type").and_then(serde_json::Value::as_str) != Some("request") {
            continue;
        }
        out.push(insomnia_request_from_value(res));
    }
    Ok(out)
}

/// Imports requests from an Insomnia v5 YAML or JSON export (`collection` tree).
pub fn import_insomnia_v5(input: &str) -> Result<Vec<RequestSpec>, CompatError> {
    let root: serde_json::Value = serde_yaml_ng::from_str(input)?;
    let mut out = Vec::new();

    if let Some(collection) = root.get("collection").and_then(serde_json::Value::as_array) {
        collect_insomnia_v5_items(collection, &mut out);
        return Ok(out);
    }

    if let Some(resources) = root.get("resources").and_then(serde_json::Value::as_array) {
        for res in resources {
            if res.get("_type").and_then(serde_json::Value::as_str) == Some("request") {
                out.push(insomnia_request_from_value(res));
            }
        }
        return Ok(out);
    }

    Err(CompatError::UnsupportedFormat(
        "missing Insomnia v5 `collection` array".to_owned(),
    ))
}

fn collect_insomnia_v5_items(items: &[serde_json::Value], out: &mut Vec<RequestSpec>) {
    for item in items {
        if let Some(children) = item.get("children").and_then(serde_json::Value::as_array) {
            collect_insomnia_v5_items(children, out);
            continue;
        }
        if item
            .get("url")
            .and_then(serde_json::Value::as_str)
            .is_some()
        {
            out.push(insomnia_request_from_value(item));
        }
    }
}

fn insomnia_request_from_value(res: &serde_json::Value) -> RequestSpec {
    let name = res
        .get("name")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("Imported Request");
    let method = res
        .get("method")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("GET")
        .to_ascii_uppercase();
    let url = res
        .get("url")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    let body = res.get("body").and_then(|b| {
        b.get("text")
            .and_then(serde_json::Value::as_str)
            .map(ToOwned::to_owned)
            .or_else(|| {
                b.get("params")
                    .and_then(serde_json::Value::as_array)
                    .map(|params| {
                        params
                            .iter()
                            .filter(|p| {
                                !p.get("disabled")
                                    .and_then(serde_json::Value::as_bool)
                                    .unwrap_or(false)
                            })
                            .filter_map(|p| {
                                let k = p.get("name").and_then(serde_json::Value::as_str)?;
                                let v = p
                                    .get("value")
                                    .and_then(serde_json::Value::as_str)
                                    .unwrap_or("");
                                Some(format!("{k}={v}"))
                            })
                            .collect::<Vec<_>>()
                            .join("&")
                    })
                    .filter(|s| !s.is_empty())
            })
    });

    let mut headers = Vec::new();
    if let Some(arr) = res.get("headers").and_then(serde_json::Value::as_array) {
        for h in arr {
            let h_name = h
                .get("name")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            let h_val = h
                .get("value")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            let disabled = h
                .get("disabled")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
            if !h_name.is_empty() {
                headers.push(HeaderItem {
                    name: h_name.to_owned(),
                    value: h_val.to_owned(),
                    enabled: !disabled,
                });
            }
        }
    }

    let mut spec = RequestSpec::new_http(name, method, url);
    if let Some(http) = spec.http.as_mut() {
        http.headers = headers;
        http.body = body;
    }
    spec
}

/// Imports requests from a Postman Collection v2.1 JSON file (recursively across folders).
pub fn import_postman_v21(json_str: &str) -> Result<Vec<RequestSpec>, CompatError> {
    let root: serde_json::Value = serde_json::from_str(json_str)?;
    let items = root
        .get("item")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| CompatError::UnsupportedFormat("missing Postman item array".to_owned()))?;

    let mut out = Vec::new();
    collect_postman_items(items, &mut out);
    Ok(out)
}

fn collect_postman_items(items: &[serde_json::Value], out: &mut Vec<RequestSpec>) {
    for item in items {
        if let Some(children) = item.get("item").and_then(serde_json::Value::as_array) {
            collect_postman_items(children, out);
            continue;
        }
        let Some(req) = item.get("request") else {
            continue;
        };
        let name = item
            .get("name")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("Postman Request");
        let method = req
            .get("method")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("GET");
        let url = match req.get("url") {
            Some(serde_json::Value::String(s)) => s.clone(),
            Some(serde_json::Value::Object(obj)) => obj
                .get("raw")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_owned(),
            _ => String::new(),
        };
        let body = req
            .get("body")
            .and_then(|b| b.get("raw"))
            .and_then(serde_json::Value::as_str)
            .map(ToOwned::to_owned);

        let mut headers = Vec::new();
        if let Some(arr) = req.get("header").and_then(serde_json::Value::as_array) {
            for h in arr {
                let k = h
                    .get("key")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("");
                let v = h
                    .get("value")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("");
                let disabled = h
                    .get("disabled")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false);
                if !k.is_empty() {
                    headers.push(HeaderItem {
                        name: k.to_owned(),
                        value: v.to_owned(),
                        enabled: !disabled,
                    });
                }
            }
        }

        let mut spec = RequestSpec::new_http(name, method, url);
        if let Some(http) = spec.http.as_mut() {
            http.headers = headers;
            http.body = body;
        }
        out.push(spec);
    }
}

/// Parses a Bruno `.bru` DSL request file (`meta`, `get`/`post`/`put`/`delete`/`patch`/
/// `head`/`options`, `headers`, `query`, `auth:bearer`, and `body:*` blocks).
pub fn import_bruno(bru_text: &str) -> Result<RequestSpec, CompatError> {
    let blocks = parse_bru_blocks(bru_text)?;
    if blocks.is_empty() {
        return Err(CompatError::BrunoParse("no Bruno blocks found".to_owned()));
    }

    let mut name: Option<String> = None;
    let mut method: Option<String> = None;
    let mut url: Option<String> = None;
    let mut headers: Vec<HeaderItem> = Vec::new();
    let mut query_params: Vec<(String, String)> = Vec::new();
    let mut body: Option<String> = None;
    let mut bearer_token: Option<String> = None;

    for (block_name, content) in blocks {
        let lower = block_name.to_ascii_lowercase();
        match lower.as_str() {
            "meta" => {
                for (k, v, enabled) in parse_bru_kv_lines(&content) {
                    if enabled && k.eq_ignore_ascii_case("name") {
                        name = Some(v);
                    }
                }
            }
            "get" | "post" | "put" | "delete" | "patch" | "head" | "options" => {
                method = Some(lower.to_ascii_uppercase());
                for (k, v, enabled) in parse_bru_kv_lines(&content) {
                    if enabled && k.eq_ignore_ascii_case("url") {
                        url = Some(v);
                    }
                }
            }
            "headers" => {
                for (k, v, enabled) in parse_bru_kv_lines(&content) {
                    headers.push(HeaderItem {
                        name: k,
                        value: v,
                        enabled,
                    });
                }
            }
            "query" | "params:query" => {
                for (k, v, enabled) in parse_bru_kv_lines(&content) {
                    if enabled {
                        query_params.push((k, v));
                    }
                }
            }
            "auth:bearer" => {
                for (k, v, enabled) in parse_bru_kv_lines(&content) {
                    if enabled && k.eq_ignore_ascii_case("token") {
                        bearer_token = Some(v);
                    }
                }
            }
            "body:json" | "body:text" | "body:xml" | "body:graphql" | "body" => {
                let trimmed = content.trim();
                if !trimmed.is_empty() {
                    body = Some(trimmed.to_owned());
                }
            }
            _ => {}
        }
    }

    let final_method = method.ok_or_else(|| {
        CompatError::BrunoParse("missing HTTP method block (e.g. `get`, `post`)".to_owned())
    })?;
    let mut final_url = url
        .filter(|u| !u.is_empty())
        .ok_or_else(|| CompatError::BrunoParse("missing `url` inside method block".to_owned()))?;

    if !query_params.is_empty() {
        let qs = query_params
            .iter()
            .map(|(k, v)| {
                format!(
                    "{}={}",
                    percent_encode_query_component(k),
                    percent_encode_query_component(v)
                )
            })
            .collect::<Vec<_>>()
            .join("&");
        final_url = append_query_string(&final_url, &qs);
    }

    if let Some(token) = bearer_token
        && !headers
            .iter()
            .any(|h| h.name.eq_ignore_ascii_case("authorization"))
    {
        headers.push(HeaderItem {
            name: "Authorization".to_owned(),
            value: format!("Bearer {token}"),
            enabled: true,
        });
    }

    let final_name = name.unwrap_or_else(|| format!("{final_method} {final_url}"));
    let mut spec = RequestSpec::new_http(final_name, final_method, final_url);
    if let Some(http) = spec.http.as_mut() {
        http.headers = headers;
        http.body = body;
    }
    Ok(spec)
}

fn parse_bru_blocks(input: &str) -> Result<Vec<(String, String)>, CompatError> {
    let mut blocks = Vec::new();
    let lines: Vec<&str> = input.lines().collect();
    let mut idx = 0usize;

    while idx < lines.len() {
        let trimmed = lines[idx].trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("//") {
            idx += 1;
            continue;
        }
        let Some(header_prefix) = trimmed.strip_suffix('{') else {
            idx += 1;
            continue;
        };
        let block_name = header_prefix.trim().to_owned();
        if block_name.is_empty() {
            idx += 1;
            continue;
        }

        idx += 1;
        let lower_name = block_name.to_ascii_lowercase();
        let is_body_block = lower_name == "body" || lower_name.starts_with("body:");
        let mut depth = 1usize;
        let mut raw_lines = Vec::new();
        while idx < lines.len() {
            let line = lines[idx];
            if is_body_block {
                // Body blocks may contain arbitrary unbalanced braces (plain text,
                // templates, etc.), so they terminate only at an unindented `}` line.
                if is_bru_block_terminator(line) {
                    depth = 0;
                    idx += 1;
                    break;
                }
                raw_lines.push(line);
                idx += 1;
                continue;
            }
            if depth == 1 && line.trim() == "}" {
                depth = 0;
                idx += 1;
                break;
            }
            depth = update_brace_depth(depth, line);
            if depth == 0 {
                idx += 1;
                break;
            }
            raw_lines.push(line);
            idx += 1;
        }
        if depth != 0 {
            return Err(CompatError::BrunoParse(format!(
                "unterminated `{block_name}` block"
            )));
        }
        let dedented = dedent_lines(&raw_lines);
        blocks.push((block_name, dedented));
    }

    Ok(blocks)
}

fn is_bru_block_terminator(line: &str) -> bool {
    line.trim() == "}" && !line.starts_with(' ') && !line.starts_with('\t')
}

fn update_brace_depth(mut depth: usize, line: &str) -> usize {
    let mut in_string = false;
    let mut escaped = false;
    for ch in line.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_string => escaped = true,
            '"' => in_string = !in_string,
            '{' if !in_string => depth += 1,
            '}' if !in_string => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    depth
}

fn dedent_lines(lines: &[&str]) -> String {
    let min_indent = lines
        .iter()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.len() - line.trim_start_matches([' ', '\t']).len())
        .min()
        .unwrap_or(0);
    lines
        .iter()
        .map(|line| {
            if line.trim().is_empty() {
                ""
            } else {
                line.get(min_indent..).unwrap_or_else(|| line.trim_start())
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn parse_bru_kv_lines(content: &str) -> Vec<(String, String, bool)> {
    let mut entries = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("//") {
            continue;
        }
        let (enabled, rest) = if let Some(disabled_rest) = trimmed.strip_prefix('~') {
            (false, disabled_rest.trim_start())
        } else {
            (true, trimmed)
        };
        if let Some((k, v)) = rest.split_once(':') {
            let key = k.trim();
            let val = v.trim();
            if !key.is_empty() {
                entries.push((key.to_owned(), val.to_owned(), enabled));
            }
        }
    }
    entries
}

/// Imports HTTP requests from an HTTP Archive (HAR 1.2) JSON document (`log.entries`).
pub fn import_har_12(json_str: &str) -> Result<Vec<RequestSpec>, CompatError> {
    let root: serde_json::Value = serde_json::from_str(json_str)?;
    let entries = root
        .get("log")
        .and_then(|log| log.get("entries"))
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| {
            CompatError::UnsupportedFormat("missing HAR `log.entries` array".to_owned())
        })?;

    let mut out = Vec::new();
    for entry in entries {
        let Some(req) = entry.get("request") else {
            continue;
        };
        let method = req
            .get("method")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("GET")
            .to_ascii_uppercase();
        let url = req
            .get("url")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        if url.is_empty() {
            continue;
        }

        let mut headers = Vec::new();
        if let Some(arr) = req.get("headers").and_then(serde_json::Value::as_array) {
            for h in arr {
                let k = h
                    .get("name")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("");
                let v = h
                    .get("value")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("");
                // Skip HTTP/2 pseudo-headers such as `:authority`, `:method`, `:path`, `:scheme`.
                if !k.is_empty() && !k.starts_with(':') {
                    headers.push(HeaderItem {
                        name: k.to_owned(),
                        value: v.to_owned(),
                        enabled: true,
                    });
                }
            }
        }

        let body = req.get("postData").and_then(|pd| {
            pd.get("text")
                .and_then(serde_json::Value::as_str)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
                .or_else(|| {
                    pd.get("params")
                        .and_then(serde_json::Value::as_array)
                        .map(|params| {
                            params
                                .iter()
                                .filter_map(|p| {
                                    let k = p.get("name").and_then(serde_json::Value::as_str)?;
                                    let v = p
                                        .get("value")
                                        .and_then(serde_json::Value::as_str)
                                        .unwrap_or("");
                                    Some(format!("{k}={v}"))
                                })
                                .collect::<Vec<_>>()
                                .join("&")
                        })
                        .filter(|s| !s.is_empty())
                })
        });

        let mut spec = RequestSpec::new_http(format!("{method} {url}"), method, url);
        if let Some(http) = spec.http.as_mut() {
            http.headers = headers;
            http.body = body;
        }
        out.push(spec);
    }

    Ok(out)
}

/// Imports endpoints from an `OpenAPI` 3.0 / 3.1 YAML or JSON specification.
pub fn import_openapi3(spec_text: &str) -> Result<Vec<RequestSpec>, CompatError> {
    let root: serde_json::Value = serde_yaml_ng::from_str(spec_text)?;
    let base_url = root
        .get("servers")
        .and_then(serde_json::Value::as_array)
        .and_then(|s| s.first())
        .and_then(|s| s.get("url"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or("{{ env.BASE_URL }}")
        .trim_end_matches('/');

    let paths = root
        .get("paths")
        .and_then(serde_json::Value::as_object)
        .ok_or_else(|| CompatError::UnsupportedFormat("missing OpenAPI paths object".to_owned()))?;

    let mut out = Vec::new();
    for (path, path_item) in paths {
        let Some(methods_obj) = path_item.as_object() else {
            continue;
        };
        for (method, op) in methods_obj {
            if !matches!(
                method.to_ascii_lowercase().as_str(),
                "get" | "post" | "put" | "patch" | "delete" | "head" | "options"
            ) {
                continue;
            }
            let name = op
                .get("summary")
                .or_else(|| op.get("operationId"))
                .and_then(serde_json::Value::as_str)
                .map_or_else(
                    || format!("{} {path}", method.to_ascii_uppercase()),
                    ToOwned::to_owned,
                );
            let url = format!("{base_url}{path}");
            out.push(RequestSpec::new_http(
                name,
                method.to_ascii_uppercase(),
                url,
            ));
        }
    }
    Ok(out)
}

/// Generates a code snippet for an HTTP `RequestSpec`.
/// When `mask_secrets` is `true` (default), sensitive headers and query parameters
/// are replaced with redaction placeholders.
pub fn generate_snippet(
    spec: &RequestSpec,
    lang: SnippetLanguage,
    mask_secrets: bool,
) -> Result<String, CompatError> {
    if spec.protocol != ProtocolKind::Http {
        return Err(CompatError::UnsupportedFormat(format!(
            "{:?}",
            spec.protocol
        )));
    }
    let http = spec
        .http
        .as_ref()
        .ok_or_else(|| CompatError::UnsupportedFormat("missing http spec".to_owned()))?;

    let safe_url = if mask_secrets {
        mask_sensitive_query_params(&http.url)
    } else {
        http.url.clone()
    };

    let safe_headers: Vec<(&str, String)> = http
        .headers
        .iter()
        .filter(|h| h.enabled)
        .map(|h| {
            let val = if mask_secrets && is_sensitive_header(&h.name) {
                format!("<REDACTED:{}>", h.name.to_ascii_uppercase())
            } else {
                h.value.clone()
            };
            (h.name.as_str(), val)
        })
        .collect();

    Ok(match lang {
        SnippetLanguage::Curl => render_curl(http, &safe_url, &safe_headers),
        SnippetLanguage::RustReqwest => render_rust_reqwest(http, &safe_url, &safe_headers),
        SnippetLanguage::GoNetHttp => render_go_http(http, &safe_url, &safe_headers),
        SnippetLanguage::TypeScriptFetch => render_ts_fetch(http, &safe_url, &safe_headers),
        SnippetLanguage::PythonHttpx => render_python_httpx(http, &safe_url, &safe_headers),
        SnippetLanguage::Swift => render_swift_urlsession(http, &safe_url, &safe_headers),
        SnippetLanguage::Kotlin => render_kotlin_okhttp(http, &safe_url, &safe_headers),
    })
}

fn canonical_secret_key(raw: &str) -> String {
    raw.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn percent_decode_query_key(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut idx = 0usize;
    while idx < bytes.len() {
        if bytes[idx] == b'%' && idx + 2 < bytes.len() {
            let high = char::from(bytes[idx + 1]).to_digit(16);
            let low = char::from(bytes[idx + 2]).to_digit(16);
            if let (Some(high), Some(low)) = (high, low)
                && let Ok(decoded) = u8::try_from(high * 16 + low)
            {
                out.push(decoded);
                idx += 3;
                continue;
            }
        }
        out.push(bytes[idx]);
        idx += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn is_sensitive_header(name: &str) -> bool {
    matches!(
        canonical_secret_key(name).as_str(),
        "authorization"
            | "proxyauthorization"
            | "cookie"
            | "setcookie"
            | "xapikey"
            | "apikey"
            | "xgoogapikey"
            | "xauthtoken"
            | "xamzsecuritytoken"
            | "accesstoken"
            | "xaccesstoken"
            | "refreshtoken"
            | "xrefreshtoken"
            | "idtoken"
            | "xidtoken"
            | "sessiontoken"
            | "xsessiontoken"
    )
}

fn is_sensitive_query_param(name: &str) -> bool {
    let decoded = percent_decode_query_key(name);
    matches!(
        canonical_secret_key(&decoded).as_str(),
        "apikey"
            | "xapikey"
            | "xgoogapikey"
            | "token"
            | "accesstoken"
            | "refreshtoken"
            | "idtoken"
            | "sessiontoken"
            | "authtoken"
            | "secret"
            | "clientsecret"
            | "key"
            | "password"
            | "auth"
    )
}

fn mask_sensitive_query_params(url: &str) -> String {
    let (without_fragment, fragment) = match url.split_once('#') {
        Some((before, frag)) => (before, Some(frag)),
        None => (url, None),
    };
    let Some((base, query)) = without_fragment.split_once('?') else {
        return url.to_owned();
    };

    let masked_pairs: Vec<String> = query
        .split('&')
        .map(|pair| match pair.split_once('=') {
            Some((key, _val)) if is_sensitive_query_param(key) => {
                format!("{key}=<REDACTED:{}>", key.to_ascii_uppercase())
            }
            None if is_sensitive_query_param(pair) => {
                format!("{pair}=<REDACTED:{}>", pair.to_ascii_uppercase())
            }
            _ => pair.to_owned(),
        })
        .collect();

    let mut rebuilt = format!("{base}?{}", masked_pairs.join("&"));
    if let Some(frag) = fragment {
        rebuilt.push('#');
        rebuilt.push_str(frag);
    }
    rebuilt
}

fn shell_single_quote_escape(value: &str) -> String {
    value.replace('\'', "'\\''")
}

fn render_curl(http: &HttpSpec, safe_url: &str, headers: &[(&str, String)]) -> String {
    let mut out = format!(
        "curl -X '{}' '{}'",
        shell_single_quote_escape(&http.method),
        shell_single_quote_escape(safe_url)
    );
    for (k, v) in headers {
        let _ = write!(
            out,
            " \\\n  -H '{}'",
            shell_single_quote_escape(&format!("{k}: {v}"))
        );
    }
    if let Some(body) = &http.body {
        let escaped = shell_single_quote_escape(body);
        let _ = write!(out, " \\\n  --data-raw '{escaped}'");
    }
    out
}

fn render_rust_reqwest(http: &HttpSpec, safe_url: &str, headers: &[(&str, String)]) -> String {
    let mut out = String::from("let client = reqwest::Client::new();\n");
    let method = http.method.to_ascii_uppercase();
    let _ = write!(
        out,
        "let resp = client.request(reqwest::Method::from_bytes({method:?}.as_bytes()).expect(\"valid HTTP method\"), {safe_url:?})"
    );
    for (k, v) in headers {
        let _ = write!(out, "\n    .header({k:?}, {v:?})");
    }
    if let Some(body) = &http.body {
        let _ = write!(out, "\n    .body({body:?})");
    }
    out.push_str("\n    .send()\n    .await?;\n");
    out
}

fn render_go_http(http: &HttpSpec, safe_url: &str, headers: &[(&str, String)]) -> String {
    let mut out = String::new();
    let body_expr = http
        .body
        .as_ref()
        .map_or_else(|| "nil".to_owned(), |b| format!("strings.NewReader({b:?})"));
    let _ = writeln!(
        out,
        "req, err := http.NewRequest({:?}, {:?}, {body_expr})",
        http.method, safe_url
    );
    for (k, v) in headers {
        let _ = writeln!(out, "req.Header.Set({k:?}, {v:?})");
    }
    out.push_str("resp, err := http.DefaultClient.Do(req)\n");
    out
}

fn render_ts_fetch(http: &HttpSpec, safe_url: &str, headers: &[(&str, String)]) -> String {
    let mut out = format!("const res = await fetch({safe_url:?}, {{\n");
    let _ = writeln!(out, "  method: {:?},", http.method);
    if !headers.is_empty() {
        out.push_str("  headers: {\n");
        for (k, v) in headers {
            let _ = writeln!(out, "    {k:?}: {v:?},");
        }
        out.push_str("  },\n");
    }
    if let Some(body) = &http.body {
        let _ = writeln!(out, "  body: {body:?},");
    }
    out.push_str("});\n");
    out
}

fn render_python_httpx(http: &HttpSpec, safe_url: &str, headers: &[(&str, String)]) -> String {
    let mut out = String::from("import httpx\n\n");
    let _ = writeln!(out, "resp = httpx.request(");
    let _ = writeln!(out, "    {:?},", http.method);
    let _ = writeln!(out, "    {safe_url:?},");
    if !headers.is_empty() {
        out.push_str("    headers={\n");
        for (k, v) in headers {
            let _ = writeln!(out, "        {k:?}: {v:?},");
        }
        out.push_str("    },\n");
    }
    if let Some(body) = &http.body {
        let _ = writeln!(out, "    content={body:?},");
    }
    out.push_str(")\n");
    out
}

fn render_swift_urlsession(http: &HttpSpec, safe_url: &str, headers: &[(&str, String)]) -> String {
    let mut out = String::from("import Foundation\n\n");
    let _ = writeln!(
        out,
        "guard let url = URL(string: {safe_url:?}) else {{ fatalError(\"Invalid URL\") }}"
    );
    out.push_str("var request = URLRequest(url: url)\n");
    let _ = writeln!(
        out,
        "request.httpMethod = {:?}",
        http.method.to_ascii_uppercase()
    );
    for (k, v) in headers {
        let _ = writeln!(out, "request.setValue({v:?}, forHTTPHeaderField: {k:?})");
    }
    if let Some(body) = &http.body {
        let _ = writeln!(out, "request.httpBody = {body:?}.data(using: .utf8)");
    }
    out.push_str("let (data, response) = try await URLSession.shared.data(for: request)\n");
    out.push_str("print((response as? HTTPURLResponse)?.statusCode ?? 0, data.count)\n");
    out
}

fn render_kotlin_okhttp(http: &HttpSpec, safe_url: &str, headers: &[(&str, String)]) -> String {
    let mut out = String::from(
        "import okhttp3.MediaType.Companion.toMediaType\nimport okhttp3.OkHttpClient\nimport okhttp3.Request\nimport okhttp3.RequestBody.Companion.toRequestBody\n\n",
    );
    out.push_str("val client = OkHttpClient()\n");
    let ct = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
        .map_or("application/json; charset=utf-8", |(_, v)| v.as_str());
    let method = http.method.to_ascii_uppercase();
    if let Some(body) = &http.body {
        let _ = writeln!(
            out,
            "val body = {body:?}.toRequestBody({ct:?}.toMediaType())"
        );
    }
    out.push_str("val request = Request.Builder()\n");
    let _ = writeln!(out, "    .url({safe_url:?})");
    for (k, v) in headers {
        let _ = writeln!(out, "    .addHeader({k:?}, {v:?})");
    }
    if http.body.is_some() {
        let _ = writeln!(out, "    .method({method:?}, body)");
    } else if matches!(method.as_str(), "POST" | "PUT" | "PATCH") {
        let _ = writeln!(out, "    .method({method:?}, \"\".toRequestBody(null))");
    } else {
        let _ = writeln!(out, "    .method({method:?}, null)");
    }
    out.push_str("    .build()\n");
    out.push_str("client.newCall(request).execute().use { response ->\n");
    out.push_str("    println(response.code)\n");
    out.push_str("    println(response.body?.string())\n");
    out.push_str("}\n");
    out
}

fn tokenize_shell(input: &str) -> Result<Vec<String>, CompatError> {
    let cleaned = input.replace("\\\r\n", " ").replace("\\\n", " ");
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut chars = cleaned.chars().peekable();

    while let Some(c) = chars.next() {
        match c {
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            '\\' if in_double => {
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            }
            ch if ch.is_whitespace() && !in_single && !in_double => {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
            }
            ch => current.push(ch),
        }
    }
    if in_single || in_double {
        return Err(CompatError::CurlParse("unterminated quote".to_owned()));
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    Ok(tokens)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curl_import_and_masked_snippet_generation() {
        let cmd = format!(
            "curl -X POST {}://{}/v1/items \\\n  -H 'Authorization: Bearer super-secret' \\\n  -H 'Content-Type: application/json' \\\n  --data-raw '{{\"name\":\"radome\"}}'",
            "https", "api.example"
        );
        let spec = import_curl(&cmd).unwrap();
        let http = spec.http.as_ref().unwrap();
        assert_eq!(http.method, "POST");
        assert_eq!(http.headers.len(), 2);
        assert_eq!(http.body.as_deref(), Some("{\"name\":\"radome\"}"));

        let masked = generate_snippet(&spec, SnippetLanguage::Curl, true).unwrap();
        assert!(!masked.contains("super-secret"));
        assert!(masked.contains("<REDACTED:AUTHORIZATION>"));

        let unmasked = generate_snippet(&spec, SnippetLanguage::RustReqwest, false).unwrap();
        assert!(unmasked.contains("super-secret"));
    }

    #[test]
    fn curl_import_skips_value_taking_flags_unknown_flags_and_concatenates_data() {
        let spec = import_curl("curl -u user:pass https://api.example/v1").unwrap();
        let http = spec.http.as_ref().unwrap();
        assert_eq!(http.method, "GET");
        assert_eq!(http.url, "https://api.example/v1");

        let spec = import_curl("curl --max-time 5 https://api.example/v1").unwrap();
        assert_eq!(spec.http.as_ref().unwrap().url, "https://api.example/v1");

        // Unknown value-taking flag before the URL must not hijack the URL.
        let spec = import_curl(
            "curl --future-option customval -d 'a=1' --data 'b=2' https://api.example/submit",
        )
        .unwrap();
        let http = spec.http.as_ref().unwrap();
        assert_eq!(http.method, "POST");
        assert_eq!(http.url, "https://api.example/submit");
        assert_eq!(http.body.as_deref(), Some("a=1&b=2"));

        let spec = import_curl(
            "curl -A 'Radome Agent' -b 'session=abc' -e https://ref.example -m 10 \
             --connect-timeout 3 --retry 2 --retry-delay 1 -x http://proxy.example:8080 \
             -U proxy:user --cacert /tmp/ca.pem --capath /tmp/caps --cert /tmp/cert.pem \
             --key /tmp/key.pem --resolve api.example:443:127.0.0.1 --interface lo \
             -o /tmp/out.txt -w '%{http_code}' -F 'file=@/tmp/a.txt' -T /tmp/up.txt \
             --max-time=5 https://api.example/v1",
        )
        .unwrap();
        let http = spec.http.as_ref().unwrap();
        assert_eq!(http.method, "GET");
        assert_eq!(http.url, "https://api.example/v1");
    }

    #[test]
    fn curl_snippet_escapes_all_segments_and_masks_headers_and_query_params() {
        let mut spec = RequestSpec::new_http(
            "Quote & mask test",
            "PO'ST",
            "https://example.test/o'neil?q=a'b&api_key=secret123&token=tok456&access_token=acc789&secret=sec000&key=k999#frag",
        );
        if let Some(http) = spec.http.as_mut() {
            http.headers.push(HeaderItem {
                name: "X-Quote".to_owned(),
                value: "it's quoted".to_owned(),
                enabled: true,
            });
            http.headers.push(HeaderItem {
                name: "Set-Cookie".to_owned(),
                value: "sid=topsecret".to_owned(),
                enabled: true,
            });
            http.headers.push(HeaderItem {
                name: "X-Auth-Token".to_owned(),
                value: "auth-tok-secret".to_owned(),
                enabled: true,
            });
            http.headers.push(HeaderItem {
                name: "X-Amz-Security-Token".to_owned(),
                value: "aws-sts-secret".to_owned(),
                enabled: true,
            });
            http.body = Some("body'payload".to_owned());
        }

        let masked = generate_snippet(&spec, SnippetLanguage::Curl, true).unwrap();
        assert!(masked.contains("-X 'PO'\\''ST'"));
        assert!(masked.contains("-H 'X-Quote: it'\\''s quoted'"));
        assert!(masked.contains("--data-raw 'body'\\''payload'"));
        assert!(!masked.contains("secret123"));
        assert!(!masked.contains("tok456"));
        assert!(!masked.contains("acc789"));
        assert!(!masked.contains("sec000"));
        assert!(!masked.contains("k999"));
        assert!(!masked.contains("topsecret"));
        assert!(!masked.contains("auth-tok-secret"));
        assert!(!masked.contains("aws-sts-secret"));
        assert!(masked.contains("api_key=<REDACTED:API_KEY>"));
        assert!(masked.contains("token=<REDACTED:TOKEN>"));
        assert!(masked.contains("access_token=<REDACTED:ACCESS_TOKEN>"));
        assert!(masked.contains("secret=<REDACTED:SECRET>"));
        assert!(masked.contains("key=<REDACTED:KEY>"));
        assert!(masked.contains("#frag"));
        assert!(masked.contains("<REDACTED:SET-COOKIE>"));
        assert!(masked.contains("<REDACTED:X-AUTH-TOKEN>"));
        assert!(masked.contains("<REDACTED:X-AMZ-SECURITY-TOKEN>"));
    }

    #[test]
    fn insomnia_v5_import_reads_nested_yaml_collection() {
        let yaml = r#"
type: collection.insomnia.rest/5.0
name: Demo Workspace
collection:
  - name: Users
    children:
      - name: List Users
        url: https://api.example/v1/users
        method: GET
        headers:
          - name: Accept
            value: application/json
      - name: Create User
        url: https://api.example/v1/users
        method: POST
        headers:
          - name: Content-Type
            value: application/json
          - name: X-Disabled
            value: skip
            disabled: true
        body:
          mimeType: application/json
          text: '{"name":"ada"}'
"#;

        let imported = import_insomnia_v5(yaml).unwrap();
        assert_eq!(imported.len(), 2);
        assert_eq!(imported[0].name, "List Users");
        assert_eq!(imported[1].name, "Create User");
        let http = imported[1].http.as_ref().unwrap();
        assert_eq!(http.method, "POST");
        assert_eq!(http.body.as_deref(), Some(r#"{"name":"ada"}"#));
        assert_eq!(http.headers.len(), 2);
        assert!(http.headers[0].enabled);
        assert!(!http.headers[1].enabled);
    }

    #[test]
    fn bruno_import_parses_meta_method_headers_and_json_body() {
        let bru = r#"
meta {
  name: Create Order
  type: http
  seq: 1
}

post {
  url: https://api.example/v1/orders
  body: json
  auth: none
}

headers {
  Content-Type: application/json
  X-Client: radome
  ~X-Debug: disabled-header
}

body:json {
  {
    "item": "widget",
    "meta": {
      "qty": 3
    }
  }
}
"#;

        let spec = import_bruno(bru).unwrap();
        assert_eq!(spec.name, "Create Order");
        let http = spec.http.as_ref().unwrap();
        assert_eq!(http.method, "POST");
        assert_eq!(http.url, "https://api.example/v1/orders");
        assert_eq!(http.headers.len(), 3);
        assert!(http.headers[0].enabled);
        assert!(!http.headers[2].enabled);
        let parsed_body: serde_json::Value =
            serde_json::from_str(http.body.as_deref().unwrap()).unwrap();
        assert_eq!(parsed_body["item"], "widget");
        assert_eq!(parsed_body["meta"]["qty"], 3);
    }

    #[test]
    fn bruno_dedent_handles_multibyte_unicode_whitespace_without_panic() {
        // Contains a whitespace-only line with U+3000 ideographic space where byte offset 4
        // would land mid-character if sliced naively.
        let bru = "meta {\n  name: Unicode WS\n}\n\npost {\n  url: https://api.example/v1/u\n}\n\nbody:json {\n    {\n  \u{3000}  \n      \"ok\": true\n    }\n}\n";
        let spec = import_bruno(bru).unwrap();
        let body = spec.http.as_ref().unwrap().body.as_deref().unwrap();
        let parsed: serde_json::Value = serde_json::from_str(body).unwrap();
        assert_eq!(parsed["ok"], true);
    }

    #[test]
    fn har_12_import_extracts_entries_and_skips_pseudo_headers() {
        let har = r#"{
          "log": {
            "version": "1.2",
            "entries": [
              {
                "request": {
                  "method": "POST",
                  "url": "https://api.example/v1/events",
                  "headers": [
                    { "name": ":authority", "value": "api.example" },
                    { "name": ":method", "value": "POST" },
                    { "name": "Content-Type", "value": "application/json" }
                  ],
                  "postData": {
                    "mimeType": "application/json",
                    "text": "{\"event\":\"signup\"}"
                  }
                }
              }
            ]
          }
        }"#;

        let imported = import_har_12(har).unwrap();
        assert_eq!(imported.len(), 1);
        let http = imported[0].http.as_ref().unwrap();
        assert_eq!(http.method, "POST");
        assert_eq!(http.url, "https://api.example/v1/events");
        assert_eq!(http.headers.len(), 1);
        assert_eq!(http.headers[0].name, "Content-Type");
        assert_eq!(http.body.as_deref(), Some(r#"{"event":"signup"}"#));
    }

    #[test]
    fn openapi3_import_extracts_operations() {
        let spec = r#"
openapi: "3.1.0"
info:
  title: Demo
  version: "1.0.0"
servers:
  - url: "{{ env.BASE_URL }}"
paths:
  /v1/users:
    get:
      summary: List Users
    post:
      summary: Create User
"#;
        let imported = import_openapi3(spec).unwrap();
        assert_eq!(imported.len(), 2);
    }

    #[test]
    fn curl_import_supports_head_get_mode_and_attached_short_flag_values() {
        let spec = import_curl("curl -I https://api.example/v1/health").unwrap();
        assert_eq!(spec.http.as_ref().unwrap().method, "HEAD");

        let spec = import_curl("curl --head https://api.example/v1/health").unwrap();
        assert_eq!(spec.http.as_ref().unwrap().method, "HEAD");

        let spec = import_curl(
            "curl -XPOST -H'X-A: b' -H 'Content-Type: application/json' --data-raw '{\"ok\":true}' https://api.example/v1/items",
        )
        .unwrap();
        let http = spec.http.as_ref().unwrap();
        assert_eq!(http.method, "POST");
        assert_eq!(http.url, "https://api.example/v1/items");
        assert_eq!(http.body.as_deref(), Some("{\"ok\":true}"));
        assert_eq!(http.headers.len(), 2);
        assert_eq!(http.headers[0].name, "X-A");
        assert_eq!(http.headers[0].value, "b");
        assert_eq!(http.headers[1].name, "Content-Type");

        let spec = import_curl(
            "curl -G -d 'q=radome' -d 'limit=10' https://api.example/v1/search?x=0#frag",
        )
        .unwrap();
        let http = spec.http.as_ref().unwrap();
        assert_eq!(http.method, "GET");
        assert_eq!(
            http.url,
            "https://api.example/v1/search?x=0&q=radome&limit=10#frag"
        );
        assert_eq!(http.body, None);
    }

    #[test]
    fn bruno_import_allows_unbalanced_braces_in_body_blocks() {
        let bru = "meta {\n  name: Text Payload\n}\n\npost {\n  url: https://api.example/v1/text\n}\n\nbody:text {\n  hello { world\n}\n";
        let spec = import_bruno(bru).unwrap();
        assert_eq!(spec.name, "Text Payload");
        let http = spec.http.as_ref().unwrap();
        assert_eq!(http.method, "POST");
        assert_eq!(http.url, "https://api.example/v1/text");
        assert_eq!(http.body.as_deref(), Some("hello { world"));
    }

    #[test]
    fn bruno_query_params_merge_with_existing_query_and_fragment() {
        let bru = "post {\n  url: https://api.example/v1/items?limit=10#section\n}\n\nquery {\n  offset: 20\n  q: a b&c=d\n  ~disabled: skip\n}\n";
        let spec = import_bruno(bru).unwrap();
        let http = spec.http.as_ref().unwrap();
        assert_eq!(
            http.url,
            "https://api.example/v1/items?limit=10&offset=20&q=a%20b%26c%3Dd#section"
        );

        let bru =
            "get {\n  url: https://api.example/v1/search\n}\n\nquery {\n  term: radome client\n}\n";
        let spec = import_bruno(bru).unwrap();
        assert_eq!(
            spec.http.as_ref().unwrap().url,
            "https://api.example/v1/search?term=radome%20client"
        );
    }

    #[test]
    fn snippet_masks_extended_and_normalized_secret_keys() {
        let mut spec = RequestSpec::new_http(
            "Masking test",
            "GET",
            "https://example.test/v1/items?refresh_token=rt_secret_value&id_token=id_secret_value&api%5Fkey=encoded_secret_value&api-key=hyphen_secret_value&keep=visible&page=2#frag",
        );
        if let Some(http) = spec.http.as_mut() {
            http.headers.push(HeaderItem {
                name: "x-api-key".to_owned(),
                value: "header_x_api_key_secret".to_owned(),
                enabled: true,
            });
            http.headers.push(HeaderItem {
                name: "X-Goog-Api-Key".to_owned(),
                value: "header_goog_secret".to_owned(),
                enabled: true,
            });
            http.headers.push(HeaderItem {
                name: "X-Request-Id".to_owned(),
                value: "request-id-visible".to_owned(),
                enabled: true,
            });
        }

        let masked = generate_snippet(&spec, SnippetLanguage::Curl, true).unwrap();
        for secret in [
            "rt_secret_value",
            "id_secret_value",
            "encoded_secret_value",
            "hyphen_secret_value",
            "header_x_api_key_secret",
            "header_goog_secret",
        ] {
            assert!(
                !masked.contains(secret),
                "secret leaked: {secret}\n{masked}"
            );
        }
        assert!(masked.contains("refresh_token=<REDACTED:REFRESH_TOKEN>"));
        assert!(masked.contains("id_token=<REDACTED:ID_TOKEN>"));
        assert!(masked.contains("api%5Fkey=<REDACTED:API%5FKEY>"));
        assert!(masked.contains("api-key=<REDACTED:API-KEY>"));
        assert!(masked.contains("keep=visible"));
        assert!(masked.contains("page=2"));
        assert!(masked.contains("<REDACTED:X-API-KEY>"));
        assert!(masked.contains("<REDACTED:X-GOOG-API-KEY>"));
        assert!(masked.contains("X-Request-Id: request-id-visible"));
        assert!(masked.contains("#frag"));

        let unmasked = generate_snippet(&spec, SnippetLanguage::Curl, false).unwrap();
        assert!(unmasked.contains("rt_secret_value"));
    }

    #[test]
    fn rust_snippet_escapes_untrusted_method_without_line_injection() {
        let spec = RequestSpec::new_http(
            "Injection test",
            "GET;\nstd::process::exit(1);//",
            "https://example.test/v1",
        );
        let snippet = generate_snippet(&spec, SnippetLanguage::RustReqwest, true).unwrap();
        assert!(
            !snippet.lines().any(|line| {
                let trimmed = line.trim_start();
                trimmed.starts_with("STD::PROCESS") || trimmed.starts_with("std::process")
            }),
            "raw injected line found:\n{snippet}"
        );
        assert!(
            snippet.contains("\\nSTD::PROCESS::EXIT(1);//"),
            "escaped method missing:\n{snippet}"
        );
        assert!(snippet.contains("reqwest::Method::from_bytes("));
        assert!(snippet.contains("https://example.test/v1"));
    }

    #[test]
    fn swift_and_kotlin_snippets_mask_secrets_by_default() {
        let mut spec = RequestSpec::new_http(
            "Mobile Call",
            "POST",
            "https://api.example/v1/items?api_key=query_secret_999&page=1",
        );
        if let Some(http) = spec.http.as_mut() {
            http.headers.push(HeaderItem {
                name: "Authorization".to_owned(),
                value: "Bearer top_secret_bearer_123".to_owned(),
                enabled: true,
            });
            http.headers.push(HeaderItem {
                name: "Content-Type".to_owned(),
                value: "application/json".to_owned(),
                enabled: true,
            });
            http.body = Some(r#"{"ok":true}"#.to_owned());
        }

        let swift = generate_snippet(&spec, SnippetLanguage::Swift, true).unwrap();
        assert!(swift.contains("URLSession.shared.data"));
        assert!(swift.contains("request.httpMethod = \"POST\""));
        assert!(!swift.contains("top_secret_bearer_123"));
        assert!(!swift.contains("query_secret_999"));
        assert!(swift.contains("<REDACTED:AUTHORIZATION>"));

        let kotlin = generate_snippet(&spec, SnippetLanguage::Kotlin, true).unwrap();
        assert!(kotlin.contains("OkHttpClient()"));
        assert!(kotlin.contains("Request.Builder()"));
        assert!(!kotlin.contains("top_secret_bearer_123"));
        assert!(!kotlin.contains("query_secret_999"));
        assert!(kotlin.contains("<REDACTED:AUTHORIZATION>"));
    }

    #[test]
    fn migration_bundle_auto_detects_insomnia_v4_with_folders_envs_and_secrets() {
        let insomnia = r#"{
          "_type": "export",
          "__export_format": 4,
          "resources": [
            { "_id": "wrk_1", "_type": "workspace", "name": "Payments API" },
            { "_id": "fld_1", "_type": "request_group", "parentId": "wrk_1", "name": "Billing" },
            { "_id": "fld_2", "_type": "request_group", "parentId": "fld_1", "name": "Invoices" },
            {
              "_id": "env_1",
              "_type": "environment",
              "parentId": "wrk_1",
              "name": "Production",
              "data": {
                "base_url": "https://pay.example.com",
                "api_token": "live_secret_tok_987654"
              }
            },
            {
              "_id": "req_1",
              "_type": "request",
              "parentId": "fld_2",
              "name": "List Invoices",
              "method": "GET",
              "url": "{{ _.base_url }}/v1/invoices",
              "authentication": { "type": "bearer", "token": "{{ _.api_token }}" },
              "headers": [{ "name": "Accept", "value": "application/json" }],
              "preRequestScript": "console.log('pre');",
              "afterResponseScript": "radome.test('ok', () => {});"
            }
          ]
        }"#;

        let bundle = parse_migration_bundle(ImportFormat::Auto, insomnia).unwrap();
        assert_eq!(bundle.detected_format, ImportFormat::InsomniaV4);
        assert_eq!(bundle.source_name.as_deref(), Some("Payments API"));
        assert_eq!(bundle.environments.len(), 1);
        assert!(bundle.environments[0].is_production);
        assert_eq!(
            bundle.environments[0]
                .variables
                .get("api_token")
                .map(String::as_str),
            Some("$secret:API_TOKEN")
        );
        assert_eq!(bundle.detected_secrets.len(), 1);
        assert_eq!(bundle.detected_secrets[0].key, "API_TOKEN");
        assert!(!format!("{:?}", bundle.detected_secrets[0]).contains("live_secret_tok_987654"));

        assert_eq!(bundle.requests.len(), 1);
        assert_eq!(bundle.requests[0].folder_path, vec!["Billing", "Invoices"]);
        let http = bundle.requests[0].spec.http.as_ref().unwrap();
        assert_eq!(http.url, "{{ env.base_url }}/v1/invoices");
        let auth_hdr = http
            .headers
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case("authorization"))
            .unwrap();
        assert_eq!(auth_hdr.value, "Bearer {{ secret.API_TOKEN }}");
        assert!(bundle.requests[0].pre_script.is_some());
        assert!(bundle.requests[0].post_script.is_some());
    }

    #[test]
    fn migration_bundle_auto_detects_postman_collection_and_environment() {
        let postman = r#"{
          "info": {
            "name": "Shop API",
            "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"
          },
          "variable": [
            { "key": "baseUrl", "value": "https://shop.example" },
            { "key": "shopKey", "value": "pm_secret_key_xyz", "type": "secret" }
          ],
          "item": [
            {
              "name": "Orders",
              "item": [
                {
                  "name": "Create Order",
                  "event": [
                    { "listen": "test", "script": { "exec": ["pm.test('200', () => {});"] } }
                  ],
                  "request": {
                    "method": "POST",
                    "url": "{{baseUrl}}/orders?req={{$guid}}&ts={{$timestamp}}",
                    "auth": {
                      "type": "apikey",
                      "apikey": [
                        { "key": "key", "value": "X-Shop-Key" },
                        { "key": "value", "value": "{{shopKey}}" },
                        { "key": "in", "value": "header" }
                      ]
                    },
                    "body": {
                      "mode": "urlencoded",
                      "urlencoded": [
                        { "key": "item", "value": "coffee" },
                        { "key": "qty", "value": "2" }
                      ]
                    }
                  }
                }
              ]
            }
          ]
        }"#;

        let bundle = parse_migration_bundle(ImportFormat::Auto, postman).unwrap();
        assert_eq!(bundle.detected_format, ImportFormat::PostmanV21);
        assert_eq!(bundle.requests.len(), 1);
        assert_eq!(bundle.requests[0].folder_path, vec!["Orders"]);
        assert_eq!(bundle.requests[0].body_mode.as_deref(), Some("form"));
        let http = bundle.requests[0].spec.http.as_ref().unwrap();
        assert_eq!(
            http.url,
            "{{ env.baseUrl }}/orders?req={{ uuidv4() }}&ts={{ timestamp() }}"
        );
        assert_eq!(http.body.as_deref(), Some("item=coffee&qty=2"));
        let key_hdr = http
            .headers
            .iter()
            .find(|h| h.name == "X-Shop-Key")
            .unwrap();
        assert_eq!(key_hdr.value, "{{ secret.SHOPKEY }}");
        assert!(bundle.requests[0].post_script.is_some());

        let pm_env = r#"{
          "name": "Staging Env",
          "_postman_variable_scope": "environment",
          "values": [
            { "key": "HOST", "value": "https://stg.example", "enabled": true },
            { "key": "API_SECRET", "value": "stg_top_secret", "type": "secret", "enabled": true }
          ]
        }"#;
        let env_bundle = parse_migration_bundle(ImportFormat::Auto, pm_env).unwrap();
        assert_eq!(env_bundle.detected_format, ImportFormat::PostmanEnvironment);
        assert_eq!(env_bundle.environments.len(), 1);
        assert_eq!(env_bundle.environments[0].name, "staging-env");
        assert_eq!(
            env_bundle.environments[0]
                .variables
                .get("API_SECRET")
                .map(String::as_str),
            Some("$secret:API_SECRET")
        );
        assert_eq!(env_bundle.detected_secrets.len(), 1);
    }

    #[test]
    fn migrated_basic_auth_header_evaluates_single_pass_to_exact_base64() {
        let insomnia = r#"{
          "_type": "export",
          "__export_format": 4,
          "resources": [
            {
              "_id": "req_basic",
              "_type": "request",
              "name": "Verify Basic Auth",
              "method": "GET",
              "url": "http://sandbox:4020/auth/basic",
              "authentication": {
                "type": "basic",
                "username": "demo",
                "password": "secret"
              }
            }
          ]
        }"#;
        let bundle = parse_migration_bundle(ImportFormat::Auto, insomnia).unwrap();
        assert_eq!(bundle.detected_secrets.len(), 1);
        let secret = &bundle.detected_secrets[0];
        let auth_hdr = bundle.requests[0]
            .spec
            .http
            .as_ref()
            .unwrap()
            .headers
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case("authorization"))
            .unwrap();
        assert!(auth_hdr.value.contains("concat("));

        // Single-pass TemplateContext evaluation MUST yield `Basic ZGVtbzpzZWNyZXQ=` (`demo:secret`).
        let ctx = radome_core::TemplateContext::new()
            .with_secret(secret.key.clone(), secret.value.clone());
        let rendered = ctx.render(&auth_hdr.value).unwrap();
        assert_eq!(rendered.as_str(), "Basic ZGVtbzpzZWNyZXQ=");

        // And preview masking MUST NOT leak the base64-encoded secret!
        let preview = ctx.render_preview_masked(&auth_hdr.value);
        assert!(!preview.masked.contains("ZGVtbzpzZWNyZXQ="));
        assert!(!preview.resolved.contains("ZGVtbzpzZWNyZXQ="));
        assert_eq!(preview.masked, "Basic ••••");
    }
}
