//! The signaling server: lists peers in rooms, and passes messages between them.
//!
//! [`router`] serves clients that speak [`signaling_protocol`]. Each connection is a
//! task that has its own links and limits. What connections need to know of each other
//! goes through a [`Backend`], so that they can be on different instances of the server.
//!
//! The rules are in this crate's `README.md` and in that of `signaling-protocol`.

#![warn(missing_docs)]

pub mod backend;
mod config;
mod connection;
mod types;

use std::sync::Arc;

use axum::Router;
use axum::extract::{State, WebSocketUpgrade};
use axum::response::Response;
use axum::routing::get;

pub use backend::{Backend, Memory};
pub use config::Config;
pub use types::{LinkId, PeerAddress, Room};

/// Largest WebSocket message that is accepted, in bytes. The client's transport has the
/// same limit.
const MAX_MESSAGE_BYTES: usize = 64 * 1024;

/// The server at `/`, for [`axum::serve()`].
pub fn router<B: Backend>(config: Config, backend: B) -> Router {
    Router::new()
        .route("/", get(upgrade::<B>))
        .with_state((Arc::new(config), backend))
}

async fn upgrade<B: Backend>(
    State((config, backend)): State<(Arc<Config>, B)>,
    upgrade: WebSocketUpgrade,
) -> Response {
    upgrade
        .max_message_size(MAX_MESSAGE_BYTES)
        .on_upgrade(|socket| connection::serve(socket, config, backend))
}
