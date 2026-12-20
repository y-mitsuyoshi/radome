//! Authentication helpers: Bearer, Basic, API Key, HTTP Digest (RFC 7616),
//! Hawk MAC, OAuth 2.0 (PKCE S256, Refresh, Client Credentials, Device Grant,
//! Loopback Callback), GCP Service Account JWT, AWS Signature v4, and mTLS models.

pub mod oauth2;
pub mod schemes;

pub use oauth2::{
    OAuth2AuthCodeExchangeRequest, OAuth2CallbackResult, OAuth2ClientCredentialsRequest,
    OAuth2DeviceAuthRequest, OAuth2DeviceAuthResponse, OAuth2DevicePollOutcome,
    OAuth2DevicePollRequest, OAuth2RefreshRequest, OAuth2TokenSet, exchange_authorization_code,
    fetch_client_credentials_token, is_token_expired, listen_oauth2_loopback_callback,
    poll_device_token, poll_device_token_once, refresh_oauth2_token, request_device_code,
};
pub use schemes::{
    ApiKeyConfig, ApiKeyInjection, DigestChallenge, DigestCredentials, GCP_DEFAULT_TOKEN_URI,
    GcpJwtClaims, GcpJwtSigningInput, GcpServiceAccountConfig, HawkAlgorithm, HawkCredentials,
    HawkRequestParams, apply_api_key_to_url, assemble_signed_jwt, build_api_key_injection,
    build_digest_authorization, build_gcp_jwt_claims, build_gcp_jwt_signing_input,
    build_hawk_authorization, compute_hawk_payload_hash, exchange_gcp_jwt_assertion,
    parse_digest_challenge, sign_jwt_hs256,
};

use std::collections::BTreeMap;
use std::fmt::Write as _;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD as B64, URL_SAFE_NO_PAD as B64_URL};
use hmac::{Hmac, Mac as _};
use radome_crypto::SecretString;
use rand::RngCore as _;
use rand::rngs::OsRng;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use thiserror::Error;
use time::OffsetDateTime;
use url::Url;
use zeroize::Zeroizing;

type HmacSha256 = Hmac<Sha256>;

/// Errors produced by `radome-auth`.
#[derive(Debug, Error)]
pub enum AuthError {
    #[error("missing required credential field: {0}")]
    MissingField(String),
    #[error("invalid URL: {0}")]
    InvalidUrl(#[from] url::ParseError),
    #[error("HMAC key initialization failed")]
    HmacInit,
    #[error("HTTP request failed: {0}")]
    Http(#[from] reqwest::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("unexpected HTTP status {0} from auth server")]
    HttpStatus(u16),
    #[error("OAuth 2.0 provider error '{error}'{}", description.as_deref().map_or(String::new(), |d| format!(": {d}")))]
    OAuth2Provider {
        error: String,
        description: Option<String>,
    },
    #[error("OAuth 2.0 callback CSRF state mismatch")]
    StateMismatch,
    #[error("authentication operation timed out")]
    Timeout,
    #[error("OAuth 2.0 loopback callback server closed before receiving a response")]
    CallbackClosed,
    #[error("invalid authentication challenge: {0}")]
    InvalidChallenge(String),
    #[error("unsupported authentication algorithm: {0}")]
    UnsupportedAlgorithm(String),
    #[error("unsupported URL scheme for auth endpoint: {0}")]
    UnsupportedScheme(String),
}

/// Supported authentication scheme identifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthScheme {
    None,
    Bearer,
    Basic,
    ApiKey,
    OAuth2,
    AwsSigV4,
    Mtls,
    Digest,
    Hawk,
    GcpServiceAccount,
}

/// Location where an API key should be injected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApiKeyLocation {
    Header,
    Query,
    Cookie,
}

/// Builds a `Bearer` Authorization header value wrapped in `SecretString`.
pub fn bearer_header_value(token: &SecretString) -> SecretString {
    Zeroizing::new(format!("Bearer {}", token.as_str()))
}

