//! Additional M2 authentication schemes:
//! - HTTP Digest Auth (RFC 7616 SHA-256 challenge parser + Authorization header builder)
//! - Hawk Auth (HMAC-SHA256 MAC header generator + payload hash)
//! - API Key injection helper (Header / Query / Cookie)
//! - GCP Service Account JWT claim/assertion builder + OAuth 2.0 JWT bearer exchange

use std::fmt::Write as _;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD as B64, URL_SAFE_NO_PAD as B64_URL};
use radome_crypto::SecretString;
use rand::RngCore as _;
use rand::rngs::OsRng;
use time::{Duration, OffsetDateTime};
use url::Url;
use zeroize::Zeroizing;

use crate::oauth2::{OAuth2TokenSet, post_token_form};
use crate::{ApiKeyLocation, AuthError, hmac_sha256, sha256_hex};

/// Default Google OAuth 2.0 token endpoint for GCP Service Account JWT exchange.
pub const GCP_DEFAULT_TOKEN_URI: &str = "https://oauth2.googleapis.com/token";

const GCP_MAX_JWT_LIFETIME_SECS: u64 = 3_600;

// ---------------------------------------------------------------------------
// API Key Helper
// ---------------------------------------------------------------------------

/// Typed API Key configuration with redacted `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct ApiKeyConfig {
    pub name: String,
    pub value: SecretString,
    pub location: ApiKeyLocation,
}

impl std::fmt::Debug for ApiKeyConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ApiKeyConfig")
            .field("name", &self.name)
            .field("value", &"[REDACTED]")
            .field("location", &self.location)
            .finish()
    }
}

/// Resulting injection target produced by [`build_api_key_injection`].
#[derive(Clone, PartialEq, Eq)]
pub enum ApiKeyInjection {
    Header { name: String, value: SecretString },
    QueryParam { name: String, value: SecretString },
    Cookie { cookie_pair: SecretString },
}

impl std::fmt::Debug for ApiKeyInjection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Header { name, .. } => f
                .debug_struct("Header")
                .field("name", name)
                .field("value", &"[REDACTED]")
                .finish(),
            Self::QueryParam { name, .. } => f
                .debug_struct("QueryParam")
                .field("name", name)
                .field("value", &"[REDACTED]")
                .finish(),
            Self::Cookie { .. } => f
                .debug_struct("Cookie")
                .field("cookie_pair", &"[REDACTED]")
                .finish(),
        }
    }
}

/// Validates and converts an [`ApiKeyConfig`] into a header, query parameter, or cookie pair.
pub fn build_api_key_injection(cfg: &ApiKeyConfig) -> Result<ApiKeyInjection, AuthError> {
    let name = cfg.name.trim();
    if name.is_empty() {
        return Err(AuthError::MissingField("api key name".to_owned()));
    }
    match cfg.location {
        ApiKeyLocation::Header => Ok(ApiKeyInjection::Header {
            name: name.to_owned(),
            value: cfg.value.clone(),
        }),
        ApiKeyLocation::Query => Ok(ApiKeyInjection::QueryParam {
            name: name.to_owned(),
            value: cfg.value.clone(),
        }),
        ApiKeyLocation::Cookie => Ok(ApiKeyInjection::Cookie {
            cookie_pair: Zeroizing::new(format!("{name}={}", cfg.value.as_str())),
        }),
    }
}

/// Appends an API key to `url` as a query parameter (when `location == Query`),
/// returning the resulting URL wrapped in `SecretString`.
pub fn apply_api_key_to_url(url: &Url, cfg: &ApiKeyConfig) -> Result<SecretString, AuthError> {
    let name = cfg.name.trim();
    if name.is_empty() {
        return Err(AuthError::MissingField("api key name".to_owned()));
    }
    let mut updated = url.clone();
    if cfg.location == ApiKeyLocation::Query {
        updated
            .query_pairs_mut()
            .append_pair(name, cfg.value.as_str());
    }
    Ok(Zeroizing::new(updated.into()))
}

// ---------------------------------------------------------------------------
// HTTP Digest Auth (RFC 7616 SHA-256)
// ---------------------------------------------------------------------------

/// Parsed `WWW-Authenticate: Digest ...` challenge parameters (RFC 7616).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DigestChallenge {
    pub realm: String,
    pub nonce: String,
    pub opaque: Option<String>,
    pub algorithm: String,
    pub qop: Vec<String>,
    pub stale: bool,
}

