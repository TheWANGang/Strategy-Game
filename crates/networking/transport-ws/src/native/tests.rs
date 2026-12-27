//! Encrypted connections, which need a certificate the public ones do not vouch for.

#![allow(clippy::unwrap_used)]

use std::sync::mpsc;

use rustls::ServerConfig;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

use super::*;

struct Forward(mpsc::Sender<Bytes>);

impl SocketHandler for Forward {
    fn on_message(&self, message: Bytes) {
        self.0.send(message).unwrap();
    }
}

/// Start a `wss:` server for one connection, which echoes one message.
async fn server() -> (SocketConfig, CertificateDer<'static>) {
    let made = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
    let certificate = made.cert.der().clone();
    let key = PrivateKeyDer::Pkcs8(made.signing_key.serialize_der().into());
    let provider = Arc::new(cryptography());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![certificate.clone()], key)
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        let acceptor = TlsAcceptor::from(Arc::new(config));
        if let Ok(tls) = acceptor.accept(tcp).await {
            let mut socket = tokio_tungstenite::accept_async(tls).await.unwrap();
            let message = socket.next().await.unwrap().unwrap();
            socket.send(message).await.unwrap();
            while socket.next().await.is_some() {}
        }
    });
    let config = SocketConfig::new(format!("wss://localhost:{port}"));
    (config, certificate)
}

#[tokio::test(flavor = "multi_thread")]
async fn an_encrypted_connection_carries_messages() {
    let (config, certificate) = server().await;
    let mut roots = RootCertStore::empty();
    roots.add(certificate).unwrap();
    let (sender, inbox) = mpsc::channel();
    let socket = WebSocket::connect_trusting(roots, &config, Forward(sender))
        .await
        .unwrap();
    socket.send(Bytes::from_static(b"secret")).unwrap();
    let echoed = tokio::task::spawn_blocking(move || inbox.recv_timeout(CLOSE_TIMEOUT));
    assert_eq!(echoed.await.unwrap().unwrap(), "secret");
    socket.close().await;
}

#[tokio::test]
async fn a_server_nobody_vouches_for_is_refused() {
    let (config, _) = server().await;
    let error = WebSocket::connect(&config, Forward(mpsc::channel().0))
        .await
        .unwrap_err();
    assert!(
        matches!(&error, Error::Backend(reason) if reason.contains("certificate")),
        "{error}"
    );
}
