//! Registry of connected sync clients.
//!
//! A single [`SyncController`] tracks every live `/sync` socket, regardless of
//! whether this instance accepted the connection or opened it itself.

use std::collections::HashMap;
use std::net::SocketAddr;

use tokio::sync::mpsc;
use uuid::Uuid;

use super::protocol::SyncMessage;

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
        self.sessions.remove(&id)
    }

    /// Records the identity advertised by the peer during the handshake.
    pub fn identify(&mut self, id: Uuid, peer_id: Uuid, site_id: Vec<u8>) {
        if let Some(session) = self.sessions.get_mut(&id) {
            session.peer_id = Some(peer_id);
            session.site_id = Some(site_id);
        }
    }

    /// Associates a session with the peer it was dialed for, before the
    /// handshake completes.
    pub fn set_peer_hint(&mut self, id: Uuid, peer_id: Uuid) {
        if let Some(session) = self.sessions.get_mut(&id) {
            session.peer_id = Some(peer_id);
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
        self.sessions.clear();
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
