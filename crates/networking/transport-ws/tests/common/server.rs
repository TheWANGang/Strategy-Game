//! A server that behaves as the scenarios need. The path chooses how:
//!
//! - `/echo` sends everything back.
//! - `/greet` sends a message at once.
//! - `/tally/NAME` counts messages, and `/slow/NAME` starts doing so after two seconds.
//!   `/count/NAME` tells the count.
//! - `/bye` closes after one message, and `/lost` drops the connection.
//! - `/text` and `/huge` send what a client does not accept, then echo.
//! - `/mute` never reads anything, so it never answers a close.
//! - `/refuse` refuses to connect, and `/hang` does not answer at all.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::sleep;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::StatusCode;

type Counts = Arc<Mutex<HashMap<String, u32>>>;

/// Serve until the runtime stops.
pub async fn serve(listener: TcpListener) {
    let counts = Counts::default();
    while let Ok((tcp, _)) = listener.accept().await {
        tokio::spawn(connection(tcp, Arc::clone(&counts)));
    }
}

async fn connection(tcp: TcpStream, counts: Counts) {
    let mut request_line = [0; 9];
    let peeked = tcp.peek(&mut request_line).await;
    if peeked.is_ok_and(|_| &request_line == b"GET /hang") {
        sleep(Duration::from_mins(2)).await;
        return;
    }
    let mut path = String::new();
    #[allow(clippy::result_large_err)] // the crate's signature
    let route = |request: &Request, response: Response| {
        request.uri().path().clone_into(&mut path);
        if path == "/refuse" {
            let mut refusal = ErrorResponse::new(None);
            *refusal.status_mut() = StatusCode::FORBIDDEN;
            return Err(refusal);
        }
        Ok(response)
    };
    let Ok(mut socket) = tokio_tungstenite::accept_hdr_async(tcp, route).await else {
        return;
    };
    let (kind, name) = path[1..].split_once('/').unwrap_or((&path[1..], ""));
    let sent = match kind {
        "tally" | "slow" => {
            if kind == "slow" {
                sleep(Duration::from_secs(2)).await;
            }
            tally(&mut socket, name, &counts).await;
            return;
        }
        "mute" => {
            sleep(Duration::from_mins(2)).await;
            return;
        }
        "bye" => {
            socket.next().await;
            let _ = socket.close(None).await;
            while let Some(Ok(_)) = socket.next().await {}
            return;
        }
        "lost" => {
            socket.next().await;
            return;
        }
        "greet" => Some(Message::Binary(Bytes::from_static(b"welcome"))),
        "count" => {
            let count = counts.lock().unwrap().get(name).copied().unwrap_or(0);
            Some(Message::Binary(count.to_string().into()))
        }
        "text" => Some(Message::text("hello")),
        "huge" => Some(Message::Binary(vec![0; 64 * 1024 + 1].into())),
        _ => None,
    };
    if let Some(message) = sent {
        let _ = socket.send(message).await;
    }
    while let Some(Ok(message)) = socket.next().await {
        if message.is_binary() && socket.send(message).await.is_err() {
            return;
        }
    }
}

async fn tally(socket: &mut WebSocketStream<TcpStream>, name: &str, counts: &Counts) {
    counts.lock().unwrap().insert(name.into(), 0);
    while let Some(Ok(message)) = socket.next().await {
        if message.is_binary() {
            *counts.lock().unwrap().get_mut(name).unwrap() += 1;
        }
    }
}
