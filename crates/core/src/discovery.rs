//! Finding the receiver on the home network with mDNS (the same thing Bonjour
//! and printers use), so nobody has to type an IP address.

use anyhow::Result;
use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use serde::Serialize;
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, UdpSocket};

const SERVICE: &str = "_linkrelay._tcp.local.";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Found {
    pub id: String,
    pub name: String,
    /// "ip:port", most useful first.
    pub addrs: Vec<String>,
}

/// This computer's home network addresses, the most likely one first. Virtual
/// machines and VPNs add addresses of their own, so there can be several.
pub fn local_addresses() -> Vec<Ipv4Addr> {
    let interfaces = if_addrs::get_if_addrs().unwrap_or_default().into_iter();
    let all = interfaces.filter(|i| !for_containers(&i.name)).filter_map(|i| match i.ip() {
        IpAddr::V4(ip) => Some(ip),
        IpAddr::V6(_) => None,
    });
    rank(all.collect(), main_address())
}

/// Docker's own networks on this computer, which nothing else can reach.
fn for_containers(interface: &str) -> bool {
    interface.starts_with("docker") || interface.starts_with("br-")
}

/// The address used to reach other networks, which is normally the real network
/// card. Connecting a UDP socket only looks up the route and sends nothing.
fn main_address() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(ip) => Some(ip),
        IpAddr::V6(_) => None,
    }
}

fn rank(mut ips: Vec<Ipv4Addr>, main: Option<Ipv4Addr>) -> Vec<Ipv4Addr> {
    ips.retain(|ip| ip.is_private() || (Some(*ip) == main && !ip.is_loopback()));
    ips.sort_by_key(|ip| (Some(*ip) != main, ip.octets()[0] != 192, *ip));
    ips.dedup();
    ips
}

/// Announces this computer until dropped.
pub struct Announcement(ServiceDaemon);

impl Drop for Announcement {
    fn drop(&mut self) {
        let _ = self.0.shutdown();
    }
}

pub fn announce(id: &str, name: &str, port: u16) -> Result<Announcement> {
    let daemon = ServiceDaemon::new()?;
    // TXT values are limited to 255 bytes, including the key.
    let short: String = name.chars().take(60).collect();
    let info = ServiceInfo::new(
        SERVICE,
        &format!("linkrelay-{id}"),
        &format!("linkrelay-{id}.local."),
        "",
        port,
        &[("id", id), ("name", short.as_str())][..],
    )?
    .enable_addr_auto();
    daemon.register(info)?;
    Ok(Announcement(daemon))
}

/// Calls `on_change` with the full list whenever it changes. Runs until dropped.
pub async fn browse(on_change: impl Fn(Vec<Found>)) -> Result<()> {
    let daemon = Announcement(ServiceDaemon::new()?);
    let events = daemon.0.browse(SERVICE)?;
    let mut found: HashMap<String, Found> = HashMap::new();
    while let Ok(event) = events.recv_async().await {
        match event {
            ServiceEvent::ServiceResolved(s) => {
                let Some(id) = s.get_property_val_str("id") else { continue };
                let mut ips: Vec<_> = s.get_addresses_v4().into_iter().filter(|ip| !ip.is_loopback()).collect();
                // Home network addresses first, then VPNs, containers and the like.
                ips.sort_by_key(|ip| (ip.octets()[0] != 192, !ip.is_private(), *ip));
                if ips.is_empty() {
                    continue;
                }
                let port = s.get_port();
                found.insert(
                    s.get_fullname().to_string(),
                    Found {
                        id: id.to_string(),
                        name: s.get_property_val_str("name").unwrap_or("Unnamed computer").to_string(),
                        addrs: ips.iter().map(|ip| format!("{ip}:{port}")).collect(),
                    },
                );
            }
            ServiceEvent::ServiceRemoved(_, fullname) => {
                found.remove(&fullname);
            }
            _ => continue,
        }
        let mut list: Vec<_> = found.values().cloned().collect();
        list.sort_by(|a, b| a.name.cmp(&b.name));
        on_change(list);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn likely_address_comes_first() {
        let ip = |s: &str| s.parse::<Ipv4Addr>().unwrap();
        let all = ["127.0.0.1", "172.20.0.1", "169.254.3.4", "192.168.56.1", "192.168.1.20", "8.8.4.4"].map(ip);
        let expected = ["192.168.1.20", "192.168.56.1", "172.20.0.1"].map(ip);
        assert_eq!(rank(all.to_vec(), Some(ip("192.168.1.20"))), expected);
        assert_eq!(rank(all.to_vec(), None)[2], ip("172.20.0.1"));
        assert_eq!(rank(all.to_vec(), Some(ip("8.8.4.4")))[0], ip("8.8.4.4"), "some networks use public addresses");
        assert!(rank(vec![], None).is_empty());
    }
}