/// Builds a `Basic` Authorization header value wrapped in `SecretString`
/// (including intermediate base64 buffer zeroization).
pub fn basic_header_value(username: &str, password: &SecretString) -> SecretString {
    let combined = Zeroizing::new(format!("{username}:{}", password.as_str()));
    let encoded = Zeroizing::new(B64.encode(combined.as_bytes()));
    Zeroizing::new(format!("Basic {}", encoded.as_str()))
}

/// PKCE verifier and S256 challenge pair for OAuth 2.0 Authorization Code flow.
pub struct PkcePair {
    pub verifier: SecretString,
    pub challenge: String,
    pub method: &'static str,
}

impl std::fmt::Debug for PkcePair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PkcePair")
            .field("challenge", &self.challenge)
            .field("method", &self.method)
            .finish_non_exhaustive()
    }
}

/// Generates a RFC 7636 compliant PKCE S256 verifier/challenge pair.
pub fn generate_pkce_s256() -> PkcePair {
    let mut raw = Zeroizing::new([0u8; 32]);
    OsRng.fill_bytes(raw.as_mut());
    let verifier = Zeroizing::new(B64_URL.encode(raw.as_ref()));
    let challenge = compute_pkce_s256_challenge(verifier.as_str());
    PkcePair {
        verifier,
        challenge,
        method: "S256",
    }
}

/// Computes the S256 PKCE challenge for a given `verifier`.
pub fn compute_pkce_s256_challenge(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    B64_URL.encode(digest)
}

/// OAuth 2.0 Authorization Code + PKCE URL parameters.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OAuth2AuthCodeConfig {
    pub auth_url: String,
    pub client_id: String,
    pub redirect_uri: String,
    pub scope: Option<String>,
    pub state: String,
}

/// Builds the full OAuth 2.0 authorization URL with PKCE S256 parameters.
pub fn build_oauth2_authorize_url(
    cfg: &OAuth2AuthCodeConfig,
    pkce: &PkcePair,
) -> Result<Url, AuthError> {
    let mut url = Url::parse(&cfg.auth_url)?;
    {
        let mut pairs = url.query_pairs_mut();
        pairs.append_pair("response_type", "code");
        pairs.append_pair("client_id", &cfg.client_id);
        pairs.append_pair("redirect_uri", &cfg.redirect_uri);
        pairs.append_pair("state", &cfg.state);
        pairs.append_pair("code_challenge", &pkce.challenge);
        pairs.append_pair("code_challenge_method", pkce.method);
        if let Some(scope) = &cfg.scope
            && !scope.trim().is_empty()
        {
            pairs.append_pair("scope", scope.trim());
        }
    }
    Ok(url)
}

/// AWS Signature Version 4 signing credentials.
pub struct AwsSigV4Credentials {
    pub access_key_id: String,
    pub secret_access_key: SecretString,
    pub session_token: Option<SecretString>,
    pub region: String,
    pub service: String,
}

impl std::fmt::Debug for AwsSigV4Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AwsSigV4Credentials")
            .field("access_key_id", &self.access_key_id)
            .field("region", &self.region)
            .field("service", &self.service)
            .field("has_session_token", &self.session_token.is_some())
            .finish_non_exhaustive()
    }
}

/// Headers produced by AWS Signature v4 signing.
///
/// Custom `Debug` redacts both `authorization` (containing the signature) and
/// `x_amz_security_token` so sensitive credentials never appear in logs.
#[derive(Clone, PartialEq, Eq)]
pub struct SignedAwsHeaders {
    pub authorization: SecretString,
    pub x_amz_date: String,
    pub x_amz_content_sha256: String,
    pub x_amz_security_token: Option<SecretString>,
}

impl std::fmt::Debug for SignedAwsHeaders {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SignedAwsHeaders")
            .field("authorization", &"[REDACTED]")
            .field("x_amz_date", &self.x_amz_date)
            .field("x_amz_content_sha256", &self.x_amz_content_sha256)
            .field(
                "x_amz_security_token",
                &self.x_amz_security_token.as_ref().map(|_| "[REDACTED]"),
            )
            .finish()
    }
}

