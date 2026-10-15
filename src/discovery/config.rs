use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

pub const DEFAULT_PORT: u16 = 45678;
pub const DEFAULT_INTERVAL: Duration = Duration::from_secs(3);

#[derive(Debug, Clone)]
pub struct Config {
    pub service_port: u16,
    pub service_ip: Option<Ipv4Addr>,
    pub discovery_port: u16,
    pub broadcast_targets: Vec<SocketAddr>,
    pub interval: Duration,
}

impl Config {
    pub fn new(service_port: u16, discovery_port: u16) -> Self {
        Self {
            service_port,
            service_ip: None,
            discovery_port,
            broadcast_targets: vec![SocketAddr::from((Ipv4Addr::BROADCAST, discovery_port))],
            interval: DEFAULT_INTERVAL,
        }
    }

    pub fn with_service_ip(mut self, ip: Ipv4Addr) -> Self {
        self.service_ip = Some(ip);
        self
    }

    pub fn with_broadcast_targets(mut self, targets: Vec<SocketAddr>) -> Self {
        self.broadcast_targets = targets;
        self
    }

    pub fn with_interval(mut self, interval: Duration) -> Self {
        self.interval = interval;
        self
    }
}
