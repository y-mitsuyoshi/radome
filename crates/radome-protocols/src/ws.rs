//! Async WebSocket client (`ws://` / `wss://`) built on `tokio-tungstenite 0.30` (Milestone 3).

use std::collections::VecDeque;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures_util::{SinkExt as _, StreamExt as _};
use serde::{Deserialize, Serialize};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::tungstenite::http::header::{HeaderName, HeaderValue};
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};
use url::Url;

use crate::{CONNECT_TIMEOUT, ProtocolError, ensure_rustls_crypto_provider};

/// Default upper bound on stored frame history entries per WebSocket session.
pub const DEFAULT_WS_MAX_HISTORY: usize = 1_000;

/// Frame direction relative to the client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WsDirection {
    Sent,
    Received,
}

/// WebSocket frame kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WsFrameKind {
    Text,
    Binary,
    Ping,
    Pong,
    Close,
}

/// Timestamped WebSocket frame entry recorded in bounded session history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WsFrameRecord {
    pub direction: WsDirection,
    pub kind: WsFrameKind,
    pub timestamp_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bytes: Vec<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub close_code: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub close_reason: Option<String>,
}

/// Async WebSocket client with custom upgrade headers, typed frame operations,
/// clean close with reason, and bounded message history.
pub struct WsClient {
    url: String,
    stream: WebSocketStream<MaybeTlsStream<TcpStream>>,
    history: VecDeque<WsFrameRecord>,
    max_history: usize,
}

impl std::fmt::Debug for WsClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WsClient")
            .field("url", &self.url)
            .field("history_len", &self.history.len())
            .field("max_history", &self.max_history)
            .finish_non_exhaustive()
    }
}

impl WsClient {
    /// Connects to a `ws://` or `wss://` endpoint with optional custom headers
    /// and [`DEFAULT_WS_MAX_HISTORY`] bounded history capacity.
    pub async fn connect(url: &str, headers: &[(String, String)]) -> Result<Self, ProtocolError> {
        Self::connect_with_history_limit(url, headers, DEFAULT_WS_MAX_HISTORY).await
    }

    /// Connects to a `ws://` or `wss://` endpoint with a custom bounded history cap.
    pub async fn connect_with_history_limit(
        url: &str,
        headers: &[(String, String)],
        max_history: usize,
    ) -> Result<Self, ProtocolError> {
        let parsed = Url::parse(url)?;
        match parsed.scheme() {
            "ws" | "wss" => {}
            other => return Err(ProtocolError::UnsupportedScheme(other.to_owned())),
        }

        if parsed.scheme() == "wss" {
            ensure_rustls_crypto_provider();
        }

        let mut request = url
            .into_client_request()
            .map_err(|err| ProtocolError::WebSocket(err.to_string()))?;

        for (name, value) in headers {
            let header_name = HeaderName::from_bytes(name.as_bytes())
                .map_err(|_| ProtocolError::InvalidHeaderName(name.clone()))?;
            let header_value = HeaderValue::from_str(value)
                .map_err(|_| ProtocolError::InvalidHeaderValue(name.clone()))?;
            request.headers_mut().append(header_name, header_value);
        }

        let (stream, _resp) = tokio::time::timeout(CONNECT_TIMEOUT, connect_async(request))
            .await
            .map_err(|_| ProtocolError::Timeout("WebSocket connection timed out".to_owned()))?
            .map_err(|err| ProtocolError::WebSocket(err.to_string()))?;

        Ok(Self {
            url: url.to_owned(),
            stream,
            history: VecDeque::with_capacity(max_history.min(256)),
            max_history,
        })
    }

    /// Sends a UTF-8 text frame and records it in bounded history.
    pub async fn send_text(
        &mut self,
        text: impl Into<String>,
    ) -> Result<WsFrameRecord, ProtocolError> {
        let text = text.into();
        self.stream
            .send(Message::text(text.clone()))
            .await
            .map_err(|err| ProtocolError::WebSocket(err.to_string()))?;

        let record = WsFrameRecord {
            direction: WsDirection::Sent,
            kind: WsFrameKind::Text,
            timestamp_ms: now_unix_ms(),
            text: Some(text),
            bytes: Vec::new(),
            close_code: None,
            close_reason: None,
        };
        self.push_history(record.clone());
        Ok(record)
    }

