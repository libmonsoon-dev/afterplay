//! Peer-to-peer database synchronisation over websockets.
//!
//! Each instance both accepts `/api/v1/sync` connections and dials the peers it
//! discovers over UDP. Connected clients are tracked in [`SyncController`] and
//! the actual data exchange is driven by the shared engine in [`session`].

pub mod client;
pub mod controller;
pub mod manager;
pub mod protocol;
pub mod session;

pub use controller::{SessionKind, SyncController, SyncIdentity, SyncSession};
pub use protocol::{Change, SyncMessage, SyncValue};
