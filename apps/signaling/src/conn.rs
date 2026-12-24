//! One signaling WebSocket.
//!
//! The first message must be `Advertise`. A text frame, oversize payload,
//! decode failure, missing body, or wrong protocol version closes the socket.

use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Instant;

use futures_util::{SinkExt, StreamExt};
use metrics::{counter, gauge, histogram};
use prost::Message;
use protocol::PROTOCOL_VERSION;
use protocol::frame::check_signaling_payload;
use protocol::v1::{
    AdvertiseOk, AdvertiseReject, AdvertiseRejectReason, Envelope, PeerList, envelope,
};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader, ReadBuf};
use tokio::net::TcpStream;
use tokio::sync::Mutex;
use tokio::sync::mpsc;
use tokio_tungstenite::accept_async;
use tokio_tungstenite::tungstenite::Message as WsMessage;

use crate::room::{AdmitError, PeerKey, Rooms};

const MAX_HANDSHAKE_HEADERS: usize = 16 * 1024;
const UPGRADE_REQUIRED_BODY: &str = "This endpoint only accepts WebSocket connections.\n";
const REQUEST_HEADERS_TOO_LARGE_BODY: &str = "Request headers are too large.\n";

enum RequestKind {
    WebSocket,
    UpgradeRequired,
    HeadersTooLarge,
}

/// Accept one client, serve it until close, then drop its advertisement.
pub(crate) async fn serve_connection(
    stream: TcpStream,
    rooms: Arc<Mutex<Rooms>>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let mut stream = BufReader::new(stream);
    let Some((kind, request)) = request_kind(&mut stream).await? else {
        return Ok(());
    };
    match kind {
        RequestKind::WebSocket => {}
        RequestKind::UpgradeRequired => {
            write_error_response(
                &mut stream,
                "426 Upgrade Required",
                UPGRADE_REQUIRED_BODY,
                true,
            )
            .await?;
            return Ok(());
        }
        RequestKind::HeadersTooLarge => {
            write_error_response(
                &mut stream,
                "431 Request Header Fields Too Large",
                REQUEST_HEADERS_TOO_LARGE_BODY,
                false,
            )
            .await?;
            return Ok(());
        }
    }

    let stream = PrefixedStream {
        prefix: request,
        prefix_position: 0,
        inner: stream,
    };
    let socket = accept_async(stream).await?;
    let _connection_metrics = ConnectionMetrics::new();
    let (mut write, mut read) = socket.split();
    let (tx, mut rx) = mpsc::unbounded_channel::<Vec<u8>>();
    let conn_id = rooms.lock().await.alloc_conn();
    tracing::debug!(connection_id = conn_id, "WebSocket connection opened");
    let mut msg_id = 1u64;
    let mut admitted = false;

    let writer = tokio::spawn(async move {
        while let Some(bytes) = rx.recv().await {
            if write.send(WsMessage::Binary(bytes.into())).await.is_err() {
                break;
            }
        }
        let _ = write.close().await;
    });

    let result = async {
        while let Some(frame) = read.next().await {
            match frame? {
                WsMessage::Binary(bytes) => {
                    if !handle_binary(&rooms, conn_id, &tx, &mut msg_id, &mut admitted, &bytes)
                        .await
                    {
                        break;
                    }
                }
                WsMessage::Text(_) | WsMessage::Close(_) => break,
                WsMessage::Ping(_) | WsMessage::Pong(_) | WsMessage::Frame(_) => {}
            }
        }
        Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
    }
    .await;

    let removed_peers = rooms.lock().await.remove_conn(conn_id);
    for _ in 0..removed_peers {
        gauge!("signaling_active_peers").decrement(1.0);
    }
    drop(tx);
    let _ = writer.await;
    tracing::debug!(connection_id = conn_id, "WebSocket connection closed");
    result
}