    /// Sends a binary frame and records it in bounded history.
    pub async fn send_binary(&mut self, data: Vec<u8>) -> Result<WsFrameRecord, ProtocolError> {
        self.stream
            .send(Message::binary(data.clone()))
            .await
            .map_err(|err| ProtocolError::WebSocket(err.to_string()))?;

        let record = WsFrameRecord {
            direction: WsDirection::Sent,
            kind: WsFrameKind::Binary,
            timestamp_ms: now_unix_ms(),
            text: None,
            bytes: data,
            close_code: None,
            close_reason: None,
        };
        self.push_history(record.clone());
        Ok(record)
    }

    /// Sends a ping frame (payload must be <= 125 bytes per RFC 6455) and records it.
    pub async fn send_ping(&mut self, payload: Vec<u8>) -> Result<WsFrameRecord, ProtocolError> {
        if payload.len() > 125 {
            return Err(ProtocolError::WebSocket(
                "WebSocket ping payload exceeds RFC 6455 125-byte limit".to_owned(),
            ));
        }
        self.stream
            .send(Message::Ping(payload.clone().into()))
            .await
            .map_err(|err| ProtocolError::WebSocket(err.to_string()))?;

        let record = WsFrameRecord {
            direction: WsDirection::Sent,
            kind: WsFrameKind::Ping,
            timestamp_ms: now_unix_ms(),
            text: None,
            bytes: payload,
            close_code: None,
            close_reason: None,
        };
        self.push_history(record.clone());
        Ok(record)
    }

    /// Receives the next WebSocket frame, recording it in bounded history.
    /// Returns `Ok(None)` when the underlying stream ends cleanly.
    pub async fn recv_frame(&mut self) -> Result<Option<WsFrameRecord>, ProtocolError> {
        loop {
            let Some(next) = self.stream.next().await else {
                return Ok(None);
            };
            let msg = next.map_err(|err| ProtocolError::WebSocket(err.to_string()))?;
            if let Some(record) = self.record_incoming(msg) {
                return Ok(Some(record));
            }
        }
    }

    /// Receives the next WebSocket frame with a timeout.
    pub async fn recv_frame_timeout(
        &mut self,
        timeout: Duration,
    ) -> Result<Option<WsFrameRecord>, ProtocolError> {
        tokio::time::timeout(timeout, self.recv_frame())
            .await
            .map_err(|_| ProtocolError::Timeout("WebSocket frame receive timed out".to_owned()))?
    }

    /// Sends a clean close frame with RFC 6455 status code (e.g. `1000` normal closure)
    /// and reason, then closes the sink.
    pub async fn close_with_reason(
        &mut self,
        code: u16,
        reason: impl Into<String>,
    ) -> Result<WsFrameRecord, ProtocolError> {
        let reason = reason.into();
        let frame = CloseFrame {
            code: CloseCode::from(code),
            reason: reason.clone().into(),
        };
        self.stream
            .send(Message::Close(Some(frame)))
            .await
            .map_err(|err| ProtocolError::WebSocket(err.to_string()))?;
        let _ = self.stream.close(None).await;

        let record = WsFrameRecord {
            direction: WsDirection::Sent,
            kind: WsFrameKind::Close,
            timestamp_ms: now_unix_ms(),
            text: None,
            bytes: Vec::new(),
            close_code: Some(code),
            close_reason: Some(reason),
        };
        self.push_history(record.clone());
        Ok(record)
    }

    /// Returns the bounded message history in chronological order.
    pub fn history(&self) -> &VecDeque<WsFrameRecord> {
        &self.history
    }

    /// Returns the configured maximum history length.
    pub const fn max_history(&self) -> usize {
        self.max_history
    }

    fn record_incoming(&mut self, msg: Message) -> Option<WsFrameRecord> {
        let record = match msg {
            Message::Text(text) => WsFrameRecord {
                direction: WsDirection::Received,
                kind: WsFrameKind::Text,
                timestamp_ms: now_unix_ms(),
                text: Some(text.to_string()),
                bytes: Vec::new(),
                close_code: None,
                close_reason: None,
            },
            Message::Binary(bytes) => WsFrameRecord {
                direction: WsDirection::Received,
                kind: WsFrameKind::Binary,
                timestamp_ms: now_unix_ms(),
                text: None,
                bytes: bytes.to_vec(),
                close_code: None,
                close_reason: None,
            },
            Message::Ping(bytes) => WsFrameRecord {
                direction: WsDirection::Received,
                kind: WsFrameKind::Ping,
                timestamp_ms: now_unix_ms(),
                text: None,
                bytes: bytes.to_vec(),
                close_code: None,
                close_reason: None,
            },
            Message::Pong(bytes) => WsFrameRecord {
                direction: WsDirection::Received,
                kind: WsFrameKind::Pong,
                timestamp_ms: now_unix_ms(),
                text: None,
                bytes: bytes.to_vec(),
                close_code: None,
                close_reason: None,
            },
            Message::Close(frame) => {
                let (close_code, close_reason) = frame.map_or((None, None), |cf| {
                    (Some(u16::from(cf.code)), Some(cf.reason.to_string()))
                });
                WsFrameRecord {
                    direction: WsDirection::Received,
                    kind: WsFrameKind::Close,
                    timestamp_ms: now_unix_ms(),
                    text: None,
                    bytes: Vec::new(),
                    close_code,
                    close_reason,
                }
            }
            Message::Frame(_) => return None,
        };
        self.push_history(record.clone());
        Some(record)
    }

