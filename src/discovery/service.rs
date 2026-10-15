use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use anyhow::anyhow;
use tokio::net::UdpSocket;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::contract::discovery::DiscoveryService;

use super::{Config, Message};

pub struct Service {
    cfg: Config,
    local_addr: SocketAddr,
    bcast: UdpSocket,
    listen: UdpSocket,
}

impl Service {
    pub async fn new(cfg: Config) -> anyhow::Result<Self> {
        let ip = match cfg.service_ip {
            Some(ip) => ip,
            None => local_ipv4()?,
        };
        let local_addr = SocketAddr::from((ip, cfg.service_port));

        let bcast = UdpSocket::bind(SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0))).await?;
        bcast.set_broadcast(true)?;

        let listen = UdpSocket::bind(SocketAddr::from((
            Ipv4Addr::UNSPECIFIED,
            cfg.discovery_port,
        )))
        .await?;

        Ok(Self {
            cfg,
            local_addr,
            bcast,
            listen,
        })
    }
}

fn local_ipv4() -> anyhow::Result<Ipv4Addr> {
    if_addrs::get_if_addrs()?
        .into_iter()
        .find_map(|iface| match iface.ip() {
            IpAddr::V4(ip) if !ip.is_loopback() => Some(ip),
            _ => None,
        })
        .ok_or_else(|| anyhow::anyhow!("no non-loopback IPv4 interface found"))
}

impl DiscoveryService for Service {
    async fn broadcast(&self, cancel: &CancellationToken) -> anyhow::Result<()> {
        let payload = serde_json::to_vec(&Message::Announce {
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
        tx: mpsc::Sender<SocketAddr>,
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

            let addr = SocketAddr::from((from.ip(), msg.port()));
            if !forwardable(self.local_addr, addr) {
                continue;
            }

            if tx.send(addr).await.is_err() {
                return Err(anyhow!("failed to send discovered address"));
            }
        }
        Ok(())
    }
}

fn forwardable(own: SocketAddr, received: SocketAddr) -> bool {
    own != received
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::Arc;
    use std::time::Duration;

    use tokio::sync::mpsc;
    use tokio::time::timeout;

    use crate::discovery::Message;

    fn addr(port: u16) -> SocketAddr {
        SocketAddr::from(([192, 168, 1, 10], port))
    }

    fn loopback(port: u16) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], port))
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
                    .with_service_ip(Ipv4Addr::LOCALHOST)
                    .with_broadcast_targets(vec![loopback(B_DISCOVERY)])
                    .with_interval(Duration::from_millis(100)),
            )
            .await
            .expect("bind service a"),
        );
        let b = Arc::new(
            Service::new(
                Config::new(B_SERVICE, B_DISCOVERY)
                    .with_service_ip(Ipv4Addr::LOCALHOST)
                    .with_broadcast_targets(vec![loopback(A_DISCOVERY)])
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

        assert_eq!(a_seen, loopback(B_SERVICE));
        assert_eq!(b_seen, loopback(A_SERVICE));

        cancel.cancel();
    }

    #[test]
    fn round_trip() {
        let msg = Message::Announce { port: 4000 };
        let json = serde_json::to_string(&msg).unwrap();
        assert_eq!(json, r#"{"type":"announce","port":4000}"#);
        let back: Message = serde_json::from_str(&json).unwrap();
        assert_eq!(back, msg);
    }

    #[test]
    fn rejects_unknown_type() {
        assert!(serde_json::from_str::<Message>(r#"{"type":"leave"}"#).is_err());
    }

    #[test]
    fn self_filter() {
        assert!(!forwardable(addr(4000), addr(4000)));
        assert!(forwardable(addr(4000), addr(4001)));
    }
}