async fn request_kind(
    stream: &mut BufReader<TcpStream>,
) -> io::Result<Option<(RequestKind, Vec<u8>)>> {
    let mut request = Vec::new();
    loop {
        let available = stream.fill_buf().await?;
        if available.is_empty() {
            return Ok(None);
        }

        let remaining_limit = MAX_HANDSHAKE_HEADERS + 1 - request.len();
        let length = available.len().min(remaining_limit);
        request.extend_from_slice(&available[..length]);
        stream.consume(length);

        let Some(header_end) = request.windows(4).position(|window| window == b"\r\n\r\n") else {
            if request.len() > MAX_HANDSHAKE_HEADERS {
                return Ok(Some((RequestKind::HeadersTooLarge, request)));
            }
            continue;
        };
        let header_length = header_end + 4;
        if header_length > MAX_HANDSHAKE_HEADERS {
            return Ok(Some((RequestKind::HeadersTooLarge, request)));
        }

        let request_text = String::from_utf8_lossy(&request[..header_length]);
        let mut lines = request_text.lines();
        let is_get = lines
            .next()
            .and_then(|line| line.split_ascii_whitespace().next())
            == Some("GET");
        let mut connection_upgrade = false;
        let mut websocket_upgrade = false;

        for line in lines {
            if let Some((name, value)) = line.trim_end_matches('\r').split_once(':') {
                if name.eq_ignore_ascii_case("connection") {
                    connection_upgrade |= value
                        .split(',')
                        .any(|token| token.trim().eq_ignore_ascii_case("upgrade"));
                } else if name.eq_ignore_ascii_case("upgrade") {
                    websocket_upgrade |= value.trim().eq_ignore_ascii_case("websocket");
                }
            }
        }

        let kind = if is_get && connection_upgrade && websocket_upgrade {
            RequestKind::WebSocket
        } else {
            RequestKind::UpgradeRequired
        };
        return Ok(Some((kind, request)));
    }
}

async fn write_error_response(
    stream: &mut BufReader<TcpStream>,
    status: &str,
    body: &str,
    upgrade_required: bool,
) -> std::io::Result<()> {
    let upgrade_header = if upgrade_required {
        "Upgrade: websocket\r\n"
    } else {
        ""
    };
    let response = format!(
        "HTTP/1.1 {status}\r\nConnection: close\r\n{upgrade_header}\
         Content-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    stream.get_mut().write_all(response.as_bytes()).await?;
    stream.get_mut().flush().await
}

struct PrefixedStream {
    prefix: Vec<u8>,
    prefix_position: usize,
    inner: BufReader<TcpStream>,
}

impl AsyncRead for PrefixedStream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let remaining = &this.prefix[this.prefix_position..];
        if remaining.is_empty() {
            Pin::new(&mut this.inner).poll_read(cx, buf)
        } else {
            let length = remaining.len().min(buf.remaining());
            buf.put_slice(&remaining[..length]);
            this.prefix_position += length;
            Poll::Ready(Ok(()))
        }
    }
}

impl AsyncWrite for PrefixedStream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(self.get_mut().inner.get_mut()).poll_write(cx, buf)
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(self.get_mut().inner.get_mut()).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(self.get_mut().inner.get_mut()).poll_shutdown(cx)
    }
}

struct ConnectionMetrics {
    started_at: Instant,
}

impl ConnectionMetrics {
    fn new() -> Self {
        counter!("signaling_websocket_connections_total").increment(1);
        gauge!("signaling_active_websocket_connections").increment(1.0);
        Self {
            started_at: Instant::now(),
        }
    }
}

impl Drop for ConnectionMetrics {
    fn drop(&mut self) {
        gauge!("signaling_active_websocket_connections").decrement(1.0);
        histogram!("signaling_websocket_connection_duration_seconds")
            .record(self.started_at.elapsed().as_secs_f64());
    }
}

