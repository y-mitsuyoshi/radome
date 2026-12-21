//! Additional deterministic sandbox endpoints for image previews, multipart/binary/XML/form
//! request bodies, Basic/Bearer/Digest authentication, and Cookie Jar verification.

use std::collections::BTreeMap;

use axum::body::{Body, Bytes};
use axum::extract::Path as AxumPath;
use axum::http::header::{
    AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE, COOKIE, SET_COOKIE, WWW_AUTHENTICATE,
};
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::{Value, json};

use crate::crypto_util::{constant_time_eq, sha256_hex};
use crate::media::{detect_binary_format, image_fixture_for_ext};
use crate::{json_response, now_rfc3339};

/// Maximum accepted payload size for `/upload` and `/binary` (16 MiB).
pub const MAX_SANDBOX_UPLOAD_BYTES: usize = 16 * 1024 * 1024;

const BASIC_EXPECTED_TOKEN: &str = "ZGVtbzpzZWNyZXQ="; // demo:secret
const DIGEST_USERNAME: &str = "demo";
const DIGEST_PASSWORD: &str = "secret";
const DIGEST_REALM: &str = "radome-sandbox";
const DIGEST_NONCE: &str = "radome-sandbox-nonce-01";
const DIGEST_CHALLENGE_HEADER: &str = r#"Digest realm="radome-sandbox", qop="auth", algorithm=SHA-256, nonce="radome-sandbox-nonce-01""#;

/// `GET /image/{ext}` — returns a valid deterministic image fixture with exact `Content-Type`.
pub(crate) async fn image_handler(AxumPath(ext): AxumPath<String>) -> Response {
    let Some(fixture) = image_fixture_for_ext(&ext) else {
        return json_response(
            StatusCode::NOT_FOUND,
            &json!({
                "ok": false,
                "error": format!("unsupported image extension: {ext}"),
                "supported": ["png", "jpg", "jpeg", "webp", "gif", "avif", "bmp", "ico", "svg", "tiff", "heic"],
            }),
        );
    };

    Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, fixture.content_type)
        .header(CACHE_CONTROL, "no-store")
        .header("x-sandbox-format", fixture.format)
        .body(Body::from(fixture.bytes))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

#[derive(Debug, Serialize)]
struct UploadedPartSummary {
    name: String,
    filename: Option<String>,
    content_type: String,
    size_bytes: usize,
    sha256: String,
    detected_format: &'static str,
    preview_text: Option<String>,
}

/// `POST /upload` — parses `multipart/form-data` without external crates and summarizes parts.
pub(crate) async fn upload_handler(headers: HeaderMap, body: Bytes) -> Response {
    if body.len() > MAX_SANDBOX_UPLOAD_BYTES {
        return json_response(
            StatusCode::PAYLOAD_TOO_LARGE,
            &json!({
                "ok": false,
                "error": format!("upload exceeds {} byte limit", MAX_SANDBOX_UPLOAD_BYTES),
            }),
        );
    }

    let content_type = headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let Some(boundary) = extract_multipart_boundary(content_type) else {
        return json_response(
            StatusCode::BAD_REQUEST,
            &json!({
                "ok": false,
                "error": "expected Content-Type: multipart/form-data; boundary=...",
                "received_content_type": content_type,
            }),
        );
    };

    let Ok(parts) = parse_multipart_body(&body, &boundary) else {
        return json_response(
            StatusCode::BAD_REQUEST,
            &json!({
                "ok": false,
                "error": "malformed multipart/form-data payload",
            }),
        );
    };

    json_response(
        StatusCode::OK,
        &json!({
            "ok": true,
            "service": "radome-sandbox",
            "boundary": boundary,
            "part_count": parts.len(),
            "parts": parts,
            "total_bytes": body.len(),
            "timestamp": now_rfc3339(),
        }),
    )
}

