//! Full OAuth 2.0 flows: Authorization Code + PKCE exchange, Refresh Token,
//! Client Credentials, Device Authorization Grant (RFC 8628), and an ephemeral
//! `127.0.0.1:0` loopback callback listener with CSRF `state` verification.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::time::Duration;

use axum::Router;
use axum::extract::{Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{Html, IntoResponse as _, Response};
use axum::routing::get;
use radome_crypto::SecretString;
use serde::Deserialize;
use time::OffsetDateTime;
use tokio::net::TcpListener;
use tokio::sync::{Mutex, oneshot};
use tokio::task::JoinHandle;
use url::Url;
use zeroize::Zeroizing;

use crate::AuthError;

/// OAuth 2.0 token bundle with automatic zeroization and redacted `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct OAuth2TokenSet {
    pub access_token: SecretString,
    pub token_type: String,
    pub expires_in: Option<u64>,
    pub expires_at: Option<OffsetDateTime>,
    pub refresh_token: Option<SecretString>,
    pub scope: Option<String>,
    pub id_token: Option<SecretString>,
}

impl std::fmt::Debug for OAuth2TokenSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OAuth2TokenSet")
            .field("access_token", &"[REDACTED]")
            .field("token_type", &self.token_type)
            .field("expires_in", &self.expires_in)
            .field("expires_at", &self.expires_at)
            .field("has_refresh_token", &self.refresh_token.is_some())
            .field("scope", &self.scope)
            .field("has_id_token", &self.id_token.is_some())
            .finish()
    }
}

/// Checks whether `token` is expired at `now`, accounting for `leeway_secs` of clock skew.
pub fn is_token_expired(token: &OAuth2TokenSet, now: OffsetDateTime, leeway_secs: i64) -> bool {
    let Some(expires_at) = token.expires_at else {
        return false;
    };
    let leeway = time::Duration::seconds(leeway_secs.max(0));
    now.checked_add(leeway)
        .is_none_or(|effective_now| effective_now >= expires_at)
}

/// Request parameters for OAuth 2.0 Authorization Code + PKCE token exchange.
#[derive(Clone)]
pub struct OAuth2AuthCodeExchangeRequest {
    pub token_url: String,
    pub client_id: String,
    pub client_secret: Option<SecretString>,
    pub code: SecretString,
    pub redirect_uri: String,
    pub code_verifier: SecretString,
}

impl std::fmt::Debug for OAuth2AuthCodeExchangeRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OAuth2AuthCodeExchangeRequest")
            .field("token_url", &self.token_url)
            .field("client_id", &self.client_id)
            .field("has_client_secret", &self.client_secret.is_some())
            .field("code", &"[REDACTED]")
            .field("redirect_uri", &self.redirect_uri)
            .field("code_verifier", &"[REDACTED]")
            .finish()
    }
}

/// Request parameters for OAuth 2.0 Refresh Token grant.
#[derive(Clone)]
pub struct OAuth2RefreshRequest {
    pub token_url: String,
    pub client_id: String,
    pub client_secret: Option<SecretString>,
    pub refresh_token: SecretString,
    pub scope: Option<String>,
}

impl std::fmt::Debug for OAuth2RefreshRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OAuth2RefreshRequest")
            .field("token_url", &self.token_url)
            .field("client_id", &self.client_id)
            .field("has_client_secret", &self.client_secret.is_some())
            .field("refresh_token", &"[REDACTED]")
            .field("scope", &self.scope)
            .finish()
    }
}

/// Request parameters for OAuth 2.0 Client Credentials grant.
#[derive(Clone)]
pub struct OAuth2ClientCredentialsRequest {
    pub token_url: String,
    pub client_id: String,
    pub client_secret: SecretString,
    pub scope: Option<String>,
    pub audience: Option<String>,
}

impl std::fmt::Debug for OAuth2ClientCredentialsRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OAuth2ClientCredentialsRequest")
            .field("token_url", &self.token_url)
            .field("client_id", &self.client_id)
            .field("client_secret", &"[REDACTED]")
            .field("scope", &self.scope)
            .field("audience", &self.audience)
            .finish()
    }
}

/// Request parameters for RFC 8628 Device Authorization Grant initiation.
#[derive(Debug, Clone)]
pub struct OAuth2DeviceAuthRequest {
    pub device_authorization_url: String,
    pub client_id: String,
    pub scope: Option<String>,
}

