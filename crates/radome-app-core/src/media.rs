//! Media MIME detection, bounded base64 decoding, and raw payload Content-Type hardening.

use std::path::Path;

use crate::{MAX_REQUEST_BODY_BYTES, PAYLOAD_SECURITY_HEADERS};

/// Strict sandbox CSP header applied to `image/svg+xml` raw payload responses to prevent XSS.
pub const PAYLOAD_SVG_CSP_HEADER: (&str, &str) =
    ("content-security-policy", "default-src 'none'; sandbox");

/// Returns the security headers to attach to a raw payload response for `content_type`.
pub fn payload_security_headers_for_content_type(
    content_type: &str,
) -> Vec<(&'static str, &'static str)> {
    let mut headers: Vec<(&'static str, &'static str)> = PAYLOAD_SECURITY_HEADERS.to_vec();
    let base_ct = content_type.split(';').next().unwrap_or("").trim();
    if base_ct.eq_ignore_ascii_case("image/svg+xml") {
        headers.push(PAYLOAD_SVG_CSP_HEADER);
    }
    headers
}

/// Returns a safe Content-Type for `?raw=1` responses.
///
/// Active HTML/JavaScript types (`text/html`, `application/javascript`, etc.) are downgraded
/// to `application/octet-stream` to prevent XSS. `image/svg+xml` is allowed ONLY when paired
/// with [`PAYLOAD_SVG_CSP_HEADER`] (`Content-Security-Policy: default-src 'none'; sandbox`).
pub fn safe_raw_content_type(headers: &[(String, String)]) -> String {
    let raw_ct = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
        .map(|(_, v)| {
            v.split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase()
        });
    let Some(ct) = raw_ct.as_deref() else {
        return "application/octet-stream".to_owned();
    };
    match ct {
        "image/png"
        | "image/jpeg"
        | "image/jpg"
        | "image/webp"
        | "image/gif"
        | "image/avif"
        | "image/bmp"
        | "image/x-icon"
        | "image/vnd.microsoft.icon"
        | "image/tiff"
        | "image/heic"
        | "image/heif"
        | "image/svg+xml"
        | "application/pdf"
        | "application/json"
        | "application/xml"
        | "text/xml"
        | "text/plain" => ct.to_owned(),
        other if is_safe_audio_or_video_mime(other) => other.to_owned(),
        _ => "application/octet-stream".to_owned(),
    }
}

fn is_safe_audio_or_video_mime(mime: &str) -> bool {
    let Some(subtype) = mime
        .strip_prefix("audio/")
        .or_else(|| mime.strip_prefix("video/"))
    else {
        return false;
    };
    !subtype.is_empty()
        && subtype.len() <= 64
        && subtype
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'+' | b'_'))
}

/// Auto-detects MIME type from magic bytes first, then filename extension.
pub fn detect_mime_type(file_name: Option<&str>, bytes: &[u8]) -> &'static str {
    if let Some(magic) = detect_mime_from_magic(bytes) {
        return magic;
    }
    if let Some(ext) = file_name
        .and_then(|name| Path::new(name).extension())
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
    {
        return match ext.as_str() {
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "webp" => "image/webp",
            "gif" => "image/gif",
            "avif" => "image/avif",
            "bmp" => "image/bmp",
            "ico" => "image/vnd.microsoft.icon",
            "tif" | "tiff" => "image/tiff",
            "heic" => "image/heic",
            "heif" => "image/heif",
            "svg" => "image/svg+xml",
            "pdf" => "application/pdf",
            "xml" => "application/xml",
            "json" => "application/json",
            "txt" => "text/plain; charset=utf-8",
            _ => "application/octet-stream",
        };
    }
    "application/octet-stream"
}

