//! In-memory signaling server.
//!
//! Spec: [docs/net/connect.md](../../../docs/net/connect.md).

#![warn(missing_docs)]

/// One signaling WebSocket.
mod conn;
/// Live room membership.
mod room;

use std::sync::Arc;
use std::time::Duration;

use metrics::{counter, gauge};
use tokio::net::TcpListener;
use tokio::sync::Mutex;

use crate::conn::serve_connection;
use crate::room::Rooms;

/// Default peer TTL from the mesh spec.
pub const DEFAULT_PEER_TTL: Duration = Duration::from_millis(protocol::SIGNALING_PEER_TTL_MS);

/// Runtime settings for [`serve`].
#[derive(Debug, Clone)]
pub struct ServerConfig {
    /// Time after the last `Advertise` before a peer is dropped.
    pub peer_ttl: Duration,
    /// How often the server sweeps expired peers.
    pub sweep_interval: Duration,
}

impl Default for ServerConfig {
    /// Spec peer TTL and a one-second expiry sweep.
    fn default() -> Self {
        Self {
            peer_ttl: DEFAULT_PEER_TTL,
            sweep_interval: Duration::from_secs(1),
        }
    }
}

/// Accept WebSocket clients on `listener` until the process ends.
///
/// # Errors
///
/// Returns an I/O error if `accept` fails.
pub async fn serve(listener: TcpListener, config: ServerConfig) -> std::io::Result<()> {
    let rooms = Arc::new(Mutex::new(Rooms::default()));
    let sweep_rooms = Arc::clone(&rooms);
    let ttl = config.peer_ttl;
    let sweep_interval = config.sweep_interval;
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(sweep_interval);
        loop {
            ticker.tick().await;
            let expired = sweep_rooms.lock().await.expire(ttl);
            for _ in 0..expired {
                counter!("signaling_peers_expired_total").increment(1);
                gauge!("signaling_active_peers").decrement(1.0);
            }
        }
    });

    loop {
        let (stream, _) = listener.accept().await?;
        counter!("signaling_tcp_connections_accepted_total").increment(1);
        let rooms = Arc::clone(&rooms);
        tokio::spawn(async move {
            if let Err(error) = serve_connection(stream, rooms).await {
                tracing::warn!(error = %error, "signaling WebSocket connection ended with an error");
            }
        });
    }
}