/// `POST /binary` — inspects raw binary bodies up to 16 MiB and echoes native-app headers.
pub(crate) async fn binary_handler(headers: HeaderMap, body: Bytes) -> Response {
    if body.len() > MAX_SANDBOX_UPLOAD_BYTES {
        return json_response(
            StatusCode::PAYLOAD_TOO_LARGE,
            &json!({
                "ok": false,
                "error": format!("binary payload exceeds {} byte limit", MAX_SANDBOX_UPLOAD_BYTES),
            }),
        );
    }

    let mut header_map = BTreeMap::new();
    for (name, value) in &headers {
        header_map.insert(
            name.as_str().to_ascii_lowercase(),
            value.to_str().unwrap_or("<non-utf8>").to_owned(),
        );
    }

    let content_type = header_map
        .get("content-type")
        .cloned()
        .unwrap_or_else(|| "application/octet-stream".to_owned());
    let detected_format = detect_binary_format(&body);
    let sha256 = sha256_hex(&body);

    let native_headers = json!({
        "user-agent": header_map.get("user-agent").cloned(),
        "x-device-id": header_map.get("x-device-id").cloned(),
        "x-app-version": header_map.get("x-app-version").cloned(),
        "x-platform": header_map.get("x-platform").cloned(),
        "accept": header_map.get("accept").cloned(),
    });

    json_response(
        StatusCode::OK,
        &json!({
            "ok": true,
            "service": "radome-sandbox",
            "content_type": content_type,
            "size_bytes": body.len(),
            "sha256": sha256,
            "detected_format": detected_format,
            "native_headers": native_headers,
            "headers": header_map,
            "timestamp": now_rfc3339(),
        }),
    )
}

/// `POST /xml` — echoes an XML/SOAP payload inside a well-formed `application/xml` envelope.
pub(crate) async fn xml_handler(body: Bytes) -> Response {
    let raw_text = String::from_utf8_lossy(&body);
    let escaped = escape_xml(&raw_text);
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<response><status>ok</status><receivedBytes>{}</receivedBytes><echo>{escaped}</echo></response>\n",
        body.len()
    );

    Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, "application/xml; charset=utf-8")
        .body(Body::from(xml))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// `POST /form` — parses an `application/x-www-form-urlencoded` body into JSON fields.
pub(crate) async fn form_handler(headers: HeaderMap, body: Bytes) -> Response {
    let content_type = headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_owned();

    let entries = parse_form_urlencoded(&body);
    let mut fields = BTreeMap::new();
    for (k, v) in &entries {
        fields.insert(k.clone(), Value::String(v.clone()));
    }

    json_response(
        StatusCode::OK,
        &json!({
            "ok": true,
            "service": "radome-sandbox",
            "content_type": content_type,
            "field_count": entries.len(),
            "fields": fields,
            "timestamp": now_rfc3339(),
        }),
    )
}

/// `GET /auth/basic` — verifies HTTP Basic credentials `demo:secret`.
pub(crate) async fn auth_basic_handler(headers: HeaderMap) -> Response {
    let auth = headers
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .trim();

    let authenticated = auth
        .get(..6)
        .filter(|prefix| prefix.eq_ignore_ascii_case("basic "))
        .map(|_| auth[6..].trim())
        .is_some_and(|token| constant_time_eq(token.as_bytes(), BASIC_EXPECTED_TOKEN.as_bytes()));

    if !authenticated {
        return unauthorized_json(
            r#"Basic realm="radome-sandbox""#,
            &json!({
                "ok": false,
                "scheme": "basic",
                "authenticated": false,
                "error": "invalid or missing Basic credentials (expected demo:secret)",
            }),
        );
    }

    json_response(
        StatusCode::OK,
        &json!({
            "ok": true,
            "scheme": "basic",
            "authenticated": true,
            "username": "demo",
            "timestamp": now_rfc3339(),
        }),
    )
}

/// `GET /auth/bearer` — requires any non-empty Bearer token and returns only a masked prefix.
pub(crate) async fn auth_bearer_handler(headers: HeaderMap) -> Response {
    let auth = headers
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .trim();

    let token = auth
        .get(..7)
        .filter(|prefix| prefix.eq_ignore_ascii_case("bearer "))
        .map(|_| auth[7..].trim())
        .filter(|t| !t.is_empty());

    let Some(tok) = token else {
        return unauthorized_json(
            r#"Bearer realm="radome-sandbox""#,
            &json!({
                "ok": false,
                "scheme": "bearer",
                "authenticated": false,
                "error": "missing or empty Bearer token",
            }),
        );
    };

    let masked_prefix = mask_token_prefix(tok);
    json_response(
        StatusCode::OK,
        &json!({
            "ok": true,
            "scheme": "bearer",
            "authenticated": true,
            "token_prefix": masked_prefix,
            "token_length": tok.len(),
            "timestamp": now_rfc3339(),
        }),
    )
}

