use anyhow::anyhow;
use std::net::{Ipv4Addr, SocketAddr};
use tokio::net::UdpSocket;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::contract::discovery::DiscoveryService;
use crate::dto::DiscoveredPeer;

use super::{Config, Message};

pub struct Service {
    cfg: Config,
    id: Uuid,
    bcast: UdpSocket,
    listen: UdpSocket,
}

impl Service {
    pub async fn new(cfg: Config) -> anyhow::Result<Self> {
        let bcast = UdpSocket::bind(SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0))).await?;
        bcast.set_broadcast(true)?;

        let listen = UdpSocket::bind(SocketAddr::from((
            Ipv4Addr::UNSPECIFIED,
            cfg.discovery_port,
        )))
        .await?;

        Ok(Self {
            cfg,
            id: Uuid::new_v4(),
            bcast,
            listen,
        })
    }

    /// Identity this instance announces over UDP.
    ///
    /// Also used as the sync peer id so discovery and sync agree on who a peer
    /// is.
    pub fn id(&self) -> Uuid {
        self.id
    }
}

impl DiscoveryService for Service {
    async fn broadcast(&self, cancel: &CancellationToken) -> anyhow::Result<()> {
        let payload = serde_json::to_vec(&Message::Announce {
            id: self.id,
            port: self.cfg.service_port,
        })?;

        loop {
            tokio::select! {
                _ = cancel.cancelled() => return Ok(()),
                _ = tokio::time::sleep(self.cfg.interval) => {}
            }
            for target in &self.cfg.broadcast_targets {
                if let Err(err) = self.bcast.send_to(&payload, target).await {
                    tracing::warn!(?err, %target, "failed to send discovery broadcast");
                }
            }
        }
    }

    async fn listen(
        &self,
        cancel: &CancellationToken,
        tx: mpsc::Sender<DiscoveredPeer>,
    ) -> anyhow::Result<()> {
        const BUF_SIZE: usize = 1024;

        let mut buf = [0u8; BUF_SIZE];
        loop {
            let (len, from) = tokio::select! {
                _ = cancel.cancelled() => return Ok(()),
                res = self.listen.recv_from(&mut buf) => res?,
            };

            let msg: Message = match serde_json::from_slice(&buf[..len]) {
                Ok(msg) => msg,
                Err(err) => {
                    tracing::warn!(?err, "failed to parse discovery message");
                    continue;
                }
            };

            if msg.id() == &self.id {
                continue;
            }

            let peer = DiscoveredPeer {
                id: *msg.id(),
                addr: SocketAddr::from((from.ip(), msg.port())),
            };
            if tx.send(peer).await.is_err() {
                return Err(anyhow!("failed to send discovered peer"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::Arc;
    use std::time::Duration;

    use tokio::sync::mpsc;
    use tokio::time::timeout;

    use crate::discovery::Message;

    fn broadcast(port: u16) -> SocketAddr {
        SocketAddr::from((Ipv4Addr::BROADCAST, port))
    }

    #[tokio::test]
    async fn two_instances_discover_each_other() {
        const A_SERVICE: u16 = 9001;
        const B_SERVICE: u16 = 9002;
        const A_DISCOVERY: u16 = 50001;
        const B_DISCOVERY: u16 = 50002;

        let a = Arc::new(
            Service::new(
                Config::new(A_SERVICE, A_DISCOVERY)
                    .with_broadcast_targets(vec![broadcast(B_DISCOVERY)])
                    .with_interval(Duration::from_millis(100)),
            )
            .await
            .expect("bind service a"),
        );
        let b = Arc::new(
            Service::new(
                Config::new(B_SERVICE, B_DISCOVERY)
                    .with_broadcast_targets(vec![broadcast(A_DISCOVERY)])
                    .with_interval(Duration::from_millis(100)),
            )
            .await
            .expect("bind service b"),
        );

        let (tx_a, mut rx_a) = mpsc::channel(16);
        let (tx_b, mut rx_b) = mpsc::channel(16);

        let a_task = Arc::clone(&a);
        let b_task = Arc::clone(&b);
        let cancel = CancellationToken::new();
        let cancel_a = cancel.clone();
        let cancel_b = cancel.clone();
        tokio::spawn(async move { a_task.broadcast(&cancel_a).await });
        tokio::spawn(async move { b_task.broadcast(&cancel_b).await });
        tokio::spawn({
            let a_task = Arc::clone(&a);
            let cancel = cancel.clone();
            async move { a_task.listen(&cancel, tx_a).await }
        });
        tokio::spawn({
            let b_task = Arc::clone(&b);
            let cancel = cancel.clone();
            async move { b_task.listen(&cancel, tx_b).await }
        });

        let a_seen = timeout(Duration::from_secs(5), rx_a.recv())
            .await
            .expect("timeout waiting for a")
            .expect("channel a closed");
        let b_seen = timeout(Duration::from_secs(5), rx_b.recv())
            .await
            .expect("timeout waiting for b")
            .expect("channel b closed");

        assert_eq!(a_seen.addr.port(), B_SERVICE);
        assert_eq!(b_seen.addr.port(), A_SERVICE);

        cancel.cancel();
    }

    #[tokio::test]
    async fn own_announce_is_filtered() {
        const SERVICE: u16 = 9003;
        const DISCOVERY: u16 = 50003;

        let service = Arc::new(
            Service::new(
                Config::new(SERVICE, DISCOVERY)
                    .with_broadcast_targets(vec![broadcast(DISCOVERY)])
                    .with_interval(Duration::from_millis(50)),
            )
            .await
            .expect("bind service"),
        );

        let (tx, mut rx) = mpsc::channel(16);
        let cancel = CancellationToken::new();

        tokio::spawn({
            let service = Arc::clone(&service);
            let cancel = cancel.clone();
            async move { service.broadcast(&cancel).await }
        });
        tokio::spawn({
            let service = Arc::clone(&service);
            let cancel = cancel.clone();
            async move { service.listen(&cancel, tx).await }
        });

        assert!(
            timeout(Duration::from_millis(500), rx.recv())
                .await
                .is_err(),
            "service should filter out its own announce"
        );

        cancel.cancel();
    }

    #[test]
    fn round_trip() {
        let msg = Message::Announce {
            id: Uuid::from_u128(0x1234_5678_9abc_def0_1234_5678_9abc_def0),
            port: 4000,
        };
        let json = serde_json::to_string(&msg).unwrap();
        assert_eq!(
            json,
            r#"{"type":"announce","id":"12345678-9abc-def0-1234-56789abcdef0","port":4000}"#
        );
        let back: Message = serde_json::from_str(&json).unwrap();
        assert_eq!(back, msg);
    }

    #[test]
    fn rejects_unknown_type() {
        assert!(serde_json::from_str::<Message>(r#"{"type":"leave"}"#).is_err());
    }
}
