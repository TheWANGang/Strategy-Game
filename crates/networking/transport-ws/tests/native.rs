//! The scenarios natively, each with a server of its own.
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::unwrap_used)]

mod common;
#[path = "common/server.rs"]
mod server;

use std::time::Duration;

use common::Log;
use tokio::net::TcpListener;
use transport_ws::{Error, Socket, SocketConfig, WebSocket};

async fn run<F: Future<Output = ()>>(scenario: impl FnOnce(String) -> F) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    tokio::spawn(server::serve(listener));
    tokio::time::timeout(Duration::from_mins(1), scenario(url))
        .await
        .expect("the scenario takes too long");
}

common::all_scenarios!(#[tokio::test(flavor = "multi_thread", worker_threads = 2)]);

#[test]
fn connecting_needs_a_runtime() {
    let config = SocketConfig::new("ws://127.0.0.1:1");
    let connect = std::pin::pin!(WebSocket::connect(&config, Log::default()));
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    assert!(matches!(
        connect.poll(&mut context),
        std::task::Poll::Ready(Err(Error::Backend(_)))
    ));
}