/// `GET /auth/digest` — RFC 7616 SHA-256 Digest challenge and verification for `demo:secret`.
pub(crate) async fn auth_digest_handler(method: Method, uri: Uri, headers: HeaderMap) -> Response {
    let Some(auth) = headers
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
    else {
        return unauthorized_json(
            DIGEST_CHALLENGE_HEADER,
            &json!({
                "ok": false,
                "scheme": "digest",
                "authenticated": false,
                "error": "digest authentication required",
            }),
        );
    };

    let Some(rest) = auth
        .get(..7)
        .filter(|prefix| prefix.eq_ignore_ascii_case("digest "))
        .map(|_| auth[7..].trim())
    else {
        return unauthorized_json(
            DIGEST_CHALLENGE_HEADER,
            &json!({
                "ok": false,
                "scheme": "digest",
                "authenticated": false,
                "error": "expected Authorization: Digest ...",
            }),
        );
    };

    match verify_digest_authorization(rest, method.as_str(), &uri) {
        Ok(algorithm) => json_response(
            StatusCode::OK,
            &json!({
                "ok": true,
                "scheme": "digest",
                "authenticated": true,
                "username": DIGEST_USERNAME,
                "realm": DIGEST_REALM,
                "algorithm": algorithm,
                "timestamp": now_rfc3339(),
            }),
        ),
        Err(reason) => unauthorized_json(
            DIGEST_CHALLENGE_HEADER,
            &json!({
                "ok": false,
                "scheme": "digest",
                "authenticated": false,
                "error": reason,
            }),
        ),
    }
}

/// `GET /cookies/set` — sets a deterministic `HttpOnly` session cookie.
pub(crate) async fn cookies_set_handler() -> Response {
    let body = serde_json::to_vec(&json!({
        "ok": true,
        "service": "radome-sandbox",
        "cookie_set": "radome_sid=demo_session_42",
        "attributes": {
            "path": "/",
            "http_only": true,
        },
        "timestamp": now_rfc3339(),
    }))
    .unwrap_or_else(|_| b"{}".to_vec());

    Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, "application/json; charset=utf-8")
        .header(SET_COOKIE, "radome_sid=demo_session_42; Path=/; HttpOnly")
        .body(Body::from(body))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// `GET /cookies/echo` — echoes the incoming `Cookie` header and parsed key-value pairs.
pub(crate) async fn cookies_echo_handler(headers: HeaderMap) -> Response {
    let raw_cookie = headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .collect::<Vec<_>>()
        .join("; ");

    let mut cookies = BTreeMap::new();
    for pair in raw_cookie.split(';') {
        let trimmed = pair.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            cookies.insert(k.trim().to_owned(), v.trim().to_owned());
        } else {
            cookies.insert(trimmed.to_owned(), String::new());
        }
    }

    let has_radome_sid = cookies
        .get("radome_sid")
        .is_some_and(|val| val == "demo_session_42");

    json_response(
        StatusCode::OK,
        &json!({
            "ok": true,
            "service": "radome-sandbox",
            "cookie_header": raw_cookie,
            "cookies": cookies,
            "has_radome_sid": has_radome_sid,
            "timestamp": now_rfc3339(),
        }),
    )
}