/// Credentials for HTTP Digest authentication (redacted `Debug`).
#[derive(Clone, PartialEq, Eq)]
pub struct DigestCredentials {
    pub username: String,
    pub password: SecretString,
}

impl std::fmt::Debug for DigestCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DigestCredentials")
            .field("username", &self.username)
            .field("password", &"[REDACTED]")
            .finish()
    }
}

/// Parses an RFC 7616 `WWW-Authenticate: Digest ...` challenge header.
pub fn parse_digest_challenge(www_authenticate: &str) -> Result<DigestChallenge, AuthError> {
    let trimmed = www_authenticate.trim();
    let rest = trimmed
        .get(..6)
        .filter(|prefix| prefix.eq_ignore_ascii_case("digest"))
        .map(|_| trimmed[6..].trim())
        .ok_or_else(|| AuthError::InvalidChallenge("missing Digest scheme prefix".to_owned()))?;

    let params = parse_auth_params(rest)?;
    let realm = params
        .iter()
        .find(|(k, _)| k == "realm")
        .map(|(_, v)| v.clone())
        .ok_or_else(|| AuthError::MissingField("digest realm".to_owned()))?;
    let nonce = params
        .iter()
        .find(|(k, _)| k == "nonce")
        .map(|(_, v)| v.clone())
        .ok_or_else(|| AuthError::MissingField("digest nonce".to_owned()))?;
    let opaque = params
        .iter()
        .find(|(k, _)| k == "opaque")
        .map(|(_, v)| v.clone());
    let algorithm = params
        .iter()
        .find(|(k, _)| k == "algorithm")
        .map_or_else(|| "SHA-256".to_owned(), |(_, v)| v.clone());
    let qop = params
        .iter()
        .find(|(k, _)| k == "qop")
        .map(|(_, v)| {
            v.split(',')
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let stale = params
        .iter()
        .find(|(k, _)| k == "stale")
        .is_some_and(|(_, v)| v.eq_ignore_ascii_case("true"));

    Ok(DigestChallenge {
        realm,
        nonce,
        opaque,
        algorithm,
        qop,
        stale,
    })
}

/// Generates an RFC 7616 SHA-256 `Authorization: Digest ...` header wrapped in `SecretString`.
///
/// Supports `SHA-256` and `SHA-256-sess`. If `cnonce` is `None`, a fresh CSPRNG hex cnonce is generated.
pub fn build_digest_authorization(
    challenge: &DigestChallenge,
    creds: &DigestCredentials,
    method: &str,
    uri: &str,
    cnonce: Option<&str>,
    nc: u32,
) -> Result<SecretString, AuthError> {
    let alg_upper = challenge.algorithm.to_ascii_uppercase();
    let is_sess = match alg_upper.as_str() {
        "SHA-256" => false,
        "SHA-256-SESS" => true,
        other => {
            return Err(AuthError::UnsupportedAlgorithm(format!(
                "digest algorithm '{other}' (expected SHA-256 or SHA-256-sess)"
            )));
        }
    };

    let generated_cnonce;
    let cnonce_str = if let Some(c) = cnonce {
        c
    } else {
        let mut raw = [0u8; 16];
        OsRng.fill_bytes(&mut raw);
        generated_cnonce = crate::hex_lower(&raw);
        &generated_cnonce
    };

    let a1_plain = Zeroizing::new(format!(
        "{}:{}:{}",
        creds.username,
        challenge.realm,
        creds.password.as_str()
    ));
    let mut ha1 = Zeroizing::new(sha256_hex(a1_plain.as_bytes()));
    if is_sess {
        let sess_input =
            Zeroizing::new(format!("{}:{}:{cnonce_str}", ha1.as_str(), challenge.nonce));
        ha1 = Zeroizing::new(sha256_hex(sess_input.as_bytes()));
    }

    let a2 = format!("{}:{uri}", method.to_ascii_uppercase());
    let ha2 = sha256_hex(a2.as_bytes());

    let use_auth_qop = challenge.qop.iter().any(|q| q == "auth");
    let nc_hex = format!("{nc:08x}");

    let response = if use_auth_qop {
        let resp_input = Zeroizing::new(format!(
            "{}:{}:{nc_hex}:{cnonce_str}:auth:{ha2}",
            ha1.as_str(),
            challenge.nonce
        ));
        Zeroizing::new(sha256_hex(resp_input.as_bytes()))
    } else {
        let resp_input = Zeroizing::new(format!("{}:{}:{ha2}", ha1.as_str(), challenge.nonce));
        Zeroizing::new(sha256_hex(resp_input.as_bytes()))
    };

    let mut header = Zeroizing::new(format!(
        "Digest username=\"{}\", realm=\"{}\", nonce=\"{}\", uri=\"{}\", algorithm={}, response=\"{}\"",
        escape_quoted(&creds.username),
        escape_quoted(&challenge.realm),
        escape_quoted(&challenge.nonce),
        escape_quoted(uri),
        challenge.algorithm,
        response.as_str(),
    ));
    if use_auth_qop {
        let _ = write!(
            header,
            ", qop=auth, nc={nc_hex}, cnonce=\"{}\"",
            escape_quoted(cnonce_str)
        );
    }
    if let Some(opaque) = &challenge.opaque {
        let _ = write!(header, ", opaque=\"{}\"", escape_quoted(opaque));
    }
    Ok(header)
}

fn parse_auth_params(input: &str) -> Result<Vec<(String, String)>, AuthError> {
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
            return Err(AuthError::InvalidChallenge(
                "malformed Digest parameter (missing '=')".to_owned(),
            ));
        }
        let key = key.trim().to_ascii_lowercase();

        while matches!(chars.peek(), Some(c) if c.is_ascii_whitespace()) {
            chars.next();
        }

        let value = if chars.peek() == Some(&'"') {
            chars.next();
            let mut buf = String::new();
            let mut closed = false;
            while let Some(ch) = chars.next() {
                if ch == '\\' {
                    if let Some(escaped) = chars.next() {
                        buf.push(escaped);
                    } else {
                        return Err(AuthError::InvalidChallenge(
                            "unterminated escape in Digest challenge".to_owned(),
                        ));
                    }
                } else if ch == '"' {
                    closed = true;
                    break;
                } else {
                    buf.push(ch);
                }
            }
            if !closed {
                return Err(AuthError::InvalidChallenge(
                    "unterminated quoted string in Digest challenge".to_owned(),
                ));
            }
            buf
        } else {
            let mut buf = String::new();
            while let Some(&ch) = chars.peek() {
                if ch == ',' {
                    break;
                }
                buf.push(ch);
                chars.next();
            }
            buf.trim().to_owned()
        };

        if !key.is_empty() {
            out.push((key, value));
        }
    }
    Ok(out)
}