/// Handle one binary envelope.
///
/// Returns `false` when the socket should close. After a TTL expiry the same
/// connection may `Advertise` again and be re-admitted.
#[allow(clippy::too_many_lines)] // one match over the signaling bodies
async fn handle_binary(
    rooms: &Arc<Mutex<Rooms>>,
    conn_id: u64,
    tx: &mpsc::UnboundedSender<Vec<u8>>,
    msg_id: &mut u64,
    admitted: &mut bool,
    bytes: &[u8],
) -> bool {
    if check_signaling_payload(bytes).is_err() {
        return false;
    }
    let Ok(envelope) = Envelope::decode(bytes) else {
        return false;
    };
    if envelope.version != PROTOCOL_VERSION {
        return false;
    }
    let Some(body) = envelope.body else {
        return false;
    };

    let message_type = match &body {
        envelope::Body::Advertise(_) => "advertise",
        envelope::Body::ListPeers(_) => "list_peers",
        envelope::Body::Dial(_) => "dial",
        envelope::Body::AcceptDial(_) => "accept_dial",
        envelope::Body::RejectDial(_) => "reject_dial",
        envelope::Body::Candidate(_) => "candidate",
        envelope::Body::Finish(_) => "finish",
        envelope::Body::HandshakeError(_) => "handshake_error",
        _ => "other",
    };
    let message_category = match message_type {
        "advertise" => "advertise",
        "list_peers" => "list_peers",
        "dial" | "accept_dial" | "reject_dial" | "candidate" | "finish" | "handshake_error" => {
            "forwarded"
        }
        _ => "other",
    };
    tracing::debug!(
        connection_id = conn_id,
        message_type,
        "client sent signaling message"
    );
    counter!(
        "signaling_messages_received_total",
        "type" => message_category
    )
    .increment(1);

    if !*admitted {
        return match body {
            envelope::Body::Advertise(advertise) => {
                admit(
                    rooms,
                    conn_id,
                    tx,
                    msg_id,
                    admitted,
                    envelope.from,
                    advertise,
                )
                .await
            }
            _ => false,
        };
    }

    let location = rooms.lock().await.room_of(conn_id);
    let Some((room_id, peer_id)) = location else {
        return match body {
            envelope::Body::Advertise(advertise) => {
                admit(
                    rooms,
                    conn_id,
                    tx,
                    msg_id,
                    admitted,
                    envelope.from,
                    advertise,
                )
                .await
            }
            _ => false,
        };
    };
    if envelope.from.as_slice() != peer_id {
        return true;
    }

    match body {
        envelope::Body::Advertise(advertise) => {
            if advertise.room_id != room_id {
                return true;
            }
            let Some(advertised) = parse_key(&advertise.peer_id) else {
                return true;
            };
            let Some(public_key) = parse_key(&advertise.public_key) else {
                return true;
            };
            if advertised != peer_id {
                return true;
            }
            let advertisement = rooms.lock().await.advertise(
                conn_id,
                &room_id,
                advertised,
                public_key,
                tx.clone(),
                std::time::Instant::now(),
            );
            match advertisement {
                Ok(true) => {
                    gauge!("signaling_active_peers").increment(1.0);
                    tracing::info!(connection_id = conn_id, "client advertised");
                }
                Ok(false) => {
                    tracing::debug!(connection_id = conn_id, "client refreshed advertisement");
                }
                Err(error) => {
                    tracing::warn!(
                        connection_id = conn_id,
                        error = ?error,
                        "client advertisement refresh was rejected"
                    );
                }
            }
            true
        }
        envelope::Body::ListPeers(list) => {
            if list.room_id != room_id {
                return true;
            }
            let peers = rooms.lock().await.list(&room_id, peer_id);
            counter!("signaling_peer_list_requests_total").increment(1);
            send_server(
                tx,
                msg_id,
                &peer_id,
                envelope::Body::PeerList(PeerList { peers }),
            );
            true
        }
        envelope::Body::Dial(_)
        | envelope::Body::AcceptDial(_)
        | envelope::Body::RejectDial(_)
        | envelope::Body::Candidate(_)
        | envelope::Body::Finish(_)
        | envelope::Body::HandshakeError(_) => {
            let Some(to) = parse_key(&envelope.to) else {
                return true;
            };
            let delivered = rooms
                .lock()
                .await
                .forward(&room_id, peer_id, to, bytes.to_vec());
            counter!(
                "signaling_messages_forwarded_total",
                "result" => if delivered { "delivered" } else { "unavailable" }
            )
            .increment(1);
            true
        }
        _ => true,
    }
}