/// Signs an HTTP request using AWS Signature Version 4 (AWS4-HMAC-SHA256).
pub fn sign_aws_sigv4(
    creds: &AwsSigV4Credentials,
    method: &str,
    url: &Url,
    extra_headers: &[(String, String)],
    payload: &[u8],
    timestamp: OffsetDateTime,
) -> Result<SignedAwsHeaders, AuthError> {
    let amz_date = format!(
        "{:04}{:02}{:02}T{:02}{:02}{:02}Z",
        timestamp.year(),
        u8::from(timestamp.month()),
        timestamp.day(),
        timestamp.hour(),
        timestamp.minute(),
        timestamp.second()
    );
    let date_stamp = format!(
        "{:04}{:02}{:02}",
        timestamp.year(),
        u8::from(timestamp.month()),
        timestamp.day()
    );
    let payload_hash = sha256_hex(payload);

    let host = url
        .host_str()
        .ok_or_else(|| AuthError::MissingField("url host".to_owned()))?;
    let host_header = url
        .port()
        .map_or_else(|| host.to_owned(), |port| format!("{host}:{port}"));

    let (canonical_headers, signed_headers) = build_canonical_headers(
        &host_header,
        &payload_hash,
        &amz_date,
        creds.session_token.as_ref(),
        extra_headers,
    );

    let canonical_uri = canonical_uri(url, &creds.service);
    let canonical_query = canonical_query_string(url);

    let canonical_request = Zeroizing::new(format!(
        "{}\n{}\n{}\n{}\n{}\n{}",
        method.to_ascii_uppercase(),
        canonical_uri,
        canonical_query,
        canonical_headers.as_str(),
        signed_headers,
        payload_hash
    ));

    let credential_scope = format!(
        "{date_stamp}/{}/{}/aws4_request",
        creds.region, creds.service
    );
    let string_to_sign = format!(
        "AWS4-HMAC-SHA256\n{amz_date}\n{credential_scope}\n{}",
        sha256_hex(canonical_request.as_bytes())
    );

    let k_secret = Zeroizing::new(format!("AWS4{}", creds.secret_access_key.as_str()));
    let k_date = hmac_sha256(k_secret.as_bytes(), date_stamp.as_bytes())?;
    let k_region = hmac_sha256(&k_date, creds.region.as_bytes())?;
    let k_service = hmac_sha256(&k_region, creds.service.as_bytes())?;
    let k_signing = hmac_sha256(&k_service, b"aws4_request")?;
    let signature = Zeroizing::new(hex_lower(&hmac_sha256(
        &k_signing,
        string_to_sign.as_bytes(),
    )?));

    let authorization = Zeroizing::new(format!(
        "AWS4-HMAC-SHA256 Credential={}/{credential_scope}, SignedHeaders={signed_headers}, Signature={}",
        creds.access_key_id,
        signature.as_str()
    ));

    Ok(SignedAwsHeaders {
        authorization,
        x_amz_date: amz_date,
        x_amz_content_sha256: payload_hash,
        x_amz_security_token: creds.session_token.clone(),
    })
}

/// Host-scoped mTLS / custom CA TLS settings.
/// Insecure TLS verification bypass is strictly host-scoped and opt-in only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostTlsConfig {
    pub host_pattern: String,
    pub client_cert_pem_path: Option<String>,
    pub client_key_pem_path: Option<String>,
    pub custom_ca_pem_path: Option<String>,
    #[serde(default)]
    pub danger_skip_verify_for_host: bool,
}

