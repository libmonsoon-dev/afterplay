//! Registry of connected sync clients.
//!
//! A single [`SyncController`] tracks every live `/sync` socket, regardless of
//! whether this instance accepted the connection or opened it itself.

use std::collections::HashMap;
use std::net::SocketAddr;

use tokio::sync::mpsc;
use uuid::Uuid;

use super::protocol::SyncMessage;
use crate::dto::PeerSyncStatus;

/// Whether a session was accepted by this instance or dialed out to a peer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionKind {
    Inbound,
    Outbound,
}

/// Stable identity this instance advertises to peers.
#[derive(Debug, Clone)]
pub struct SyncIdentity {
    pub peer_id: Uuid,
    pub site_id: Vec<u8>,
}

/// A single connected peer.
#[derive(Debug)]
pub struct SyncSession {
    /// Local identifier, unique for the lifetime of the connection.
    pub id: Uuid,
    pub kind: SessionKind,
    /// Address of the remote end, when known.
    pub addr: Option<SocketAddr>,
    /// Set once the peer's `Hello` has been received.
    pub peer_id: Option<Uuid>,
    /// cr-sqlite site id of the remote end, once known.
    pub site_id: Option<Vec<u8>>,
    /// Sends messages to the peer through the session's writer task.
    pub sender: mpsc::UnboundedSender<SyncMessage>,
    /// True while this session is sending/applying non-empty changes.
    pub syncing_nonempty: bool,
}

impl SyncSession {
    pub fn new(
        kind: SessionKind,
        addr: Option<SocketAddr>,
        sender: mpsc::UnboundedSender<SyncMessage>,
    ) -> Self {
        Self {
            id: Uuid::new_v4(),
            kind,
            addr,
            peer_id: None,
            site_id: None,
            sender,
            syncing_nonempty: false,
        }
    }

    pub fn is_identified(&self) -> bool {
        self.peer_id.is_some()
    }
}

/// Holds every connected client.
pub struct SyncController {
    identity: SyncIdentity,
    sessions: HashMap<Uuid, SyncSession>,
}

impl SyncController {
    pub fn new(identity: SyncIdentity) -> Self {
        Self {
            identity,
            sessions: HashMap::new(),
        }
    }

    pub fn identity(&self) -> &SyncIdentity {
        &self.identity
    }

    /// Registers a new session and returns its id.
    pub fn register(&mut self, session: SyncSession) -> Uuid {
        let id = session.id;
        self.sessions.insert(id, session);
        id
    }

    /// Removes a session, returning it when it was still present.
    pub fn unregister(&mut self, id: Uuid) -> Option<SyncSession> {
        let before = self
            .sessions
            .get(&id)
            .and_then(|session| session.peer_id)
            .map(|peer_id| (peer_id, self.peer_status(peer_id)));
        let removed = self.sessions.remove(&id)?;
        if let Some((peer_id, before)) = before {
            self.log_status_transition(peer_id, before, "session closed");
        }
        Some(removed)
    }

    /// Records the identity advertised by the peer during the handshake.
    pub fn identify(&mut self, id: Uuid, peer_id: Uuid, site_id: Vec<u8>) {
        let before_new = self.peer_status(peer_id);
        let before_previous = self
            .sessions
            .get(&id)
            .and_then(|session| session.peer_id)
            .map(|previous| (previous, self.peer_status(previous)));
        let Some(session) = self.sessions.get_mut(&id) else {
            return;
        };
        let previous_peer_id = session.peer_id;
        session.peer_id = Some(peer_id);
        session.site_id = Some(site_id);
        if previous_peer_id != Some(peer_id) {
            if let Some((previous_peer_id, before)) = before_previous {
                self.log_status_transition(previous_peer_id, before, "peer reassociated");
            }
            self.log_status_transition(peer_id, before_new, "peer identified");
        }
    }

    /// Associates a session with the peer it was dialed for, before the
    /// handshake completes.
    pub fn set_peer_hint(&mut self, id: Uuid, peer_id: Uuid) {
        let before = self.peer_status(peer_id);
        let Some(session) = self.sessions.get_mut(&id) else {
            return;
        };
        let previous_peer_id = session.peer_id;
        session.peer_id = Some(peer_id);
        if previous_peer_id != Some(peer_id) {
            self.log_status_transition(peer_id, before, "peer associated");
        }
    }

    /// Marks a session as actively exchanging non-empty changes.
    pub fn set_syncing(&mut self, id: Uuid, syncing: bool) {
        let Some(peer_id) = self.sessions.get(&id).and_then(|session| session.peer_id) else {
            if let Some(session) = self.sessions.get_mut(&id) {
                session.syncing_nonempty = syncing;
            }
            return;
        };
        let before = self.peer_status(peer_id);
        if let Some(session) = self.sessions.get_mut(&id) {
            session.syncing_nonempty = syncing;
        }
        self.log_status_transition(peer_id, before, "sync activity changed");
    }