fn escape_quoted(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

// ---------------------------------------------------------------------------
// Hawk Authentication
// ---------------------------------------------------------------------------

/// Supported Hawk MAC algorithms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HawkAlgorithm {
    #[default]
    Sha256,
}

/// Hawk MAC credentials (redacted `Debug`).
#[derive(Clone, PartialEq, Eq)]
pub struct HawkCredentials {
    pub id: String,
    pub key: SecretString,
    pub algorithm: HawkAlgorithm,
}

impl std::fmt::Debug for HawkCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HawkCredentials")
            .field("id", &self.id)
            .field("key", &"[REDACTED]")
            .field("algorithm", &self.algorithm)
            .finish()
    }
}

/// Request inputs used to compute a Hawk `Authorization` header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HawkRequestParams {
    pub method: String,
    pub resource: String,
    pub host: String,
    pub port: u16,
    pub timestamp_secs: i64,
    pub nonce: String,
    pub payload_hash: Option<String>,
    pub ext: Option<String>,
    pub app: Option<String>,
    pub dlg: Option<String>,
}

/// Computes a Hawk v1 SHA-256 payload hash (`base64(SHA-256("hawk.1.payload\n<mime>\n<payload>\n"))`).
pub fn compute_hawk_payload_hash(payload: &[u8], content_type: &str) -> String {
    use sha2::{Digest as _, Sha256};

    let mime = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let mut hasher = Sha256::new();
    hasher.update(b"hawk.1.payload\n");
    hasher.update(mime.as_bytes());
    hasher.update(b"\n");
    hasher.update(payload);
    hasher.update(b"\n");
    B64.encode(hasher.finalize())
}