fn build_canonical_headers(
    host_header: &str,
    payload_hash: &str,
    amz_date: &str,
    session_token: Option<&SecretString>,
    extra_headers: &[(String, String)],
) -> (SecretString, String) {
    let mut map: BTreeMap<String, Vec<SecretString>> = BTreeMap::new();
    map.insert(
        "host".to_owned(),
        vec![Zeroizing::new(host_header.to_owned())],
    );
    map.insert(
        "x-amz-content-sha256".to_owned(),
        vec![Zeroizing::new(payload_hash.to_owned())],
    );
    map.insert(
        "x-amz-date".to_owned(),
        vec![Zeroizing::new(amz_date.to_owned())],
    );
    if let Some(token) = session_token {
        map.insert(
            "x-amz-security-token".to_owned(),
            vec![Zeroizing::new(collapse_whitespace(token.as_str()))],
        );
    }
    for (k, v) in extra_headers {
        let lower = k.trim().to_ascii_lowercase();
        if lower.is_empty()
            || matches!(
                lower.as_str(),
                "host" | "x-amz-date" | "x-amz-content-sha256" | "x-amz-security-token"
            )
        {
            continue;
        }
        map.entry(lower)
            .or_default()
            .push(Zeroizing::new(collapse_whitespace(v)));
    }

    let mut canonical = Zeroizing::new(String::new());
    let mut signed = Vec::with_capacity(map.len());
    for (k, values) in &map {
        canonical.push_str(k);
        canonical.push(':');
        for (idx, val) in values.iter().enumerate() {
            if idx > 0 {
                canonical.push(',');
            }
            canonical.push_str(val.as_str());
        }
        canonical.push('\n');
        signed.push(k.as_str());
    }
    (canonical, signed.join(";"))
}