fn unauthorized_json(www_authenticate: &str, value: &Value) -> Response {
    let body = serde_json::to_vec(value).unwrap_or_else(|_| b"{}".to_vec());
    Response::builder()
        .status(StatusCode::UNAUTHORIZED)
        .header(CONTENT_TYPE, "application/json; charset=utf-8")
        .header(WWW_AUTHENTICATE, www_authenticate)
        .body(Body::from(body))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

fn mask_token_prefix(token: &str) -> String {
    let char_count = token.chars().count();
    if char_count <= 6 {
        return "***".to_owned();
    }
    let prefix: String = token.chars().take(4).collect();
    format!("{prefix}...")
}

fn escape_xml(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

fn extract_multipart_boundary(content_type: &str) -> Option<String> {
    let mut parts = content_type.split(';');
    let media_type = parts.next()?.trim();
    if !media_type.eq_ignore_ascii_case("multipart/form-data") {
        return None;
    }
    for param in parts {
        let trimmed = param.trim();
        let Some((k, v)) = trimmed.split_once('=') else {
            continue;
        };
        if k.trim().eq_ignore_ascii_case("boundary") {
            let unquoted = v.trim().trim_matches('"');
            if !unquoted.is_empty() {
                return Some(unquoted.to_owned());
            }
        }
    }
    None
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn parse_multipart_body(body: &[u8], boundary: &str) -> Result<Vec<UploadedPartSummary>, ()> {
    let delimiter = format!("--{boundary}");
    let delim_bytes = delimiter.as_bytes();

    let first_pos = find_subslice(body, delim_bytes).ok_or(())?;
    let mut cursor = first_pos + delim_bytes.len();
    let mut parts = Vec::new();

    loop {
        if cursor + 2 <= body.len() && &body[cursor..cursor + 2] == b"--" {
            break;
        }
        if cursor + 2 <= body.len() && &body[cursor..cursor + 2] == b"\r\n" {
            cursor += 2;
        } else if cursor < body.len() && body[cursor] == b'\n' {
            cursor += 1;
        } else {
            return Err(());
        }

        let remaining = &body[cursor..];
        let next_rel = find_subslice(remaining, delim_bytes).ok_or(())?;
        let mut raw_part = &remaining[..next_rel];
        cursor += next_rel + delim_bytes.len();

        // RFC 2046 §5.1.1: the single CRLF (or LF) immediately before `--boundary` belongs to the delimiter.
        if raw_part.ends_with(b"\r\n") {
            raw_part = &raw_part[..raw_part.len() - 2];
        } else if raw_part.ends_with(b"\n") {
            raw_part = &raw_part[..raw_part.len() - 1];
        }

        let (header_bytes, part_body) = if let Some(sep) = find_subslice(raw_part, b"\r\n\r\n") {
            (&raw_part[..sep], &raw_part[sep + 4..])
        } else if let Some(sep) = find_subslice(raw_part, b"\n\n") {
            (&raw_part[..sep], &raw_part[sep + 2..])
        } else {
            return Err(());
        };

        let header_str = String::from_utf8_lossy(header_bytes);
        let mut name = String::new();
        let mut filename: Option<String> = None;
        let mut explicit_content_type: Option<String> = None;

        for line in header_str.lines() {
            let Some((hname, hval)) = line.split_once(':') else {
                continue;
            };
            let hname_lower = hname.trim().to_ascii_lowercase();
            let hval_trimmed = hval.trim();
            if hname_lower == "content-disposition" {
                for seg in hval_trimmed.split(';').skip(1) {
                    if let Some((pk, pv)) = seg.trim().split_once('=') {
                        let key = pk.trim().to_ascii_lowercase();
                        let val = unquote_header_value(pv.trim());
                        if key == "name" {
                            name = val;
                        } else if key == "filename" {
                            filename = Some(val);
                        }
                    }
                }
            } else if hname_lower == "content-type" {
                explicit_content_type = Some(hval_trimmed.to_owned());
            }
        }

        let content_type = explicit_content_type.unwrap_or_else(|| {
            if filename.is_some() {
                "application/octet-stream".to_owned()
            } else {
                "text/plain".to_owned()
            }
        });

        let is_text_like = filename.is_none()
            || content_type.starts_with("text/")
            || content_type.starts_with("application/json")
            || content_type.starts_with("application/xml")
            || content_type.starts_with("image/svg+xml");

        let preview_text = if is_text_like {
            std::str::from_utf8(part_body)
                .ok()
                .map(|s| s.chars().take(512).collect::<String>())
        } else {
            None
        };

        parts.push(UploadedPartSummary {
            name,
            filename,
            content_type,
            size_bytes: part_body.len(),
            sha256: sha256_hex(part_body),
            detected_format: detect_binary_format(part_body),
            preview_text,
        });
    }

    Ok(parts)
}

fn unquote_header_value(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        let inner = &trimmed[1..trimmed.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                if let Some(escaped) = chars.next() {
                    out.push(escaped);
                }
            } else {
                out.push(ch);
            }
        }
        out
    } else {
        trimmed.to_owned()
    }
}

fn parse_form_urlencoded(body: &[u8]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for pair in body.split(|&b| b == b'&') {
        if pair.is_empty() {
            continue;
        }
        let (raw_k, raw_v) = match pair.iter().position(|&b| b == b'=') {
            Some(pos) => (&pair[..pos], &pair[pos + 1..]),
            None => (pair, &[][..]),
        };
        out.push((percent_decode_form(raw_k), percent_decode_form(raw_v)));
    }
    out
}

fn percent_decode_form(input: &[u8]) -> String {
    let mut bytes = Vec::with_capacity(input.len());
    let mut idx = 0;
    while idx < input.len() {
        match input[idx] {
            b'+' => {
                bytes.push(b' ');
                idx += 1;
            }
            b'%' if idx + 2 < input.len() => {
                if let (Some(hi), Some(lo)) = (
                    from_hex_nibble(input[idx + 1]),
                    from_hex_nibble(input[idx + 2]),
                ) {
                    bytes.push((hi << 4) | lo);
                    idx += 3;
                } else {
                    bytes.push(b'%');
                    idx += 1;
                }
            }
            other => {
                bytes.push(other);
                idx += 1;
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

const fn from_hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn verify_digest_authorization(
    params_raw: &str,
    method: &str,
    request_uri: &Uri,
) -> Result<String, &'static str> {
    let params = parse_digest_params(params_raw).ok_or("malformed Digest parameters")?;
    let get = |key: &str| -> Option<&str> {
        params
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.as_str())
    };

    let username = get("username").ok_or("missing username")?;
    let realm = get("realm").ok_or("missing realm")?;
    let nonce = get("nonce").ok_or("missing nonce")?;
    let digest_uri = get("uri").ok_or("missing uri")?;
    let response = get("response").ok_or("missing response")?;
    let algorithm = get("algorithm").unwrap_or("SHA-256");

    if username != DIGEST_USERNAME || realm != DIGEST_REALM || nonce != DIGEST_NONCE {
        return Err("invalid digest username, realm, or nonce");
    }

    let req_path = request_uri.path();
    let req_path_and_query = request_uri
        .path_and_query()
        .map_or(req_path, axum::http::uri::PathAndQuery::as_str);
    if digest_uri != req_path && digest_uri != req_path_and_query {
        return Err("digest uri mismatch");
    }

    let alg_upper = algorithm.to_ascii_uppercase();
    let is_sess = match alg_upper.as_str() {
        "SHA-256" => false,
        "SHA-256-SESS" => true,
        _ => return Err("unsupported digest algorithm (expected SHA-256)"),
    };

    let mut ha1 =
        sha256_hex(format!("{DIGEST_USERNAME}:{DIGEST_REALM}:{DIGEST_PASSWORD}").as_bytes());
    let cnonce = get("cnonce");
    if is_sess {
        let Some(cn) = cnonce.filter(|c| !c.is_empty()) else {
            return Err("missing cnonce for SHA-256-sess");
        };
        ha1 = sha256_hex(format!("{ha1}:{nonce}:{cn}").as_bytes());
    }

    let ha2 = sha256_hex(format!("{}:{digest_uri}", method.to_ascii_uppercase()).as_bytes());

    let expected = if let Some(qop) = get("qop") {
        if !qop.eq_ignore_ascii_case("auth") {
            return Err("unsupported qop (expected auth)");
        }
        let nc = get("nc").filter(|s| !s.is_empty()).ok_or("missing nc")?;
        let cn = cnonce.filter(|s| !s.is_empty()).ok_or("missing cnonce")?;
        sha256_hex(format!("{ha1}:{nonce}:{nc}:{cn}:auth:{ha2}").as_bytes())
    } else {
        sha256_hex(format!("{ha1}:{nonce}:{ha2}").as_bytes())
    };

    let provided_lower = response.to_ascii_lowercase();
    if !constant_time_eq(expected.as_bytes(), provided_lower.as_bytes()) {
        return Err("invalid digest response hash");
    }

    Ok(algorithm.to_owned())
}

fn parse_digest_params(input: &str) -> Option<Vec<(String, String)>> {
    let mut out = Vec::new();
    let mut chars = input.chars().peekable();

    while chars.peek().is_some() {
        while matches!(chars.peek(), Some(c) if c.is_ascii_whitespace() || *c == ',') {
            chars.next();
        }
        if chars.peek().is_none() {
            break;
        }

        let mut key = String::new();
        let mut found_eq = false;
        while let Some(&ch) = chars.peek() {
            if ch == '=' {
                chars.next();
                found_eq = true;
                break;
            }
            if ch == ',' {
                break;
            }
            key.push(ch);
            chars.next();
        }
        if !found_eq {
            return None;
        }

        while matches!(chars.peek(), Some(c) if c.is_ascii_whitespace()) {
            chars.next();
        }

        let value = if chars.peek() == Some(&'"') {
            chars.next();
            let mut val = String::new();
            let mut closed = false;
            while let Some(ch) = chars.next() {
                if ch == '\\' {
                    if let Some(escaped) = chars.next() {
                        val.push(escaped);
                    }
                } else if ch == '"' {
                    closed = true;
                    break;
                } else {
                    val.push(ch);
                }
            }
            if !closed {
                return None;
            }
            val
        } else {
            let mut val = String::new();
            while let Some(&ch) = chars.peek() {
                if ch == ',' {
                    break;
                }
                val.push(ch);
                chars.next();
            }
            val.trim().to_owned()
        };

        out.push((key.trim().to_ascii_lowercase(), value));
    }

    Some(out)
}
