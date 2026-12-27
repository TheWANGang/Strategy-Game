//! One client. A single task has all of a connection's state, so nothing is locked.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::{CloseFrame, Message, WebSocket, close_code};
use bytes::Bytes;
use crypto::peer_key::{Audience, Challenge, PeerId, Proof};
use metrics::{counter, gauge};
use signaling_protocol::prost::Message as _;
use signaling_protocol::v1;
use signaling_protocol::v1::client_message::Body as Request;
use signaling_protocol::v1::server_message::Body as Reply;
use signaling_protocol::{MAX_PAYLOAD_BYTES, MAX_REASON_BYTES};
use tokio::sync::mpsc;
use tokio::time::{Instant, interval_at, sleep_until, timeout};
use v1::{AdvertiseRejectReason as RejectReason, DialFailReason, LinkCloseCause as CloseCause};

use crate::backend::{Backend, Cause, ConnectionId, Event};
use crate::{Config, LinkId, PeerAddress, Room};

/// Why the server ends a connection.
#[derive(Debug, thiserror::Error)]
enum Error<B: std::error::Error> {
    #[error("the client broke the protocol: {0}")]
    Protocol(&'static str),
    #[error("the client sent too many messages")]
    TooFast,
    #[error("the client gave no sign of life")]
    Silent,
    #[error("the client reads too slowly")]
    Slow,
    #[error("the socket failed: {0}")]
    Socket(#[from] axum::Error),
    #[error("no random bytes: {0}")]
    Randomness(String),
    #[error("the backend failed: {0}")]
    Backend(#[source] B),
    #[error("the backend dropped the connection")]
    Dropped,
}

impl<B: std::error::Error> Error<B> {
    /// What to tell the client, if it is still there to hear it.
    fn close_code(&self) -> Option<u16> {
        match self {
            Self::Protocol(_) | Self::TooFast => Some(close_code::POLICY),
            Self::Randomness(_) | Self::Backend(_) | Self::Dropped => Some(close_code::ERROR),
            Self::Silent | Self::Slow | Self::Socket(_) => None,
        }
    }
}

type Result<T, B> = std::result::Result<T, Error<<B as Backend>::Error>>;

/// Serve a client until either side ends the connection.
pub async fn serve<B: Backend>(socket: WebSocket, config: Arc<Config>, backend: B) {
    let id = match ConnectionId::random() {
        Ok(id) => id,
        Err(error) => return tracing::error!(%error, "no random bytes"),
    };
    let events = match backend.connect(id).await {
        Ok(events) => events,
        Err(error) => return tracing::error!(%error, "the backend refused a connection"),
    };
    counter!("signaling_websocket_connections_total").increment(1);
    gauge!("signaling_active_websocket_connections").increment(1.0);
    tracing::debug!(%id, "connected");

    let mut connection = Connection {
        id,
        socket,
        config,
        backend,
        proven: None,
        challenges: HashMap::new(),
        adverts: HashMap::new(),
        links: HashMap::new(),
        paid_until: Instant::now(),
    };
    match connection.run(events).await {
        Ok(()) => tracing::debug!(%id, "disconnected"),
        Err(error) => {
            match &error {
                Error::Randomness(_) | Error::Backend(_) | Error::Dropped => {
                    tracing::error!(%id, %error, "connection ended");
                }
                _ => tracing::debug!(%id, %error, "connection ended"),
            }
            if let Some(code) = error.close_code() {
                connection.send_close_frame(code).await;
            }
        }
    }
    if let Err(error) = connection.clean_up().await {
        tracing::error!(%id, %error, "a connection was not cleaned up");
    }
    gauge!("signaling_active_websocket_connections").decrement(1.0);
}

struct Connection<B> {
    id: ConnectionId,
    socket: WebSocket,
    config: Arc<Config>,
    backend: B,
    /// The peer that the client has proved to be.
    proven: Option<PeerId>,
    /// Questions the client has yet to answer.
    challenges: HashMap<Room, PendingChallenge>,
    adverts: HashMap<Room, Advert>,
    links: HashMap<LinkId, Link>,
    /// Each message costs some time. This is how far the client has used it up.
    paid_until: Instant,
}

struct PendingChallenge {
    challenge: Challenge,
    address: PeerAddress,
    expires: Instant,
}

struct Advert {
    address: PeerAddress,
    expires: Instant,
}

/// This end of a link. The other connection has one too.
struct Link {
    other: ConnectionId,
    expires: Instant,
    /// How many bytes this end has sent.
    sent: usize,
}

impl<B: Backend> Connection<B> {
    async fn run(&mut self, mut events: mpsc::Receiver<Event>) -> Result<(), B> {
        let period = self.config.heartbeat;
        let mut heartbeat = interval_at(Instant::now() + period, period);
        let mut alive = true;
        loop {
            let expiry = self.links.values().map(|link| link.expires).min();
            tokio::select! {
                message = self.socket.recv() => {
                    alive = true;
                    match message.transpose()? {
                        Some(Message::Binary(bytes)) => self.on_message(bytes).await?,
                        Some(Message::Text(_)) => return Err(Error::Protocol("a text message")),
                        // Pings are answered by the socket.
                        Some(Message::Ping(_) | Message::Pong(_)) => self.charge()?,
                        Some(Message::Close(_)) | None => return Ok(()),
                    }
                }
                event = events.recv() => {
                    self.on_event(event.ok_or(Error::Dropped)?).await?;
                }
                () = sleep_until(expiry.unwrap_or_else(Instant::now)), if expiry.is_some() => {
                    self.expire_links().await?;
                }
                _ = heartbeat.tick() => {
                    if !alive {
                        return Err(Error::Silent);
                    }
                    alive = false;
                    self.send_frame(Message::Ping(Bytes::new())).await?;
                }
            }
        }
    }

    /// Tell the others that this connection is gone.
    async fn clean_up(&mut self) -> std::result::Result<(), B::Error> {
        for (link, Link { other, .. }) in self.links.drain() {
            let event = Event::Closed {
                link,
                cause: Cause::Gone,
                reason: None,
            };
            self.backend.deliver(other, event).await?;
        }
        for (room, advert) in self.adverts.drain() {
            gauge!("signaling_active_adverts").decrement(1.0);
            let withdrawn = self.backend.withdraw(&room, advert.address, self.id);
            withdrawn.await?;
        }
        self.backend.disconnect(self.id).await
    }

    async fn on_message(&mut self, bytes: Bytes) -> Result<(), B> {
        self.charge()?;
        let message = v1::ClientMessage::decode(bytes)
            .map_err(|_| Error::Protocol("a message that cannot be read"))?;
        // Without a body it is of a kind that this version does not know.
        let Some(request) = message.body else {
            return Ok(());
        };
        counter!("signaling_messages_received_total", "type" => kind(&request)).increment(1);
        match request {
            Request::Advertise(advertise) => self.on_advertise(advertise).await,
            Request::Prove(prove) => self.on_prove(prove).await,
            Request::ListPeers(list) => self.on_list_peers(list).await,
            Request::Dial(dial) => self.on_dial(dial).await,
            Request::LinkMessage(message) => self.on_link_message(message).await,
            Request::CloseLink(close) => self.on_close_link(close).await,
        }
    }

    /// Count a message against the client's limit.
    fn charge(&mut self) -> Result<(), B> {
        let cost = Duration::from_secs(1) / self.config.message_rate;
        let now = Instant::now();
        self.paid_until = self.paid_until.max(now) + cost;
        if self.paid_until - now > cost * self.config.message_burst {
            return Err(Error::TooFast);
        }
        Ok(())
    }

    // Advertising

    async fn on_advertise(&mut self, advertise: v1::Advertise) -> Result<(), B> {
        let room = parse_room(advertise.room)?;
        let Some(address) = PeerAddress::from_message(advertise.address.as_ref()) else {
            return self.reject(&room, RejectReason::Invalid).await;
        };
        self.drop_expired_adverts().await?;
        let is_new = !self.adverts.contains_key(&room) && !self.challenges.contains_key(&room);
        if is_new && self.adverts.len() + self.challenges.len() >= self.config.max_rooms {
            return self.reject(&room, RejectReason::Limited).await;
        }
        if self.proven == Some(address.peer) {
            return self.list(room, address).await;
        }

        let audience = Audience::Server {
            host: self.config.host.clone(),
        };
        let challenge =
            Challenge::new(audience).map_err(|error| Error::Randomness(error.to_string()))?;
        let nonce = challenge.nonce().to_bytes().to_vec().into();
        let pending = PendingChallenge {
            challenge,
            address,
            expires: Instant::now() + self.config.challenge_timeout,
        };
        let name = room.as_str().into();
        self.challenges.insert(room, pending);
        self.send(Reply::Challenge(v1::Challenge { room: name, nonce }))
            .await
    }

    async fn on_prove(&mut self, prove: v1::Prove) -> Result<(), B> {
        let room = parse_room(prove.room)?;
        let answered = self
            .challenges
            .remove(&room)
            .filter(|pending| Instant::now() < pending.expires)
            .and_then(|pending| {
                let proof = Proof::from_bytes(prove.proof[..].try_into().ok()?);
                let PendingChallenge {
                    challenge, address, ..
                } = pending;
                challenge.verify(&address.peer, &proof).ok()?;
                Some(address)
            });
        let Some(address) = answered else {
            return self.reject(&room, RejectReason::BadProof).await;
        };
        self.proven = Some(address.peer);
        self.list(room, address).await
    }

    /// List the client at an address that it has proved to be its own.
    async fn list(&mut self, room: Room, address: PeerAddress) -> Result<(), B> {
        // A connection is in each room once.
        if self
            .adverts
            .get(&room)
            .is_some_and(|advert| advert.address != address)
        {
            self.withdraw(&room).await?;
        }
        let Config {
            advert_ttl,
            max_room_size,
            ..
        } = *self.config;
        let listed = self
            .backend
            .advertise(&room, address, self.id, advert_ttl, max_room_size)
            .await
            .map_err(Error::Backend)?;
        if !listed {
            return self.reject(&room, RejectReason::RoomFull).await;
        }
        let advertised = v1::Advertised {
            room: room.as_str().into(),
            ttl_ms: millis(advert_ttl),
        };
        let expires = Instant::now() + advert_ttl;
        if self
            .adverts
            .insert(room, Advert { address, expires })
            .is_none()
        {
            gauge!("signaling_active_adverts").increment(1.0);
        }
        self.send(Reply::Advertised(advertised)).await
    }

    /// The client is not in the room, even if it was before.
    async fn reject(&mut self, room: &Room, reason: RejectReason) -> Result<(), B> {
        self.withdraw(room).await?;
        counter!("signaling_adverts_rejected_total", "reason" => reason.as_str_name()).increment(1);
        self.send(Reply::AdvertiseRejected(v1::AdvertiseRejected {
            room: room.as_str().into(),
            reason: reason.into(),
        }))
        .await
    }

    /// Forget what no longer counts against the limit of rooms.
    async fn drop_expired_adverts(&mut self) -> Result<(), B> {
        let now = Instant::now();
        self.challenges.retain(|_, pending| now < pending.expires);
        let expired: Vec<Room> = self
            .adverts
            .iter()
            .filter(|(_, advert)| advert.expires <= now)
            .map(|(room, _)| room.clone())
            .collect();
        for room in expired {
            self.withdraw(&room).await?;
        }
        Ok(())
    }

    async fn withdraw(&mut self, room: &Room) -> Result<(), B> {
        let Some(advert) = self.adverts.remove(room) else {
            return Ok(());
        };
        gauge!("signaling_active_adverts").decrement(1.0);
        self.backend
            .withdraw(room, advert.address, self.id)
            .await
            .map_err(Error::Backend)
    }

    async fn on_list_peers(&mut self, list: v1::ListPeers) -> Result<(), B> {
        let room = parse_room(list.room)?;
        let peers = self.backend.list(&room).await.map_err(Error::Backend)?;
        self.send(Reply::PeerList(v1::PeerList {
            room: room.as_str().into(),
            peers: peers.into_iter().map(Into::into).collect(),
        }))
        .await
    }

    // Links

    async fn on_dial(&mut self, dial: v1::Dial) -> Result<(), B> {
        let room = parse_room(dial.room)?;
        let address = PeerAddress::from_message(dial.address.as_ref())
            .ok_or(Error::Protocol("an invalid address"))?;
        let nonce = dial.nonce;
        let reply = match self.open_link(room, address).await? {
            Ok(link) => Reply::Dialed(v1::Dialed {
                nonce,
                link_id: link.0,
                ttl_ms: millis(self.config.link_ttl),
            }),
            Err(reason) => Reply::DialFailed(v1::DialFailed {
                nonce,
                reason: reason.into(),
            }),
        };
        self.send(reply).await
    }

    async fn open_link(
        &mut self,
        room: Room,
        address: PeerAddress,
    ) -> Result<std::result::Result<LinkId, DialFailReason>, B> {
        if self.links.len() >= self.config.max_links {
            return Ok(Err(DialFailReason::Limited));
        }
        let found = self.backend.find(&room, address).await;
        // A link has two ends, so a client cannot dial itself.
        let Some(other) = found
            .map_err(Error::Backend)?
            .filter(|other| *other != self.id)
        else {
            return Ok(Err(DialFailReason::Inaccessible));
        };
        let link = LinkId::random().map_err(|error| Error::Randomness(error.to_string()))?;
        let event = Event::Dialed {
            link,
            from: self.id,
            room,
        };
        if !self.deliver(other, event).await? {
            return Ok(Err(DialFailReason::Inaccessible));
        }
        self.add_link(link, other);
        Ok(Ok(link))
    }

    fn add_link(&mut self, link: LinkId, other: ConnectionId) {
        self.links.insert(
            link,
            Link {
                other,
                expires: Instant::now() + self.config.link_ttl,
                sent: 0,
            },
        );
    }

    async fn on_link_message(&mut self, message: v1::LinkMessage) -> Result<(), B> {
        let v1::LinkMessage { link_id, payload } = message;
        if payload.len() > MAX_PAYLOAD_BYTES {
            return Err(Error::Protocol("a payload over the limit"));
        }
        let link = LinkId(link_id);
        // It may have closed while this was on its way.
        let Some(state) = self.links.get_mut(&link) else {
            return Ok(());
        };
        let other = state.other;
        state.sent += payload.len();
        if state.sent > self.config.max_link_bytes {
            self.links.remove(&link);
            let event = Event::Closed {
                link,
                cause: Cause::Limit,
                reason: None,
            };
            self.deliver(other, event).await?;
            return self.send_link_closed(link, CloseCause::Limit, None).await;
        }
        if !self
            .deliver(other, Event::Message { link, payload })
            .await?
        {
            self.links.remove(&link);
            return self
                .send_link_closed(link, CloseCause::PeerGone, None)
                .await;
        }
        Ok(())
    }

    async fn on_close_link(&mut self, close: v1::CloseLink) -> Result<(), B> {
        let v1::CloseLink { link_id, reason } = close;
        if reason
            .as_ref()
            .is_some_and(|reason| reason.len() > MAX_REASON_BYTES)
        {
            return Err(Error::Protocol("a reason over the limit"));
        }
        let link = LinkId(link_id);
        if let Some(Link { other, .. }) = self.links.remove(&link) {
            let event = Event::Closed {
                link,
                cause: Cause::Peer,
                reason,
            };
            self.deliver(other, event).await?;
        }
        Ok(())
    }

    /// The other end does the same by itself.
    async fn expire_links(&mut self) -> Result<(), B> {
        let now = Instant::now();
        let expired: Vec<LinkId> = self
            .links
            .extract_if(|_, link| link.expires <= now)
            .map(|(link, _)| link)
            .collect();
        for link in expired {
            self.send_link_closed(link, CloseCause::Expired, None)
                .await?;
        }
        Ok(())
    }

    /// React to the other end of a link.
    async fn on_event(&mut self, event: Event) -> Result<(), B> {
        match event {
            Event::Dialed { link, from, room } => {
                if self.links.len() >= self.config.max_links {
                    let event = Event::Closed {
                        link,
                        cause: Cause::Limit,
                        reason: None,
                    };
                    self.deliver(from, event).await?;
                    return Ok(());
                }
                self.add_link(link, from);
                self.send(Reply::IncomingLink(v1::IncomingLink {
                    link_id: link.0,
                    room: room.as_str().into(),
                    ttl_ms: millis(self.config.link_ttl),
                }))
                .await
            }
            Event::Message { link, payload } if self.links.contains_key(&link) => {
                self.send(Reply::LinkMessage(v1::LinkMessage {
                    link_id: link.0,
                    payload,
                }))
                .await
            }
            Event::Closed {
                link,
                cause,
                reason,
            } if self.links.remove(&link).is_some() => {
                let cause = match cause {
                    Cause::Peer => CloseCause::Peer,
                    Cause::Limit => CloseCause::Limit,
                    Cause::Gone => CloseCause::PeerGone,
                };
                self.send_link_closed(link, cause, reason).await
            }
            // For a link that closed here first.
            Event::Message { .. } | Event::Closed { .. } => Ok(()),
        }
    }

    async fn send_link_closed(
        &mut self,
        link: LinkId,
        cause: CloseCause,
        reason: Option<String>,
    ) -> Result<(), B> {
        self.send(Reply::LinkClosed(v1::LinkClosed {
            link_id: link.0,
            cause: cause.into(),
            reason,
        }))
        .await
    }

    async fn deliver(&mut self, to: ConnectionId, event: Event) -> Result<bool, B> {
        self.backend
            .deliver(to, event)
            .await
            .map_err(Error::Backend)
    }

    // The socket

    async fn send(&mut self, reply: Reply) -> Result<(), B> {
        let message = v1::ServerMessage { body: Some(reply) };
        self.send_frame(Message::Binary(message.encode_to_vec().into()))
            .await
    }

    async fn send_frame(&mut self, frame: Message) -> Result<(), B> {
        timeout(self.config.send_timeout, self.socket.send(frame))
            .await
            .map_err(|_| Error::Slow)??;
        Ok(())
    }

    /// The connection is over, so it does not matter whether this arrives.
    async fn send_close_frame(&mut self, code: u16) {
        let frame = CloseFrame {
            code,
            reason: "".into(),
        };
        let _ = self.send_frame(Message::Close(Some(frame))).await;
    }
}

fn parse_room<B: std::error::Error>(name: String) -> std::result::Result<Room, Error<B>> {
    Room::new(name).ok_or(Error::Protocol("an invalid room name"))
}

fn millis(time: Duration) -> u32 {
    u32::try_from(time.as_millis()).unwrap_or(u32::MAX)
}

/// The name of a request in the metrics.
fn kind(request: &Request) -> &'static str {
    match request {
        Request::Advertise(_) => "advertise",
        Request::Prove(_) => "prove",
        Request::ListPeers(_) => "list_peers",
        Request::Dial(_) => "dial",
        Request::LinkMessage(_) => "link_message",
        Request::CloseLink(_) => "close_link",
    }
}