/// Response returned by an RFC 8628 device authorization endpoint.
#[derive(Clone, PartialEq, Eq)]
pub struct OAuth2DeviceAuthResponse {
    pub device_code: SecretString,
    pub user_code: String,
    pub verification_uri: String,
    pub verification_uri_complete: Option<String>,
    pub expires_in: u64,
    pub interval: u64,
}

impl std::fmt::Debug for OAuth2DeviceAuthResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OAuth2DeviceAuthResponse")
            .field("device_code", &"[REDACTED]")
            .field("user_code", &self.user_code)
            .field("verification_uri", &self.verification_uri)
            .field("verification_uri_complete", &self.verification_uri_complete)
            .field("expires_in", &self.expires_in)
            .field("interval", &self.interval)
            .finish()
    }
}

/// Request parameters for RFC 8628 Device Token polling.
#[derive(Clone)]
pub struct OAuth2DevicePollRequest {
    pub token_url: String,
    pub client_id: String,
    pub client_secret: Option<SecretString>,
    pub device_code: SecretString,
}

impl std::fmt::Debug for OAuth2DevicePollRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OAuth2DevicePollRequest")
            .field("token_url", &self.token_url)
            .field("client_id", &self.client_id)
            .field("has_client_secret", &self.client_secret.is_some())
            .field("device_code", &"[REDACTED]")
            .finish()
    }
}

/// Result of a single RFC 8628 device token poll attempt.
#[derive(Debug)]
pub enum OAuth2DevicePollOutcome {
    Authorized(OAuth2TokenSet),
    AuthorizationPending,
    SlowDown,
    AccessDenied,
    ExpiredToken,
}

/// Result captured by the local loopback OAuth 2.0 callback server.
#[derive(Clone, PartialEq, Eq)]
pub struct OAuth2CallbackResult {
    pub code: SecretString,
    pub state: String,
}

impl std::fmt::Debug for OAuth2CallbackResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OAuth2CallbackResult")
            .field("code", &"[REDACTED]")
            .field("state", &self.state)
            .finish()
    }
}

#[derive(Deserialize)]
struct RawOAuth2TokenResponse {
    access_token: String,
    #[serde(default = "default_bearer")]
    token_type: String,
    expires_in: Option<u64>,
    refresh_token: Option<String>,
    scope: Option<String>,
    id_token: Option<String>,
}

fn default_bearer() -> String {
    "Bearer".to_owned()
}

#[derive(Deserialize)]
struct RawOAuth2ErrorResponse {
    error: String,
    error_description: Option<String>,
}

#[derive(Deserialize)]
struct RawDeviceAuthResponse {
    device_code: String,
    user_code: String,
    verification_uri: String,
    verification_uri_complete: Option<String>,
    expires_in: u64,
    #[serde(default = "default_device_interval")]
    interval: u64,
}

const fn default_device_interval() -> u64 {
    5
}

fn convert_token_response(raw: RawOAuth2TokenResponse, now: OffsetDateTime) -> OAuth2TokenSet {
    let expires_at = raw.expires_in.and_then(|secs| {
        i64::try_from(secs)
            .ok()
            .and_then(|s| now.checked_add(time::Duration::seconds(s)))
    });
    OAuth2TokenSet {
        access_token: Zeroizing::new(raw.access_token),
        token_type: raw.token_type,
        expires_in: raw.expires_in,
        expires_at,
        refresh_token: raw.refresh_token.map(Zeroizing::new),
        scope: raw.scope,
        id_token: raw.id_token.map(Zeroizing::new),
    }
}

fn validate_oauth2_http_url(raw: &str) -> Result<Url, AuthError> {
    let parsed = Url::parse(raw)?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(AuthError::UnsupportedScheme(parsed.scheme().to_owned()));
    }
    Ok(parsed)
}

pub(crate) async fn post_token_form(
    client: &reqwest::Client,
    token_url: &str,
    form: &[(&str, &str)],
) -> Result<OAuth2TokenSet, AuthError> {
    let validated_url = validate_oauth2_http_url(token_url)?;
    let resp = client
        .post(validated_url)
        .header(reqwest::header::ACCEPT, "application/json")
        .form(form)
        .send()
        .await?;

    let status = resp.status();
    if status.is_success() {
        let raw: RawOAuth2TokenResponse = resp.json().await?;
        Ok(convert_token_response(raw, OffsetDateTime::now_utc()))
    } else {
        if let Ok(err_body) = resp.json::<RawOAuth2ErrorResponse>().await {
            return Err(AuthError::OAuth2Provider {
                error: err_body.error,
                description: err_body.error_description,
            });
        }
        Err(AuthError::HttpStatus(status.as_u16()))
    }
}