/// Generates a Hawk `Authorization: Hawk ...` header value wrapped in `SecretString`.
pub fn build_hawk_authorization(
    creds: &HawkCredentials,
    params: &HawkRequestParams,
) -> Result<SecretString, AuthError> {
    if creds.id.trim().is_empty() {
        return Err(AuthError::MissingField("hawk id".to_owned()));
    }
    if params.nonce.trim().is_empty() {
        return Err(AuthError::MissingField("hawk nonce".to_owned()));
    }

    let mut normalized = format!(
        "hawk.1.header\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n",
        params.timestamp_secs,
        params.nonce,
        params.method.to_ascii_uppercase(),
        params.resource,
        params.host.to_ascii_lowercase(),
        params.port,
        params.payload_hash.as_deref().unwrap_or(""),
        params.ext.as_deref().unwrap_or(""),
    );
    if let Some(app) = &params.app {
        let _ = writeln!(normalized, "{app}");
        let _ = writeln!(normalized, "{}", params.dlg.as_deref().unwrap_or(""));
    }

    let mac_bytes = hmac_sha256(creds.key.as_bytes(), normalized.as_bytes())?;
    let mac_b64 = Zeroizing::new(B64.encode(mac_bytes.as_slice()));

    let mut header = Zeroizing::new(format!(
        "Hawk id=\"{}\", ts=\"{}\", nonce=\"{}\"",
        escape_quoted(&creds.id),
        params.timestamp_secs,
        escape_quoted(&params.nonce),
    ));
    if let Some(hash) = &params.payload_hash {
        let _ = write!(header, ", hash=\"{}\"", escape_quoted(hash));
    }
    if let Some(ext) = &params.ext {
        let _ = write!(header, ", ext=\"{}\"", escape_quoted(ext));
    }
    let _ = write!(header, ", mac=\"{}\"", mac_b64.as_str());
    if let Some(app) = &params.app {
        let _ = write!(header, ", app=\"{}\"", escape_quoted(app));
        if let Some(dlg) = &params.dlg {
            let _ = write!(header, ", dlg=\"{}\"", escape_quoted(dlg));
        }
    }
    Ok(header)
}

// ---------------------------------------------------------------------------
// GCP Service Account JWT Claim / Assertion Builder & Exchange
// ---------------------------------------------------------------------------

/// Configuration for building a GCP Service Account JWT assertion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GcpServiceAccountConfig {
    pub client_email: String,
    pub private_key_id: Option<String>,
    pub token_uri: String,
    pub scopes: Vec<String>,
    pub subject: Option<String>,
    pub lifetime_secs: u64,
}

impl GcpServiceAccountConfig {
    pub fn new(client_email: impl Into<String>, scopes: Vec<String>) -> Self {
        Self {
            client_email: client_email.into(),
            private_key_id: None,
            token_uri: GCP_DEFAULT_TOKEN_URI.to_owned(),
            scopes,
            subject: None,
            lifetime_secs: GCP_MAX_JWT_LIFETIME_SECS,
        }
    }
}

/// Typed JWT claim set for GCP OAuth 2.0 JWT bearer assertions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GcpJwtClaims {
    pub iss: String,
    pub scope: String,
    pub aud: String,
    pub exp: i64,
    pub iat: i64,
    pub sub: Option<String>,
}

/// Unsigned JWT `base64url(header).base64url(claims)` signing input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GcpJwtSigningInput {
    pub algorithm: String,
    pub header_b64: String,
    pub claims_b64: String,
    pub signing_input: String,
}

/// Builds validated GCP Service Account JWT claims with lifetime capped at 3600s.
pub fn build_gcp_jwt_claims(
    cfg: &GcpServiceAccountConfig,
    now: OffsetDateTime,
) -> Result<GcpJwtClaims, AuthError> {
    if cfg.client_email.trim().is_empty() {
        return Err(AuthError::MissingField("client_email".to_owned()));
    }
    if cfg.token_uri.trim().is_empty() {
        return Err(AuthError::MissingField("token_uri".to_owned()));
    }
    let scope = cfg
        .scopes
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if scope.is_empty() {
        return Err(AuthError::MissingField("scopes".to_owned()));
    }

    let lifetime = cfg.lifetime_secs.clamp(1, GCP_MAX_JWT_LIFETIME_SECS);
    let iat = now.unix_timestamp();
    let exp = now
        .checked_add(Duration::seconds(i64::try_from(lifetime).unwrap_or(3_600)))
        .ok_or_else(|| AuthError::InvalidChallenge("JWT expiration overflow".to_owned()))?
        .unix_timestamp();

    Ok(GcpJwtClaims {
        iss: cfg.client_email.trim().to_owned(),
        scope,
        aud: cfg.token_uri.trim().to_owned(),
        exp,
        iat,
        sub: cfg
            .subject
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
    })
}

