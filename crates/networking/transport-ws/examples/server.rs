//! The server that `tests/web.rs` connects to. `scripts/test-transport-ws-web.sh` runs
//! both.

#![allow(clippy::unwrap_used)]

#[cfg(not(target_arch = "wasm32"))]
#[path = "../tests/common/server.rs"]
mod server;

#[cfg(not(target_arch = "wasm32"))]
#[tokio::main]
async fn main() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:9178")
        .await
        .unwrap();
    server::serve(listener).await;
}

#[cfg(target_arch = "wasm32")]
fn main() {}