/// Exchanges an OAuth 2.0 Authorization Code + PKCE verifier for a token set.
pub async fn exchange_authorization_code(
    client: &reqwest::Client,
    req: &OAuth2AuthCodeExchangeRequest,
) -> Result<OAuth2TokenSet, AuthError> {
    let mut form: Vec<(&str, &str)> = vec![
        ("grant_type", "authorization_code"),
        ("code", req.code.as_str()),
        ("redirect_uri", req.redirect_uri.as_str()),
        ("client_id", req.client_id.as_str()),
        ("code_verifier", req.code_verifier.as_str()),
    ];
    if let Some(secret) = &req.client_secret {
        form.push(("client_secret", secret.as_str()));
    }
    post_token_form(client, &req.token_url, &form).await
}

/// Exchanges a refresh token for a fresh OAuth 2.0 access token.
///
/// Per RFC 6749 §6, if the server omits `refresh_token` in its response, the
/// existing `req.refresh_token` is preserved on the returned `OAuth2TokenSet`.
pub async fn refresh_oauth2_token(
    client: &reqwest::Client,
    req: &OAuth2RefreshRequest,
) -> Result<OAuth2TokenSet, AuthError> {
    let mut form: Vec<(&str, &str)> = vec![
        ("grant_type", "refresh_token"),
        ("refresh_token", req.refresh_token.as_str()),
        ("client_id", req.client_id.as_str()),
    ];
    if let Some(secret) = &req.client_secret {
        form.push(("client_secret", secret.as_str()));
    }
    if let Some(scope) = &req.scope
        && !scope.trim().is_empty()
    {
        form.push(("scope", scope.trim()));
    }
    let mut tokens = post_token_form(client, &req.token_url, &form).await?;
    if tokens.refresh_token.is_none() {
        tokens.refresh_token = Some(req.refresh_token.clone());
    }
    Ok(tokens)
}

/// Acquires an OAuth 2.0 token via the Client Credentials grant (RFC 6749 §4.4).
pub async fn fetch_client_credentials_token(
    client: &reqwest::Client,
    req: &OAuth2ClientCredentialsRequest,
) -> Result<OAuth2TokenSet, AuthError> {
    let mut form: Vec<(&str, &str)> = vec![
        ("grant_type", "client_credentials"),
        ("client_id", req.client_id.as_str()),
        ("client_secret", req.client_secret.as_str()),
    ];
    if let Some(scope) = &req.scope
        && !scope.trim().is_empty()
    {
        form.push(("scope", scope.trim()));
    }
    if let Some(audience) = &req.audience
        && !audience.trim().is_empty()
    {
        form.push(("audience", audience.trim()));
    }
    post_token_form(client, &req.token_url, &form).await
}

/// Initiates an RFC 8628 Device Authorization Grant flow.
pub async fn request_device_code(
    client: &reqwest::Client,
    req: &OAuth2DeviceAuthRequest,
) -> Result<OAuth2DeviceAuthResponse, AuthError> {
    let validated_url = validate_oauth2_http_url(&req.device_authorization_url)?;
    let mut form: Vec<(&str, &str)> = vec![("client_id", req.client_id.as_str())];
    if let Some(scope) = &req.scope
        && !scope.trim().is_empty()
    {
        form.push(("scope", scope.trim()));
    }
    let resp = client
        .post(validated_url)
        .header(reqwest::header::ACCEPT, "application/json")
        .form(&form)
        .send()
        .await?;
    let status = resp.status();
    if status.is_success() {
        let raw: RawDeviceAuthResponse = resp.json().await?;
        Ok(OAuth2DeviceAuthResponse {
            device_code: Zeroizing::new(raw.device_code),
            user_code: raw.user_code,
            verification_uri: raw.verification_uri,
            verification_uri_complete: raw.verification_uri_complete,
            expires_in: raw.expires_in,
            interval: raw.interval.max(1),
        })
    } else {
        if let Ok(err_body) = resp.json::<RawOAuth2ErrorResponse>().await {
            return Err(AuthError::OAuth2Provider {
                error: err_body.error,
                description: err_body.error_description,
            });
        }
        Err(AuthError::HttpStatus(status.as_u16()))
    }
}

