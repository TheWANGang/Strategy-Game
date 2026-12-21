//! Mesh graph snapshots and event handling.

use super::{
    CLIENT_MESSAGE_MAGIC, ClientAuth, ClientCodec, ClientError, ClientEvent, ClientTask, Clock,
    LeadershipState, LeadershipStore, Mesh, MeshEvent, NetworkGraph, PeerStatus, Transport,
    duration_ms,
};

impl<T, C, A, S, K> ClientTask<T, C, A, S, K>
where
    T: Transport + 'static,
    C: Clock + Clone + 'static,
    A: ClientAuth + Clone,
    S: LeadershipStore,
    K: ClientCodec,
    T::Signaling: 'static,
    T::Session: 'static,
    <T::Session as mesh::transport::PeerSession>::Channel: 'static,
{
    /// Refresh the read-only local mesh graph view.
    pub(super) fn update_graph(&mut self) {
        let graph = graph_snapshot(&self.mesh);
        self.view
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .graph = Some(graph);
    }

    /// Update client state in response to a mesh or signaling event.
    pub(super) async fn handle_mesh_event(&mut self, event: MeshEvent) -> Result<(), ClientError> {
        match event {
            MeshEvent::Joined { peers } => {
                self.update_graph();
                self.emit(ClientEvent::NetworkJoined {
                    local_peer: self.mesh.local_id(),
                    peers,
                })
                .await?;
            }
            MeshEvent::PeerDirect(peer) | MeshEvent::PeerRelayed(peer) => {
                self.update_graph();
                self.emit(ClientEvent::PeerStatusChanged {
                    peer,
                    status: self.mesh.status(peer),
                })
                .await?;
            }
            MeshEvent::PeerUnreachable(peer) => {
                self.update_graph();
                self.emit(ClientEvent::PeerStatusChanged {
                    peer,
                    status: Some(PeerStatus::Unreachable),
                })
                .await?;
                let now = self.clock.now_ms();
                if let Some(game) = &mut self.game {
                    let referee = match game.machine.state() {
                        LeadershipState::Active { referee, .. }
                        | LeadershipState::Paused { referee, .. } => Some(*referee),
                        LeadershipState::Voting {
                            previous_referee, ..
                        } => *previous_referee,
                        LeadershipState::AwaitingInitialElection
                        | LeadershipState::ElectedAwaitingActivation { .. } => None,
                    };
                    if referee == Some(peer) && game.reconnect_grace_deadline.is_none() {
                        game.reconnect_grace_deadline = Some(
                            now.saturating_add(duration_ms(self.election_timing.reconnect_grace)),
                        );
                    }
                }
                self.forward_mesh_to_leadership(MeshEvent::PeerUnreachable(peer))
                    .await?;
                self.refresh_timing_status().await?;
            }
            MeshEvent::TopologyUpdated(_) | MeshEvent::TopologyStale(_) => {
                self.update_graph();
                self.emit(ClientEvent::TopologyChanged(graph_snapshot(&self.mesh)))
                    .await?;
            }
            MeshEvent::Payload { from, bytes } => {
                if bytes.starts_with(&CLIENT_MESSAGE_MAGIC) {
                    let body = &bytes[CLIENT_MESSAGE_MAGIC.len()..];
                    let message = self.codec.decode(body).map_err(ClientError::new)?;
                    self.handle_message(from, message).await?;
                } else {
                    self.forward_mesh_to_leadership(MeshEvent::Payload { from, bytes })
                        .await?;
                }
            }
            MeshEvent::SignalingClosed => {}
            MeshEvent::JoinRejected(reason) => {
                return Err(ClientError::message_owned(format!(
                    "signaling server rejected the join: {reason:?}"
                )));
            }
        }
        Ok(())
    }
}

/// Build a point-in-time topology snapshot from the active mesh.
pub(super) fn graph_snapshot<T, C>(mesh: &Mesh<T, C>) -> NetworkGraph
where
    T: Transport + 'static,
    C: Clock + Clone + 'static,
    T::Signaling: 'static,
    T::Session: 'static,
    <T::Session as mesh::transport::PeerSession>::Channel: 'static,
{
    NetworkGraph {
        peers: mesh.peers().collect(),
        edges: mesh.topology_edges(),
        topology: mesh.topology(),
    }
}
