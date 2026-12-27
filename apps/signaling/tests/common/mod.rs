//! Servers for the tests.

use signaling_server::{Config, Memory, router};
use tokio::net::TcpListener;

/// Start an instance, with the settings that `change` makes. Returns its host.
pub async fn start(backend: Memory, change: impl FnOnce(&mut Config)) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let host = listener.local_addr().unwrap().to_string();
    let mut config = Config::new(&host);
    change(&mut config);
    tokio::spawn(async move { axum::serve(listener, router(config, backend)).await });
    host
}
