//! The native half of the check that native and browser peers work together.
//!
//! `tests/interop.rs` is the browser half. `scripts/test-transport-rtc-web.sh` runs both.
//!
//! Each WebSocket connection gets a native peer that echoes every message. The path
//! `/native-offers` makes the native peer send the offer; otherwise it waits for one.
//! The messages are text: a kind, then its fields, one per line.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    native::serve().await
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::sync::{Arc, OnceLock};

    use bytes::Bytes;
    use futures_util::{SinkExt, StreamExt};
    use tokio::net::{TcpListener, TcpStream};
    use tokio::sync::mpsc;
    use tokio_tungstenite::tungstenite::Message;
    use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
    use transport_rtc::{
        Channel, ChannelConfig, ChannelHandler, DataChannel, Fingerprints, IceCandidate, Peer,
        PeerConfig, PeerConnection, PeerHandler, PeerState, Reliability, SessionDescription,
    };

    type Failure = Box<dyn std::error::Error>;

    /// The same channels as in `tests/interop.rs`.
    const CHANNELS: [ChannelConfig; 2] = [
        ChannelConfig::reliable(1, "turns"),
        ChannelConfig::unordered(2, "cursors", Reliability::MaxRetransmits(3)),
    ];

    /// Puts candidates in the queue of messages to the browser.
    struct Signal(mpsc::UnboundedSender<String>);

    impl PeerHandler for Signal {
        fn on_ice_candidate(&self, candidate: IceCandidate) {
            let _ = self.0.send(format!(
                "candidate\n{}\n{}\n{}",
                candidate.sdp_mid.unwrap_or_default(),
                candidate
                    .sdp_mline_index
                    .map_or(String::new(), |index| index.to_string()),
                candidate.candidate
            ));
        }

        fn on_state(&self, state: PeerState) {
            println!("peer: {state:?}");
        }
    }

    /// Sends every message back.
    struct Echo(Arc<OnceLock<Channel>>);

    impl ChannelHandler for Echo {
        fn on_message(&self, message: Bytes) {
            if let Some(channel) = self.0.get()
                && let Err(error) = channel.send(message)
            {
                println!("{}: {error}", channel.config().label);
            }
        }
    }

    pub async fn serve() -> Result<(), Failure> {
        let listener = TcpListener::bind("127.0.0.1:9177").await?;
        println!("listening on {}", listener.local_addr()?);
        loop {
            let (stream, _) = listener.accept().await?;
            tokio::spawn(async move {
                if let Err(error) = Box::pin(meet(stream)).await {
                    println!("connection failed: {error}");
                }
            });
        }
    }

    /// The message that tells the browser what this peer reports, for comparison.
    fn fingerprints(peer: &Peer) -> Result<String, Failure> {
        let Fingerprints { local, remote } = peer.fingerprints()?;
        Ok(format!("fingerprints\n{local:?}\n{remote:?}"))
    }

    /// Connect to one browser peer, and stay until it hangs up.
    async fn meet(stream: TcpStream) -> Result<(), Failure> {
        let mut native_offers = false;
        #[allow(clippy::result_large_err)] // tungstenite's signature
        let look = |request: &Request, response: Response| {
            native_offers = request.uri().path() == "/native-offers";
            Ok(response)
        };
        let mut socket = tokio_tungstenite::accept_hdr_async(stream, look).await?;
        let (queue, mut outgoing) = mpsc::unbounded_channel();
        let peer = Peer::connect(&PeerConfig::default(), Signal(queue.clone())).await?;
        for config in CHANNELS {
            let own = Arc::new(OnceLock::new());
            let channel = peer.open_channel(&config, Echo(Arc::clone(&own))).await?;
            let _ = own.set(channel);
        }
        if native_offers {
            queue.send(format!("offer\n{}", peer.create_offer().await?.sdp))?;
        }
        loop {
            tokio::select! {
                Some(text) = outgoing.recv() => socket.send(Message::text(text)).await?,
                message = socket.next() => {
                    let Some(Ok(Message::Text(text))) = message else {
                        break;
                    };
                    match text.split_once('\n') {
                        Some(("offer", sdp)) => {
                            let answer = peer.accept_offer(SessionDescription::offer(sdp)).await?;
                            queue.send(format!("answer\n{}", answer.sdp))?;
                            queue.send(fingerprints(&peer)?)?;
                        }
                        Some(("answer", sdp)) => {
                            peer.accept_answer(SessionDescription::answer(sdp)).await?;
                            queue.send(fingerprints(&peer)?)?;
                        }
                        Some(("candidate", fields)) => {
                            let mut fields = fields.splitn(3, '\n');
                            let mut next = || fields.next().unwrap_or_default();
                            let (mid, index, candidate) = (next(), next(), next());
                            let candidate = IceCandidate {
                                candidate: candidate.to_owned(),
                                sdp_mid: (!mid.is_empty()).then(|| mid.to_owned()),
                                sdp_mline_index: index.parse().ok(),
                            };
                            println!("browser {candidate:?}");
                            // One it cannot use, such as TCP, does not end the attempt.
                            if let Err(error) = peer.add_ice_candidate(candidate).await {
                                println!("candidate refused: {error}");
                            }
                        }
                        _ => return Err("unknown message".into()),
                    }
                }
            }
        }
        peer.close().await;
        Ok(())
    }
}