/// Performs a single RFC 8628 Device Token poll request.
pub async fn poll_device_token_once(
    client: &reqwest::Client,
    req: &OAuth2DevicePollRequest,
) -> Result<OAuth2DevicePollOutcome, AuthError> {
    let mut form: Vec<(&str, &str)> = vec![
        ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ("device_code", req.device_code.as_str()),
        ("client_id", req.client_id.as_str()),
    ];
    if let Some(secret) = &req.client_secret {
        form.push(("client_secret", secret.as_str()));
    }
    match post_token_form(client, &req.token_url, &form).await {
        Ok(tokens) => Ok(OAuth2DevicePollOutcome::Authorized(tokens)),
        Err(AuthError::OAuth2Provider { error, description }) => match error.as_str() {
            "authorization_pending" => Ok(OAuth2DevicePollOutcome::AuthorizationPending),
            "slow_down" => Ok(OAuth2DevicePollOutcome::SlowDown),
            "access_denied" => Ok(OAuth2DevicePollOutcome::AccessDenied),
            "expired_token" => Ok(OAuth2DevicePollOutcome::ExpiredToken),
            _ => Err(AuthError::OAuth2Provider { error, description }),
        },
        Err(err) => Err(err),
    }
}

/// Polls an RFC 8628 token endpoint until authorization succeeds, is denied/expired,
/// or `timeout` elapses. Increases polling interval on `slow_down` per RFC 8628 §3.5.
pub async fn poll_device_token(
    client: &reqwest::Client,
    req: &OAuth2DevicePollRequest,
    initial_interval: Duration,
    timeout: Duration,
) -> Result<OAuth2TokenSet, AuthError> {
    let deadline = tokio::time::Instant::now() + timeout;
    let mut interval = initial_interval;

    loop {
        let now = tokio::time::Instant::now();
        if now >= deadline {
            return Err(AuthError::Timeout);
        }
        let remaining = deadline.saturating_duration_since(now);
        let outcome = tokio::time::timeout(remaining, poll_device_token_once(client, req))
            .await
            .map_err(|_| AuthError::Timeout)??;
        match outcome {
            OAuth2DevicePollOutcome::Authorized(tokens) => return Ok(tokens),
            OAuth2DevicePollOutcome::AuthorizationPending => {}
            OAuth2DevicePollOutcome::SlowDown => {
                // RFC 8628 §3.5 increases interval; cap step cleanly for both real and fast test intervals.
                let bump = if interval < Duration::from_secs(1) {
                    interval
                } else {
                    Duration::from_secs(5)
                };
                interval = interval.saturating_add(bump);
            }
            OAuth2DevicePollOutcome::AccessDenied => {
                return Err(AuthError::OAuth2Provider {
                    error: "access_denied".to_owned(),
                    description: Some("user denied device authorization".to_owned()),
                });
            }
            OAuth2DevicePollOutcome::ExpiredToken => {
                return Err(AuthError::OAuth2Provider {
                    error: "expired_token".to_owned(),
                    description: Some("device code expired".to_owned()),
                });
            }
        }
        let now = tokio::time::Instant::now();
        if now >= deadline {
            return Err(AuthError::Timeout);
        }
        let sleep_for = interval.min(deadline.saturating_duration_since(now));
        tokio::time::sleep(sleep_for).await;
    }
}

type CallbackResultSender =
    std::sync::Arc<Mutex<Option<oneshot::Sender<Result<OAuth2CallbackResult, AuthError>>>>>;

#[derive(Clone)]
struct CallbackState {
    expected_state: String,
    result_tx: CallbackResultSender,
}

fn callback_html_response(status: StatusCode, body: &'static str) -> Response {
    let mut resp = (status, Html(body)).into_response();
    let headers = resp.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(header::CONNECTION, HeaderValue::from_static("close"));
    resp
}

