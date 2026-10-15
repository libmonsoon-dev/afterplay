use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Message {
    Announce { id: Uuid, port: u16 },
}

impl Message {
    pub fn id(&self) -> &Uuid {
        match self {
            Message::Announce { id, .. } => id,
        }
    }

    pub fn port(&self) -> u16 {
        match self {
            Message::Announce { port, .. } => *port,
        }
    }
}