/// Builds the RFC 7515 JWT signing input (`base64url(header).base64url(claims)`)
/// for `alg` (e.g. `"RS256"` or `"HS256"`).
pub fn build_gcp_jwt_signing_input(
    cfg: &GcpServiceAccountConfig,
    alg: &str,
    now: OffsetDateTime,
) -> Result<GcpJwtSigningInput, AuthError> {
    let alg_trimmed = alg.trim();
    if alg_trimmed.is_empty() {
        return Err(AuthError::MissingField("jwt algorithm".to_owned()));
    }
    let claims = build_gcp_jwt_claims(cfg, now)?;

    let mut header_json = format!(
        "{{\"alg\":\"{}\",\"typ\":\"JWT\"",
        escape_json_string(alg_trimmed)
    );
    if let Some(kid) = cfg
        .private_key_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let _ = write!(header_json, ",\"kid\":\"{}\"", escape_json_string(kid));
    }
    header_json.push('}');

    let mut claims_json = format!(
        "{{\"iss\":\"{}\",\"scope\":\"{}\",\"aud\":\"{}\",\"exp\":{},\"iat\":{}",
        escape_json_string(&claims.iss),
        escape_json_string(&claims.scope),
        escape_json_string(&claims.aud),
        claims.exp,
        claims.iat,
    );
    if let Some(sub) = &claims.sub {
        let _ = write!(claims_json, ",\"sub\":\"{}\"", escape_json_string(sub));
    }
    claims_json.push('}');

    let header_b64 = B64_URL.encode(header_json.as_bytes());
    let claims_b64 = B64_URL.encode(claims_json.as_bytes());
    let signing_input = format!("{header_b64}.{claims_b64}");

    Ok(GcpJwtSigningInput {
        algorithm: alg_trimmed.to_owned(),
        header_b64,
        claims_b64,
        signing_input,
    })
}

/// Signs a [`GcpJwtSigningInput`] using HS256 (HMAC-SHA256) and returns the compact JWT wrapped in `SecretString`.
pub fn sign_jwt_hs256(
    input: &GcpJwtSigningInput,
    secret: &SecretString,
) -> Result<SecretString, AuthError> {
    let sig = hmac_sha256(secret.as_bytes(), input.signing_input.as_bytes())?;
    Ok(assemble_signed_jwt(input, sig.as_slice()))
}

/// Assembles a compact JWS (`header.claims.base64url(signature)`) from externally produced
/// signature bytes (e.g. RS256 PKCS#1 v1.5 signature), wrapped in `SecretString`.
pub fn assemble_signed_jwt(input: &GcpJwtSigningInput, signature: &[u8]) -> SecretString {
    let sig_b64 = Zeroizing::new(B64_URL.encode(signature));
    Zeroizing::new(format!("{}.{}", input.signing_input, sig_b64.as_str()))
}

/// Exchanges a signed JWT assertion at `token_uri` using the RFC 7523 JWT bearer grant.
pub async fn exchange_gcp_jwt_assertion(
    client: &reqwest::Client,
    token_uri: &str,
    assertion: &SecretString,
) -> Result<OAuth2TokenSet, AuthError> {
    let form = [
        ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"),
        ("assertion", assertion.as_str()),
    ];
    post_token_form(client, token_uri, &form).await
}