async fn handle_loopback_callback(
    State(state): State<CallbackState>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Response {
    let received_state = params.get("state").map(String::as_str).unwrap_or_default();
    if !constant_time_eq(received_state.as_bytes(), state.expected_state.as_bytes()) {
        if let Some(tx) = state.result_tx.lock().await.take() {
            let _ = tx.send(Err(AuthError::StateMismatch));
        }
        return callback_html_response(
            StatusCode::BAD_REQUEST,
            "<html><body><h1>OAuth 2.0 state mismatch</h1></body></html>",
        );
    }

    if let Some(err_code) = params.get("error") {
        let description = params.get("error_description").cloned();
        if let Some(tx) = state.result_tx.lock().await.take() {
            let _ = tx.send(Err(AuthError::OAuth2Provider {
                error: err_code.clone(),
                description,
            }));
        }
        return callback_html_response(
            StatusCode::BAD_REQUEST,
            "<html><body><h1>Authorization failed</h1></body></html>",
        );
    }

    let Some(code) = params.get("code").filter(|c| !c.is_empty()) else {
        if let Some(tx) = state.result_tx.lock().await.take() {
            let _ = tx.send(Err(AuthError::MissingField("code".to_owned())));
        }
        return callback_html_response(
            StatusCode::BAD_REQUEST,
            "<html><body><h1>Missing authorization code</h1></body></html>",
        );
    };

    if let Some(tx) = state.result_tx.lock().await.take() {
        let _ = tx.send(Ok(OAuth2CallbackResult {
            code: Zeroizing::new(code.clone()),
            state: received_state.to_owned(),
        }));
    }
    callback_html_response(
        StatusCode::OK,
        "<html><body><h1>Authorization complete. You may close this tab.</h1></body></html>",
    )
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Starts an ephemeral OAuth 2.0 loopback callback server bound strictly to `127.0.0.1:0`.
///
/// Returns `(callback_url, JoinHandle)`. The server validates the `state` CSRF parameter,
/// captures the authorization `code`, and shuts down automatically once a callback arrives
/// or `timeout` expires.
pub async fn listen_oauth2_loopback_callback(
    expected_state: String,
    timeout: Duration,
) -> Result<(String, JoinHandle<Result<OAuth2CallbackResult, AuthError>>), AuthError> {
    if expected_state.trim().is_empty() {
        return Err(AuthError::MissingField("expected_state".to_owned()));
    }

    let addr = SocketAddr::from(([127, 0, 0, 1], 0));
    let listener = TcpListener::bind(addr).await?;
    let local_addr = listener.local_addr()?;
    let callback_url = format!("http://127.0.0.1:{}/callback", local_addr.port());

    let (result_tx, result_rx) = oneshot::channel();
    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();

    let state = CallbackState {
        expected_state,
        result_tx: std::sync::Arc::new(Mutex::new(Some(result_tx))),
    };

    let app = Router::new()
        .route("/callback", get(handle_loopback_callback))
        .with_state(state);

    let server_task = tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                let _ = shutdown_rx.await;
            })
            .await;
    });

    let handle = tokio::spawn(async move {
        let outcome = match tokio::time::timeout(timeout, result_rx).await {
            Ok(Ok(res)) => res,
            Ok(Err(_)) => Err(AuthError::CallbackClosed),
            Err(_) => Err(AuthError::Timeout),
        };
        let _ = shutdown_tx.send(());
        let _ = server_task.await;
        outcome
    });

    Ok((callback_url, handle))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use axum::Form;
    use axum::routing::post;
    use time::macros::datetime;

    use super::*;

    async fn spawn_mock_oauth_server() -> (String, tokio::task::JoinHandle<()>) {
        let poll_counter = Arc::new(AtomicUsize::new(0));
        let poll_counter_for_route = Arc::clone(&poll_counter);

        let app = Router::new()
            .route(
                "/token",
                post(move |Form(params): Form<BTreeMap<String, String>>| {
                    let counter = Arc::clone(&poll_counter_for_route);
                    async move {
                        match params.get("grant_type").map(String::as_str) {
                            Some("authorization_code") => {
                                if params.get("code").map(String::as_str) == Some("valid_code")
                                    && params.contains_key("code_verifier")
                                {
                                    (
                                        StatusCode::OK,
                                        r#"{"access_token":"at_auth_code","token_type":"Bearer","expires_in":3600,"refresh_token":"rt_initial","scope":"read write"}"#,
                                    )
                                } else {
                                    (
                                        StatusCode::BAD_REQUEST,
                                        r#"{"error":"invalid_grant","error_description":"bad code"}"#,
                                    )
                                }
                            }
                            Some("refresh_token") => (
                                StatusCode::OK,
                                r#"{"access_token":"at_refreshed","token_type":"Bearer","expires_in":1800}"#,
                            ),
                            Some("client_credentials") => {
                                if params.get("client_secret").map(String::as_str)
                                    == Some("cc_secret")
                                {
                                    (
                                        StatusCode::OK,
                                        r#"{"access_token":"at_cc","token_type":"Bearer","expires_in":600,"scope":"api:read"}"#,
                                    )
                                } else {
                                    (
                                        StatusCode::UNAUTHORIZED,
                                        r#"{"error":"invalid_client","error_description":"wrong secret"}"#,
                                    )
                                }
                            }
                            Some("urn:ietf:params:oauth:grant-type:device_code") => {
                                let attempt = counter.fetch_add(1, Ordering::SeqCst);
                                match attempt {
                                    0 => (
                                        StatusCode::BAD_REQUEST,
                                        r#"{"error":"authorization_pending"}"#,
                                    ),
                                    1 => (StatusCode::BAD_REQUEST, r#"{"error":"slow_down"}"#),
                                    _ => (
                                        StatusCode::OK,
                                        r#"{"access_token":"at_device","token_type":"Bearer","expires_in":900,"refresh_token":"rt_device"}"#,
                                    ),
                                }
                            }
                            _ => (StatusCode::BAD_REQUEST, r#"{"error":"unsupported_grant_type"}"#),
                        }
                    }
                }),
            )
            .route(
                "/device",
                post(|| async {
                    (
                        StatusCode::OK,
                        r#"{"device_code":"dev_secret_123","user_code":"ABCD-EFGH","verification_uri":"https://auth.test/activate","expires_in":600,"interval":1}"#,
                    )
                }),
            );

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        (format!("http://127.0.0.1:{}", addr.port()), handle)
    }

    #[tokio::test]
    async fn oauth2_auth_code_refresh_client_credentials_and_device_flows() {
        let (base_url, server_handle) = spawn_mock_oauth_server().await;
        let client = reqwest::Client::new();

        // 1. Authorization Code + PKCE exchange
        let tokens = exchange_authorization_code(
            &client,
            &OAuth2AuthCodeExchangeRequest {
                token_url: format!("{base_url}/token"),
                client_id: "radome-cli".to_owned(),
                client_secret: None,
                code: Zeroizing::new("valid_code".to_owned()),
                redirect_uri: "http://127.0.0.1:9999/callback".to_owned(),
                code_verifier: Zeroizing::new("verifier_123".to_owned()),
            },
        )
        .await
        .unwrap();
        assert_eq!(tokens.access_token.as_str(), "at_auth_code");
        assert_eq!(
            tokens.refresh_token.as_deref().map(String::as_str),
            Some("rt_initial")
        );
        let debug_tokens = format!("{tokens:?}");
        assert!(!debug_tokens.contains("at_auth_code"));
        assert!(!debug_tokens.contains("rt_initial"));

        // 2. Refresh token preserves existing refresh_token if unrotated
        let refreshed = refresh_oauth2_token(
            &client,
            &OAuth2RefreshRequest {
                token_url: format!("{base_url}/token"),
                client_id: "radome-cli".to_owned(),
                client_secret: None,
                refresh_token: tokens.refresh_token.clone().unwrap(),
                scope: Some("read".to_owned()),
            },
        )
        .await
        .unwrap();
        assert_eq!(refreshed.access_token.as_str(), "at_refreshed");
        assert_eq!(
            refreshed.refresh_token.as_deref().map(String::as_str),
            Some("rt_initial")
        );

        // 3. Client credentials flow
        let cc = fetch_client_credentials_token(
            &client,
            &OAuth2ClientCredentialsRequest {
                token_url: format!("{base_url}/token"),
                client_id: "svc".to_owned(),
                client_secret: Zeroizing::new("cc_secret".to_owned()),
                scope: Some("api:read".to_owned()),
                audience: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(cc.access_token.as_str(), "at_cc");

        // 4. Device Authorization Grant (initiate + poll through pending & slow_down)
        let device = request_device_code(
            &client,
            &OAuth2DeviceAuthRequest {
                device_authorization_url: format!("{base_url}/device"),
                client_id: "radome-cli".to_owned(),
                scope: Some("openid".to_owned()),
            },
        )
        .await
        .unwrap();
        assert_eq!(device.user_code, "ABCD-EFGH");
        assert!(!format!("{device:?}").contains("dev_secret_123"));

        let dev_tokens = poll_device_token(
            &client,
            &OAuth2DevicePollRequest {
                token_url: format!("{base_url}/token"),
                client_id: "radome-cli".to_owned(),
                client_secret: None,
                device_code: device.device_code,
            },
            Duration::from_millis(10),
            Duration::from_secs(5),
        )
        .await
        .unwrap();
        assert_eq!(dev_tokens.access_token.as_str(), "at_device");

        server_handle.abort();
    }

    #[tokio::test]
    async fn loopback_callback_accepts_valid_state_rejects_csrf_and_times_out() {
        let client = reqwest::Client::new();

        // Valid state callback
        let (url, handle) =
            listen_oauth2_loopback_callback("csrf_state_123".to_owned(), Duration::from_secs(5))
                .await
                .unwrap();
        assert!(url.starts_with("http://127.0.0.1:"));
        let resp = client
            .get(format!("{url}?code=auth_code_999&state=csrf_state_123"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(
            resp.headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("no-store")
        );
        let result = handle.await.unwrap().unwrap();
        assert_eq!(result.code.as_str(), "auth_code_999");
        assert_eq!(result.state, "csrf_state_123");
        assert!(!format!("{result:?}").contains("auth_code_999"));

        // CSRF state mismatch rejected with 400 + StateMismatch
        let (url2, handle2) =
            listen_oauth2_loopback_callback("expected_state".to_owned(), Duration::from_secs(5))
                .await
                .unwrap();
        let resp2 = client
            .get(format!("{url2}?code=stolen&state=wrong_state"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp2.status(), StatusCode::BAD_REQUEST);
        assert!(matches!(
            handle2.await.unwrap(),
            Err(AuthError::StateMismatch)
        ));

        // Timeout cleanly aborts listener
        let (_url3, handle3) =
            listen_oauth2_loopback_callback("timeout_state".to_owned(), Duration::from_millis(40))
                .await
                .unwrap();
        assert!(matches!(handle3.await.unwrap(), Err(AuthError::Timeout)));
    }

    #[test]
    fn token_expiration_checks_leeway() {
        let now = datetime!(2026-12-20 12:00:00 UTC);
        let token = OAuth2TokenSet {
            access_token: Zeroizing::new("tok".to_owned()),
            token_type: "Bearer".to_owned(),
            expires_in: Some(60),
            expires_at: Some(datetime!(2026-12-20 12:01:00 UTC)),
            refresh_token: None,
            scope: None,
            id_token: None,
        };
        assert!(!is_token_expired(&token, now, 30));
        assert!(is_token_expired(&token, now, 60));
        assert!(is_token_expired(
            &token,
            datetime!(2026-12-20 12:02:00 UTC),
            0
        ));
    }

    #[tokio::test]
    async fn oauth2_rejects_non_http_url_schemes_and_enforces_poll_timeout() {
        let client = reqwest::Client::new();
        let cc_err = fetch_client_credentials_token(
            &client,
            &OAuth2ClientCredentialsRequest {
                token_url: "file:///etc/passwd".to_owned(),
                client_id: "svc".to_owned(),
                client_secret: Zeroizing::new("secret".to_owned()),
                scope: None,
                audience: None,
            },
        )
        .await
        .unwrap_err();
        assert!(matches!(cc_err, AuthError::UnsupportedScheme(ref s) if s == "file"));

        let dev_err = request_device_code(
            &client,
            &OAuth2DeviceAuthRequest {
                device_authorization_url: "ftp://auth.example/device".to_owned(),
                client_id: "cli".to_owned(),
                scope: None,
            },
        )
        .await
        .unwrap_err();
        assert!(matches!(dev_err, AuthError::UnsupportedScheme(ref s) if s == "ftp"));

        // Stalled HTTP token endpoint must be aborted by `poll_device_token`'s timeout.
        let slow_app = Router::new().route(
            "/slow-token",
            post(|| async {
                tokio::time::sleep(Duration::from_secs(5)).await;
                (StatusCode::OK, r#"{"access_token":"too_late"}"#)
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, slow_app).await;
        });

        let poll_err = poll_device_token(
            &client,
            &OAuth2DevicePollRequest {
                token_url: format!("http://127.0.0.1:{}/slow-token", addr.port()),
                client_id: "cli".to_owned(),
                client_secret: None,
                device_code: Zeroizing::new("dev_123".to_owned()),
            },
            Duration::from_millis(10),
            Duration::from_millis(80),
        )
        .await
        .unwrap_err();
        assert!(matches!(poll_err, AuthError::Timeout));
        server.abort();
    }
}