fn detect_mime_from_magic(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 8 && bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("image/png");
    }
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return Some("image/jpeg");
    }
    if bytes.len() >= 6 && (bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
        return Some("image/gif");
    }
    if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    if bytes.len() >= 2 && bytes.starts_with(b"BM") {
        return Some("image/bmp");
    }
    if bytes.len() >= 4 && bytes.starts_with(b"\x00\x00\x01\x00") {
        return Some("image/vnd.microsoft.icon");
    }
    if bytes.len() >= 4 && (bytes.starts_with(b"II*\x00") || bytes.starts_with(b"MM\x00*")) {
        return Some("image/tiff");
    }
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        let brand = &bytes[8..12];
        if brand == b"avif" || brand == b"avis" {
            return Some("image/avif");
        }
        if matches!(brand, b"heic" | b"heix" | b"hevc" | b"hevx") {
            return Some("image/heic");
        }
        if matches!(brand, b"mif1" | b"msf1" | b"heif") {
            return Some("image/heif");
        }
    }
    if bytes.len() >= 5 && bytes.starts_with(b"%PDF-") {
        return Some("application/pdf");
    }
    let sample = &bytes[..bytes.len().min(512)];
    let text = String::from_utf8_lossy(sample);
    let trimmed = text.trim_start();
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("<svg") || (lower.starts_with("<?xml") && lower.contains("<svg")) {
        return Some("image/svg+xml");
    }
    if lower.starts_with("<?xml") {
        return Some("application/xml");
    }
    None
}

/// Decodes standard or URL-safe Base64 (with optional `data:...;base64,` prefix) while
/// strictly bounding the output size to `max_bytes` (default capped by [`MAX_REQUEST_BODY_BYTES`]).
pub fn decode_base64_bounded(input: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
    let cap = max_bytes.min(MAX_REQUEST_BODY_BYTES);
    let trimmed = input.trim();
    let payload = if let Some(rest) = trimmed.strip_prefix("data:") {
        rest.split_once(";base64,").map_or(trimmed, |(_, b64)| b64)
    } else {
        trimmed
    };

    let mut clean: Vec<u8> = Vec::with_capacity(payload.len().min((cap / 3).saturating_mul(4) + 8));
    for &b in payload.as_bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        clean.push(b);
        // Quick upper-bound check before decoding huge inputs.
        let est_decoded = (clean.len() / 4) * 3;
        if est_decoded > cap + 3 {
            return Err(format!(
                "base64 payload exceeds maximum allowed size ({cap} bytes)"
            ));
        }
    }

    if clean.is_empty() {
        return Ok(Vec::new());
    }

    // Pad unpadded base64 if length mod 4 is 2 or 3.
    match clean.len() % 4 {
        0 => {}
        2 => {
            clean.push(b'=');
            clean.push(b'=');
        }
        3 => clean.push(b'='),
        _ => return Err("invalid base64 length".to_owned()),
    }

    let mut out = Vec::with_capacity((clean.len() / 4) * 3);
    for chunk in clean.as_chunks::<4>().0 {
        let a = decode_b64_char(chunk[0])?;
        let b = decode_b64_char(chunk[1])?;
        let pad_c = chunk[2] == b'=';
        let pad_d = chunk[3] == b'=';
        if pad_c && !pad_d {
            return Err("invalid base64 padding".to_owned());
        }
        let c = if pad_c { 0 } else { decode_b64_char(chunk[2])? };
        let d = if pad_d { 0 } else { decode_b64_char(chunk[3])? };

        out.push((a << 2) | (b >> 4));
        if !pad_c {
            out.push((b << 4) | (c >> 2));
        }
        if !pad_d {
            out.push((c << 6) | d);
        }
        if out.len() > cap {
            return Err(format!(
                "base64 payload exceeds maximum allowed size ({cap} bytes)"
            ));
        }
    }

    Ok(out)
}

fn decode_b64_char(ch: u8) -> Result<u8, String> {
    match ch {
        b'A'..=b'Z' => Ok(ch - b'A'),
        b'a'..=b'z' => Ok(ch - b'a' + 26),
        b'0'..=b'9' => Ok(ch - b'0' + 52),
        b'+' | b'-' => Ok(62),
        b'/' | b'_' => Ok(63),
        _ => Err(format!("invalid base64 character `{}`", char::from(ch))),
    }
}