fn escape_json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use axum::http::StatusCode;
    use axum::routing::post;
    use axum::{Form, Router};
    use time::macros::datetime;
    use tokio::net::TcpListener;

    use super::*;

    #[test]
    fn api_key_helper_supports_header_query_cookie_and_redacts_debug() {
        let header_cfg = ApiKeyConfig {
            name: "X-API-Key".to_owned(),
            value: Zeroizing::new("secret_key_123".to_owned()),
            location: ApiKeyLocation::Header,
        };
        assert!(!format!("{header_cfg:?}").contains("secret_key_123"));
        let inj = build_api_key_injection(&header_cfg).unwrap();
        assert!(!format!("{inj:?}").contains("secret_key_123"));
        assert!(matches!(
            inj,
            ApiKeyInjection::Header { ref name, ref value }
                if name == "X-API-Key" && value.as_str() == "secret_key_123"
        ));

        let query_cfg = ApiKeyConfig {
            name: "api_key".to_owned(),
            value: Zeroizing::new("q_secret".to_owned()),
            location: ApiKeyLocation::Query,
        };
        let url = Url::parse("https://api.example/v1/items?limit=10").unwrap();
        let applied = apply_api_key_to_url(&url, &query_cfg).unwrap();
        assert_eq!(
            applied.as_str(),
            "https://api.example/v1/items?limit=10&api_key=q_secret"
        );

        let cookie_cfg = ApiKeyConfig {
            name: "radome_key".to_owned(),
            value: Zeroizing::new("c_secret".to_owned()),
            location: ApiKeyLocation::Cookie,
        };
        assert!(matches!(
            build_api_key_injection(&cookie_cfg).unwrap(),
            ApiKeyInjection::Cookie { ref cookie_pair } if cookie_pair.as_str() == "radome_key=c_secret"
        ));
    }

    #[test]
    fn digest_auth_rfc7616_sha256_parse_and_build() {
        let www_auth = r#"Digest realm="http-auth@example.org", qop="auth, auth-int", algorithm=SHA-256, nonce="7ypf/xlj9XXwfDPEoM4URrv/xwf94BcCAzFZH4GiTo0v", opaque="FQhe/qaU925kfnzjCev0ciny7QMkPqMAFRtzCUYo5tdS""#;
        let challenge = parse_digest_challenge(www_auth).unwrap();
        assert_eq!(challenge.realm, "http-auth@example.org");
        assert_eq!(challenge.algorithm, "SHA-256");
        assert_eq!(challenge.qop, vec!["auth", "auth-int"]);
        assert_eq!(
            challenge.opaque.as_deref(),
            Some("FQhe/qaU925kfnzjCev0ciny7QMkPqMAFRtzCUYo5tdS")
        );

        // RFC 7616 Section 3.9.1 test vector!
        let creds = DigestCredentials {
            username: "Mufasa".to_owned(),
            password: Zeroizing::new("Circle of Life".to_owned()),
        };
        assert!(!format!("{creds:?}").contains("Circle of Life"));

        let header = build_digest_authorization(
            &challenge,
            &creds,
            "GET",
            "/dir/index.html",
            Some("f2/wE4q74E6zIJEtWaHKaf5wv/H5QzzpXusqGemxURZJ"),
            1,
        )
        .unwrap();

        assert!(header.contains(
            "response=\"753927fa0e85d155564e2e272a28d1802ca10daf4496794697cf8db5856cb6c1\""
        ));
        assert!(header.contains("qop=auth, nc=00000001"));
        assert!(header.contains("algorithm=SHA-256"));
        assert!(header.contains("opaque=\"FQhe/qaU925kfnzjCev0ciny7QMkPqMAFRtzCUYo5tdS\""));
    }

    #[test]
    fn digest_auth_preserves_utf8_realm_without_corruption() {
        let www_auth =
            r#"Digest realm="Café 日本語", nonce="abc123", algorithm=SHA-256, qop="auth""#;
        let challenge = parse_digest_challenge(www_auth).unwrap();
        assert_eq!(challenge.realm, "Café 日本語");

        let creds = DigestCredentials {
            username: "alice".to_owned(),
            password: Zeroizing::new("secret".to_owned()),
        };
        let header = build_digest_authorization(
            &challenge,
            &creds,
            "GET",
            "/v1/profile",
            Some("fixedcnonce"),
            1,
        )
        .unwrap();
        assert!(header.contains("realm=\"Café 日本語\""));
        let expected_ha1 = sha256_hex("alice:Café 日本語:secret".as_bytes());
        let expected_ha2 = sha256_hex(b"GET:/v1/profile");
        let expected_resp = sha256_hex(
            format!("{expected_ha1}:abc123:00000001:fixedcnonce:auth:{expected_ha2}").as_bytes(),
        );
        assert!(header.contains(&format!("response=\"{expected_resp}\"")));
    }

    #[test]
    fn hawk_auth_generates_deterministic_mac_and_payload_hash() {
        let creds = HawkCredentials {
            id: "dh37fgj492je".to_owned(),
            key: Zeroizing::new("werxhqb98rpaxn39848xrunpaw3489ruxnpa98w4rxn".to_owned()),
            algorithm: HawkAlgorithm::Sha256,
        };
        assert!(!format!("{creds:?}").contains("werxhqb98rpaxn"));

        let payload_hash =
            compute_hawk_payload_hash(b"Thank you for flying Hawk", "text/plain; charset=utf-8");
        // Official Hawk specification payload hash vector
        assert_eq!(payload_hash, "Yi9LfIIFRtBEPt74PVmbTF/xVAwPn7ub15ePICfgnuY=");

        let params = HawkRequestParams {
            method: "POST".to_owned(),
            resource: "/resource/1?b=1&a=2".to_owned(),
            host: "example.com".to_owned(),
            port: 8000,
            timestamp_secs: 1_353_832_234,
            nonce: "j4h3g2".to_owned(),
            payload_hash: Some(payload_hash),
            ext: Some("some-app-ext-data".to_owned()),
            app: None,
            dlg: None,
        };
        let header = build_hawk_authorization(&creds, &params).unwrap();
        // Official Hawk specification MAC vector
        assert_eq!(
            header.as_str(),
            "Hawk id=\"dh37fgj492je\", ts=\"1353832234\", nonce=\"j4h3g2\", hash=\"Yi9LfIIFRtBEPt74PVmbTF/xVAwPn7ub15ePICfgnuY=\", ext=\"some-app-ext-data\", mac=\"aSe1DERmZuRl3pI36/9BdZmnErTw3sNzOOAUlfeKjVw=\""
        );
    }

    #[tokio::test]
    async fn gcp_service_account_jwt_builder_hs256_and_token_exchange() {
        let mut cfg = GcpServiceAccountConfig::new(
            "radome-bot@my-proj.iam.gserviceaccount.com",
            vec![
                "https://www.googleapis.com/auth/cloud-platform".to_owned(),
                "https://www.googleapis.com/auth/devstorage.read_only".to_owned(),
            ],
        );
        cfg.private_key_id = Some("key_id_42".to_owned());
        cfg.subject = Some("admin@my-org.example".to_owned());
        cfg.lifetime_secs = 9_999; // Should clamp to 3600

        let now = datetime!(2026-12-20 12:00:00 UTC);
        let claims = build_gcp_jwt_claims(&cfg, now).unwrap();
        assert_eq!(claims.exp - claims.iat, 3_600);
        assert_eq!(claims.sub.as_deref(), Some("admin@my-org.example"));

        let input = build_gcp_jwt_signing_input(&cfg, "HS256", now).unwrap();
        let header_decoded = String::from_utf8(B64_URL.decode(&input.header_b64).unwrap()).unwrap();
        let claims_decoded = String::from_utf8(B64_URL.decode(&input.claims_b64).unwrap()).unwrap();
        assert!(header_decoded.contains("\"alg\":\"HS256\""));
        assert!(header_decoded.contains("\"kid\":\"key_id_42\""));
        assert!(claims_decoded.contains("\"iss\":\"radome-bot@my-proj.iam.gserviceaccount.com\""));
        assert!(claims_decoded.contains("\"sub\":\"admin@my-org.example\""));

        let jwt = sign_jwt_hs256(&input, &Zeroizing::new("test-hmac-secret".to_owned())).unwrap();
        assert_eq!(jwt.split('.').count(), 3);

        // Exchange against local mock GCP token endpoint
        let expected_jwt = jwt.clone();
        let app = Router::new().route(
            "/token",
            post(move |Form(params): Form<BTreeMap<String, String>>| {
                let expected = expected_jwt.clone();
                async move {
                    if params.get("grant_type").map(String::as_str)
                        == Some("urn:ietf:params:oauth:grant-type:jwt-bearer")
                        && params.get("assertion").map(String::as_str) == Some(expected.as_str())
                    {
                        (
                            StatusCode::OK,
                            r#"{"access_token":"ya29.gcp_token","token_type":"Bearer","expires_in":3600}"#,
                        )
                    } else {
                        (StatusCode::BAD_REQUEST, r#"{"error":"invalid_grant"}"#)
                    }
                }
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = reqwest::Client::new();
        let tokens = exchange_gcp_jwt_assertion(
            &client,
            &format!("http://127.0.0.1:{}/token", addr.port()),
            &jwt,
        )
        .await
        .unwrap();
        assert_eq!(tokens.access_token.as_str(), "ya29.gcp_token");
        server.abort();
    }
}
