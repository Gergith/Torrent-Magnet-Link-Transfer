//! Finding the receiver on the home network with mDNS (the same thing Bonjour
//! and printers use), so nobody has to type an IP address.

use anyhow::Result;
use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use serde::Serialize;
use std::collections::HashMap;

const SERVICE: &str = "_linkrelay._tcp.local.";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Found {
    pub id: String,
    pub name: String,
    /// "ip:port", most useful first.
    pub addrs: Vec<String>,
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
