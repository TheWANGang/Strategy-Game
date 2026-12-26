//! The interface can be used generically, and the skeleton says it is one.
#![cfg(not(target_arch = "wasm32"))]

use bytes::Bytes;
use transport_ws::{Error, Result, Socket, SocketConfig, SocketHandler, WebSocket};

struct Ignore;

impl SocketHandler for Ignore {
    fn on_message(&self, _message: Bytes) {}
}

async fn greet<S: Socket>() -> Result<()> {
    let socket = S::connect(&SocketConfig::new("ws://127.0.0.1:1"), Ignore).await?;
    socket.send(Bytes::from_static(b"hello"))?;
    socket.close().await;
    Ok(())
}

#[tokio::test]
async fn connecting_is_not_implemented_yet() {
    assert_eq!(greet::<WebSocket>().await, Err(Error::NotImplemented));
}