/// Validate the first `Advertise`, admit or reject the peer, and reply.
///
/// Returns `false` after `AdvertiseReject` so the caller closes the socket.
async fn admit(
    rooms: &Arc<Mutex<Rooms>>,
    conn_id: u64,
    tx: &mpsc::UnboundedSender<Vec<u8>>,
    msg_id: &mut u64,
    admitted: &mut bool,
    from: Vec<u8>,
    advertise: protocol::v1::Advertise,
) -> bool {
    let Some(peer_id) = parse_key(&advertise.peer_id) else {
        reject(
            tx,
            msg_id,
            &from,
            AdvertiseRejectReason::AdvertiseRejectBadKey,
        );
        return false;
    };
    let Some(public_key) = parse_key(&advertise.public_key) else {
        reject(
            tx,
            msg_id,
            &peer_id,
            AdvertiseRejectReason::AdvertiseRejectBadKey,
        );
        return false;
    };
    if from.as_slice() != peer_id || peer_id != public_key {
        reject(
            tx,
            msg_id,
            &peer_id,
            AdvertiseRejectReason::AdvertiseRejectBadKey,
        );
        return false;
    }

    match rooms.lock().await.advertise(
        conn_id,
        &advertise.room_id,
        peer_id,
        public_key,
        tx.clone(),
        std::time::Instant::now(),
    ) {
        Ok(new_peer) => {
            *admitted = true;
            counter!("signaling_admissions_total").increment(1);
            if new_peer {
                gauge!("signaling_active_peers").increment(1.0);
                tracing::info!(connection_id = conn_id, "client advertised");
            } else {
                tracing::debug!(connection_id = conn_id, "client refreshed advertisement");
            }
            send_server(
                tx,
                msg_id,
                &peer_id,
                envelope::Body::AdvertiseOk(AdvertiseOk {
                    room_id: advertise.room_id,
                }),
            );
            true
        }
        Err(AdmitError::BadKey) => {
            reject(
                tx,
                msg_id,
                &peer_id,
                AdvertiseRejectReason::AdvertiseRejectBadKey,
            );
            false
        }
        Err(AdmitError::RoomFull) => {
            reject(
                tx,
                msg_id,
                &peer_id,
                AdvertiseRejectReason::AdvertiseRejectRoomFull,
            );
            false
        }
        Err(AdmitError::DuplicatePeer) => {
            reject(
                tx,
                msg_id,
                &peer_id,
                AdvertiseRejectReason::AdvertiseRejectDuplicatePeer,
            );
            false
        }
    }
}

/// Parse a 32-byte peer id or public key.
fn parse_key(bytes: &[u8]) -> Option<PeerKey> {
    bytes.try_into().ok()
}

/// Send `AdvertiseReject` to `to`.
fn reject(
    tx: &mpsc::UnboundedSender<Vec<u8>>,
    msg_id: &mut u64,
    to: &[u8],
    reason: AdvertiseRejectReason,
) {
    let reason_label = match reason {
        AdvertiseRejectReason::AdvertiseRejectBadKey => "bad_key",
        AdvertiseRejectReason::AdvertiseRejectRoomFull => "room_full",
        AdvertiseRejectReason::AdvertiseRejectDuplicatePeer => "duplicate_peer",
        AdvertiseRejectReason::AdvertiseRejectUnknown => "unknown",
    };
    counter!(
        "signaling_admission_rejections_total",
        "reason" => reason_label
    )
    .increment(1);
    send_server(
        tx,
        msg_id,
        to,
        envelope::Body::AdvertiseReject(AdvertiseReject {
            reason: reason as i32,
        }),
    );
}

/// Encode a server-originated envelope with empty `from` and queue it.
fn send_server(
    tx: &mpsc::UnboundedSender<Vec<u8>>,
    msg_id: &mut u64,
    to: &[u8],
    body: envelope::Body,
) {
    let envelope = Envelope {
        version: PROTOCOL_VERSION,
        from: Vec::new(),
        to: to.to_vec(),
        msg_id: *msg_id,
        signature: Vec::new(),
        body: Some(body),
    };
    *msg_id = msg_id.saturating_add(1);
    let _ = tx.send(envelope.encode_to_vec());
}