    /// Returns the current aggregated status for a known peer.
    pub fn peer_status(&self, peer_id: Uuid) -> PeerSyncStatus {
        let mut connected = false;
        for session in self.sessions.values() {
            if session.peer_id != Some(peer_id) {
                continue;
            }
            connected = true;
            if session.syncing_nonempty {
                return PeerSyncStatus::Syncing;
            }
        }
        if connected {
            PeerSyncStatus::Online
        } else {
            PeerSyncStatus::Unavailable
        }
    }

    /// Returns true when an outbound session to `peer_id` is already open.
    pub fn has_outbound_to(&self, peer_id: Uuid) -> bool {
        self.sessions.values().any(|session| {
            session.kind == SessionKind::Outbound && session.peer_id == Some(peer_id)
        })
    }

    pub fn sessions(&self) -> impl Iterator<Item = &SyncSession> {
        self.sessions.values()
    }

    pub fn len(&self) -> usize {
        self.sessions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.sessions.is_empty()
    }

    /// Sends `message` to a single session, dropping it if the peer is gone.
    pub fn send_to(&self, id: Uuid, message: &SyncMessage) -> bool {
        match self.sessions.get(&id) {
            Some(session) => session.sender.send(message.clone()).is_ok(),
            None => false,
        }
    }

    /// Sends `message` to every session except `except`, returning how many
    /// peers accepted it.
    pub fn broadcast(&self, except: Option<Uuid>, message: &SyncMessage) -> usize {
        self.sessions
            .values()
            .filter(|session| Some(session.id) != except)
            .filter(|session| session.sender.send(message.clone()).is_ok())
            .count()
    }

    /// Clears the registry, closing in-flight sessions.
    pub fn close_all(&mut self) {
        let mut peer_ids: Vec<Uuid> = self
            .sessions
            .values()
            .filter_map(|session| session.peer_id)
            .collect();
        peer_ids.sort();
        peer_ids.dedup();
        self.sessions.clear();
        for peer_id in peer_ids {
            tracing::info!(
                peer_id = %peer_id,
                status = PeerSyncStatus::Unavailable.label(),
                reason = "sync stopped",
                "peer status changed"
            );
        }
    }

    fn log_status_transition(&self, peer_id: Uuid, before: PeerSyncStatus, reason: &'static str) {
        let after = self.peer_status(peer_id);
        if before != after {
            tracing::info!(
                peer_id = %peer_id,
                from = before.label(),
                status = after.label(),
                reason,
                "peer status changed"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn controller() -> SyncController {
        SyncController::new(SyncIdentity {
            peer_id: Uuid::new_v4(),
            site_id: vec![0; 16],
        })
    }

    fn session(kind: SessionKind) -> (SyncSession, mpsc::UnboundedReceiver<SyncMessage>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (SyncSession::new(kind, None, tx), rx)
    }

    #[test]
    fn register_and_unregister() {
        let mut controller = controller();
        let (session, _rx) = session(SessionKind::Inbound);
        let id = controller.register(session);

        assert_eq!(controller.len(), 1);
        assert!(!controller.is_empty());
        assert!(controller.unregister(id).is_some());
        assert!(controller.is_empty());
    }

    #[test]
    fn identifies_and_detects_outbound_peer() {
        let mut controller = controller();
        let peer_id = Uuid::new_v4();
        let (session, _rx) = session(SessionKind::Outbound);
        let id = controller.register(session);

        assert!(!controller.has_outbound_to(peer_id));
        controller.identify(id, peer_id, vec![1, 2, 3]);
        assert!(controller.has_outbound_to(peer_id));
    }

    #[test]
    fn peer_status_reflects_connection_and_syncing() {
        let mut controller = controller();
        let peer_id = Uuid::new_v4();
        let (session, _rx) = session(SessionKind::Inbound);
        let id = controller.register(session);

        assert_eq!(controller.peer_status(peer_id), PeerSyncStatus::Unavailable);
        controller.identify(id, peer_id, vec![1, 2, 3]);
        assert_eq!(controller.peer_status(peer_id), PeerSyncStatus::Online);
        controller.set_syncing(id, true);
        assert_eq!(controller.peer_status(peer_id), PeerSyncStatus::Syncing);
        controller.set_syncing(id, false);
        assert_eq!(controller.peer_status(peer_id), PeerSyncStatus::Online);
        controller.unregister(id);
        assert_eq!(controller.peer_status(peer_id), PeerSyncStatus::Unavailable);
    }

    #[test]
    fn broadcast_skips_sender() {
        let mut controller = controller();
        let (first, mut first_rx) = session(SessionKind::Inbound);
        let (second, mut second_rx) = session(SessionKind::Inbound);
        let first_id = controller.register(first);
        controller.register(second);

        let delivered = controller.broadcast(Some(first_id), &SyncMessage::Ping);

        assert_eq!(delivered, 1);
        assert!(first_rx.try_recv().is_err());
        assert!(second_rx.try_recv().is_ok());
    }
}