    fn push_history(&mut self, record: WsFrameRecord) {
        if self.max_history == 0 {
            return;
        }
        while self.history.len() >= self.max_history {
            self.history.pop_front();
        }
        self.history.push_back(record);
    }
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|dur| u64::try_from(dur.as_millis()).ok())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use tokio::net::TcpListener;
    use tokio_tungstenite::accept_hdr_async;
    use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};

    use super::*;

    #[tokio::test]
    async fn ws_client_rejects_non_ws_schemes() {
        let err = WsClient::connect("http://127.0.0.1:1/ws", &[])
            .await
            .unwrap_err();
        assert!(matches!(err, ProtocolError::UnsupportedScheme(ref s) if s == "http"));
    }

    #[tokio::test]
    async fn ws_client_echo_text_binary_ping_close_and_bounded_history() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server = tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut seen_header = false;
            let mut ws = accept_hdr_async(tcp, |req: &Request, resp: Response| {
                if let Some(val) = req.headers().get("x-radome-ws")
                    && val == "hello-ws"
                {
                    seen_header = true;
                }
                Ok(resp)
            })
            .await
            .unwrap();

            assert!(seen_header, "server must observe custom upgrade header");

            let mut received_close_reason = None;
            while let Some(Ok(msg)) = ws.next().await {
                match msg {
                    Message::Text(text) => {
                        ws.send(Message::text(format!("echo:{text}")))
                            .await
                            .unwrap();
                    }
                    Message::Binary(bin) => {
                        ws.send(Message::binary(bin)).await.unwrap();
                    }
                    Message::Ping(payload) => {
                        ws.send(Message::Pong(payload)).await.unwrap();
                    }
                    Message::Close(frame) => {
                        received_close_reason =
                            frame.map(|f| (u16::from(f.code), f.reason.to_string()));
                        break;
                    }
                    _ => {}
                }
            }
            received_close_reason
        });

        let mut client = WsClient::connect_with_history_limit(
            &format!("ws://{addr}/socket"),
            &[("X-Radome-Ws".to_owned(), "hello-ws".to_owned())],
            4,
        )
        .await
        .unwrap();

        let sent_text = client.send_text("ping-text").await.unwrap();
        assert_eq!(sent_text.direction, WsDirection::Sent);
        assert_eq!(sent_text.kind, WsFrameKind::Text);
        assert!(sent_text.timestamp_ms > 0);

        let recv_text = client
            .recv_frame_timeout(Duration::from_secs(3))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(recv_text.direction, WsDirection::Received);
        assert_eq!(recv_text.kind, WsFrameKind::Text);
        assert_eq!(recv_text.text.as_deref(), Some("echo:ping-text"));

        client.send_binary(vec![1, 2, 3, 4]).await.unwrap();
        let recv_bin = client
            .recv_frame_timeout(Duration::from_secs(3))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(recv_bin.kind, WsFrameKind::Binary);
        assert_eq!(recv_bin.bytes, vec![1, 2, 3, 4]);

        client.send_ping(b"hi".to_vec()).await.unwrap();
        let recv_pong = client
            .recv_frame_timeout(Duration::from_secs(3))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(recv_pong.kind, WsFrameKind::Pong);
        assert_eq!(recv_pong.bytes, b"hi");

        let close_rec = client.close_with_reason(1000, "client done").await.unwrap();
        assert_eq!(close_rec.kind, WsFrameKind::Close);
        assert_eq!(close_rec.close_code, Some(1000));
        assert_eq!(close_rec.close_reason.as_deref(), Some("client done"));

        // History must be strictly capped at 4 frames (oldest evicted).
        assert_eq!(client.history().len(), 4);
        assert_eq!(client.history().back().unwrap().kind, WsFrameKind::Close);

        let server_close = server.await.unwrap();
        assert_eq!(server_close, Some((1000, "client done".to_owned())));
    }
}
