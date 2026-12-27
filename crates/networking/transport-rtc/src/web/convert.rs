//! Between browser values and ours.

use bytes::Bytes;
use js_sys::{Array, ArrayBuffer, Promise, Reflect, Uint8Array};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    RtcConfiguration, RtcDataChannelInit, RtcIceCandidateInit, RtcIceServer,
    RtcPeerConnectionState, RtcSdpType, RtcSessionDescriptionInit,
};

use crate::{
    ChannelConfig, Error, IceCandidate, PeerConfig, PeerState, Reliability, Result, SdpKind,
    SessionDescription,
};

/// Wrap an exception.
#[allow(clippy::needless_pass_by_value)] // shaped for `map_err(js_error)`
pub(super) fn js_error(error: JsValue) -> Error {
    let message = Reflect::get(&error, &"message".into())
        .ok()
        .and_then(|message| message.as_string())
        .unwrap_or_else(|| format!("{error:?}"));
    Error::Backend(message)
}

/// Wait for a promise.
pub(super) async fn wait(promise: Promise) -> Result<JsValue> {
    JsFuture::from(promise).await.map_err(js_error)
}

/// The bytes of a binary message, or `None` for text.
pub(super) fn message_bytes(data: &JsValue) -> Option<Bytes> {
    let buffer = data.dyn_ref::<ArrayBuffer>()?;
    Some(Uint8Array::new(buffer).to_vec().into())
}

pub(super) fn peer_config(config: &PeerConfig) -> RtcConfiguration {
    let servers = Array::new();
    for server in &config.ice_servers {
        let urls: Array = server
            .urls
            .iter()
            .map(|url| JsValue::from_str(url))
            .collect();
        let rtc = RtcIceServer::new();
        rtc.set_urls(&urls);
        if !server.username.is_empty() {
            rtc.set_username(&server.username);
            rtc.set_credential(&server.credential);
        }
        servers.push(&rtc);
    }
    let rtc = RtcConfiguration::new();
    rtc.set_ice_servers(&servers);
    rtc
}

pub(super) fn channel_config(config: &ChannelConfig) -> RtcDataChannelInit {
    let rtc = RtcDataChannelInit::new();
    rtc.set_negotiated(true);
    rtc.set_id(config.id);
    rtc.set_ordered(config.ordered);
    match config.reliability {
        Reliability::Reliable => {}
        Reliability::MaxRetransmits(times) => rtc.set_max_retransmits(times),
        Reliability::MaxLifetimeMs(ms) => rtc.set_max_packet_life_time(ms),
    }
    rtc
}

pub(super) fn description(description: &SessionDescription) -> RtcSessionDescriptionInit {
    let rtc = RtcSessionDescriptionInit::new(match description.kind {
        SdpKind::Offer => RtcSdpType::Offer,
        SdpKind::Answer => RtcSdpType::Answer,
    });
    rtc.set_sdp(&description.sdp);
    rtc
}

pub(super) fn candidate(candidate: &IceCandidate) -> RtcIceCandidateInit {
    let rtc = RtcIceCandidateInit::new(&candidate.candidate);
    rtc.set_sdp_mid(candidate.sdp_mid.as_deref());
    rtc.set_sdp_m_line_index(candidate.sdp_mline_index);
    rtc
}

pub(super) fn peer_state(state: RtcPeerConnectionState) -> PeerState {
    match state {
        RtcPeerConnectionState::Connecting => PeerState::Connecting,
        RtcPeerConnectionState::Connected => PeerState::Connected,
        RtcPeerConnectionState::Disconnected => PeerState::Disconnected,
        RtcPeerConnectionState::Failed => PeerState::Failed,
        RtcPeerConnectionState::Closed => PeerState::Closed,
        _ => PeerState::New,
    }
}