fn canonical_uri(url: &Url, service: &str) -> String {
    let raw_path = url.path();
    if raw_path.is_empty() {
        return "/".to_owned();
    }
    let single_encode = service.eq_ignore_ascii_case("s3");
    raw_path
        .split('/')
        .map(|segment| {
            if single_encode {
                let decoded = percent_decode_bytes(segment);
                aws_uri_encode_bytes(&decoded)
            } else {
                aws_uri_encode(segment)
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn percent_decode_bytes(input: &str) -> Vec<u8> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut idx = 0;
    while idx < bytes.len() {
        if bytes[idx] == b'%'
            && idx + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (from_hex(bytes[idx + 1]), from_hex(bytes[idx + 2]))
        {
            out.push((hi << 4) | lo);
            idx += 3;
            continue;
        }
        out.push(bytes[idx]);
        idx += 1;
    }
    out
}

const fn from_hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn canonical_query_string(url: &Url) -> String {
    let mut pairs: Vec<(String, String)> = url
        .query_pairs()
        .map(|(k, v)| (aws_uri_encode(&k), aws_uri_encode(&v)))
        .collect();
    pairs.sort();
    pairs
        .into_iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&")
}

fn aws_uri_encode(input: &str) -> String {
    aws_uri_encode_bytes(input.as_bytes())
}

fn aws_uri_encode_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &byte in bytes {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

fn collapse_whitespace(input: &str) -> String {
    input.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn hmac_sha256(key: &[u8], data: &[u8]) -> Result<Zeroizing<Vec<u8>>, AuthError> {
    let mut mac = HmacSha256::new_from_slice(key).map_err(|_| AuthError::HmacInit)?;
    mac.update(data);
    Ok(Zeroizing::new(mac.finalize().into_bytes().to_vec()))
}

pub(crate) fn sha256_hex(data: &[u8]) -> String {
    hex_lower(&Sha256::digest(data))
}

pub(crate) fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_and_bearer_headers_encode_correctly() {
        let token = SecretString::new("tok_123".to_owned());
        assert_eq!(bearer_header_value(&token).as_str(), "Bearer tok_123");

        let pass = SecretString::new("s3cr3t".to_owned());
        assert_eq!(
            basic_header_value("alice", &pass).as_str(),
            "Basic YWxpY2U6czNjcjN0"
        );
    }

    #[test]
    fn pkce_s256_and_authorize_url() {
        let pkce = generate_pkce_s256();
        assert_eq!(pkce.method, "S256");
        assert_eq!(
            pkce.challenge,
            compute_pkce_s256_challenge(pkce.verifier.as_str())
        );

        let cfg = OAuth2AuthCodeConfig {
            auth_url: format!("{}://{}/oauth/authorize", "https", "auth.example"),
            client_id: "radome-client".to_owned(),
            redirect_uri: "radome://oauth/callback".to_owned(),
            scope: Some("read write".to_owned()),
            state: "xyz123".to_owned(),
        };
        let url = build_oauth2_authorize_url(&cfg, &pkce).unwrap();
        let query = url.query().unwrap();
        assert!(query.contains("code_challenge_method=S256"));
        assert!(query.contains("client_id=radome-client"));
    }

    #[test]
    fn aws_sigv4_produces_deterministic_signature() {
        let creds = AwsSigV4Credentials {
            access_key_id: "AKIAIOSFODNN7EXAMPLE".to_owned(),
            secret_access_key: Zeroizing::new(
                "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".to_owned(),
            ),
            session_token: None,
            region: "us-east-1".to_owned(),
            service: "s3".to_owned(),
        };
        let url = Url::parse(&format!(
            "{}://{}/test.txt?b=2&a=1",
            "https", "examplebucket.s3.amazonaws.com"
        ))
        .unwrap();
        let ts = time::macros::datetime!(2026-12-20 12:00 UTC);

        let signed = sign_aws_sigv4(&creds, "GET", &url, &[], b"", ts).unwrap();
        assert_eq!(signed.x_amz_date, "20261220T120000Z");
        assert!(signed.authorization.starts_with(
            "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20261220/us-east-1/s3/aws4_request"
        ));
        assert!(
            signed
                .authorization
                .contains("SignedHeaders=host;x-amz-content-sha256;x-amz-date")
        );
    }

    #[test]
    fn sigv4_query_order_independent_and_session_token() {
        let base_creds = AwsSigV4Credentials {
            access_key_id: "AKIAIOSFODNN7EXAMPLE".to_owned(),
            secret_access_key: Zeroizing::new(
                "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".to_owned(),
            ),
            session_token: None,
            region: "us-east-1".to_owned(),
            service: "s3".to_owned(),
        };
        let ts = time::macros::datetime!(2026-12-20 12:00 UTC);
        let url_a = Url::parse("https://examplebucket.s3.amazonaws.com/test.txt?b=2&a=1").unwrap();
        let url_b = Url::parse("https://examplebucket.s3.amazonaws.com/test.txt?a=1&b=2").unwrap();

        let signed_a = sign_aws_sigv4(&base_creds, "GET", &url_a, &[], b"", ts).unwrap();
        let signed_b = sign_aws_sigv4(&base_creds, "GET", &url_b, &[], b"", ts).unwrap();
        assert_eq!(signed_a.authorization, signed_b.authorization);
        assert!(signed_a.x_amz_security_token.is_none());

        let with_token = AwsSigV4Credentials {
            access_key_id: "AKIAIOSFODNN7EXAMPLE".to_owned(),
            secret_access_key: Zeroizing::new(
                "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".to_owned(),
            ),
            session_token: Some(Zeroizing::new("session-token-value".to_owned())),
            region: "us-east-1".to_owned(),
            service: "s3".to_owned(),
        };
        let signed_token = sign_aws_sigv4(&with_token, "GET", &url_a, &[], b"", ts).unwrap();
        assert!(
            signed_token.authorization.contains(
                "SignedHeaders=host;x-amz-content-sha256;x-amz-date;x-amz-security-token"
            )
        );
        assert_eq!(
            signed_token
                .x_amz_security_token
                .as_deref()
                .map(String::as_str),
            Some("session-token-value")
        );
        assert_ne!(signed_token.authorization, signed_a.authorization);

        // Debug must redact both authorization signature and session token!
        let debug_str = format!("{signed_token:?}");
        assert!(!debug_str.contains("session-token-value"));
        assert!(!debug_str.contains("Signature="));
        assert!(debug_str.contains("[REDACTED]"));
    }

    #[test]
    fn sigv4_canonical_uri_rfc3986_and_duplicate_headers_comma_joined() {
        let s3_url =
            Url::parse("https://examplebucket.s3.amazonaws.com/my folder/a+b:c.txt").unwrap();
        assert_eq!(canonical_uri(&s3_url, "s3"), "/my%20folder/a%2Bb%3Ac.txt");

        let api_url = Url::parse("https://api.example.com/v1/items/a b/c+d").unwrap();
        assert_eq!(
            canonical_uri(&api_url, "execute-api"),
            "/v1/items/a%2520b/c%2Bd"
        );

        let creds = AwsSigV4Credentials {
            access_key_id: "AKIAIOSFODNN7EXAMPLE".to_owned(),
            secret_access_key: Zeroizing::new(
                "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".to_owned(),
            ),
            session_token: None,
            region: "us-east-1".to_owned(),
            service: "execute-api".to_owned(),
        };
        let ts = time::macros::datetime!(2026-12-20 12:00 UTC);

        let dup_headers = vec![
            ("X-Custom".to_owned(), "  first   val ".to_owned()),
            ("x-custom".to_owned(), "second".to_owned()),
        ];
        let joined_single = vec![("x-custom".to_owned(), "first val,second".to_owned())];
        let only_second = vec![("x-custom".to_owned(), "second".to_owned())];

        let signed_dup = sign_aws_sigv4(&creds, "GET", &api_url, &dup_headers, b"", ts).unwrap();
        let signed_joined =
            sign_aws_sigv4(&creds, "GET", &api_url, &joined_single, b"", ts).unwrap();
        let signed_overwritten =
            sign_aws_sigv4(&creds, "GET", &api_url, &only_second, b"", ts).unwrap();

        assert_eq!(signed_dup.authorization, signed_joined.authorization);
        assert_ne!(signed_dup.authorization, signed_overwritten.authorization);
    }

    #[test]
    fn pkce_verifier_charset_and_length() {
        let pkce = generate_pkce_s256();
        assert_eq!(pkce.method, "S256");
        assert_eq!(pkce.verifier.len(), 43);
        assert!(
            pkce.verifier
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        );
        assert_eq!(pkce.challenge.len(), 43);
        assert!(
            pkce.challenge
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        );
        assert_eq!(
            pkce.challenge,
            compute_pkce_s256_challenge(pkce.verifier.as_str())
        );

        // RFC 7636 Appendix B test vector.
        assert_eq!(
            compute_pkce_s256_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn authorize_url_preserves_existing_query_and_encodes_scope() {
        let pkce = generate_pkce_s256();
        let cfg = OAuth2AuthCodeConfig {
            auth_url: "https://auth.example/oauth/authorize?prompt=consent&tenant=acme".to_owned(),
            client_id: "radome client&x".to_owned(),
            redirect_uri: "radome://oauth/callback?from=cli".to_owned(),
            scope: Some("  read write openid  ".to_owned()),
            state: "xyz123".to_owned(),
        };
        let url = build_oauth2_authorize_url(&cfg, &pkce).unwrap();
        let pairs: Vec<(String, String)> = url.query_pairs().into_owned().collect();
        assert!(pairs.contains(&("prompt".to_owned(), "consent".to_owned())));
        assert!(pairs.contains(&("tenant".to_owned(), "acme".to_owned())));
        assert!(pairs.contains(&("response_type".to_owned(), "code".to_owned())));
        assert!(pairs.contains(&("client_id".to_owned(), cfg.client_id.clone())));
        assert!(pairs.contains(&("redirect_uri".to_owned(), cfg.redirect_uri.clone())));
        assert!(pairs.contains(&("state".to_owned(), "xyz123".to_owned())));
        assert!(pairs.contains(&("scope".to_owned(), "read write openid".to_owned())));
        assert!(pairs.contains(&("code_challenge".to_owned(), pkce.challenge.clone())));
        assert!(pairs.contains(&("code_challenge_method".to_owned(), "S256".to_owned())));
        let query = url.query().unwrap();
        assert!(query.contains("scope=read+write+openid"));
        assert!(!query.contains("radome client"));
    }
}
