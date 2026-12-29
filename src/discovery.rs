//! Who is on the local network, and that the bridge is: mDNS, with no server and no cloud.

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV6};

use mdns_sd::{DaemonEvent, IfKind, ResolvedService, ScopedIp, ServiceDaemon, ServiceEvent, ServiceInfo};
use tokio::sync::{Notify, watch};

use crate::prism::link::{Me, Phone};
use crate::prism::sync;
use crate::prism::wire::{COMPUTER, VERSION};
use crate::util::shown;

const HANDOFF: &str = "_prismconnect._tcp.local.";
const SYNC: &str = "_prismsync._tcp.local.";
const AERI: &str = "_aeri._tcp.local.";
/// A network with more of them than this is no home's.
const MOST: usize = 64;

/// One of the services found.
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    pub name: String,
    /// The device's id. For the sync link, its announcement's number.
    pub id: String,
    /// The sync link's marks.
    tags: String,
    pub at: Vec<SocketAddr>,
}

/// By the services' full names.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub handoff: BTreeMap<String, Seen>,
    pub sync: BTreeMap<String, Seen>,
    pub aeri: BTreeMap<String, Seen>,
}

impl Found {
    pub fn handoff_of(&self, device: &str) -> Vec<SocketAddr> {
        in_turn(self.handoff.values().filter(|s| s.id == device))
    }

    pub fn sync_of(&self, p: &Phone) -> Vec<SocketAddr> {
        in_turn(self.sync.values().filter(|s| sync::announces(&s.id, &s.tags, p)))
    }

    pub fn aeri_of(&self, id: &str) -> Vec<SocketAddr> {
        in_turn(self.aeri.values().filter(|s| s.id == id))
    }

    fn of(&mut self, kind: &str) -> &mut BTreeMap<String, Seen> {
        match kind {
            HANDOFF => &mut self.handoff,
            SYNC => &mut self.sync,
            _ => &mut self.aeri,
        }
    }
}

/// Whether an address is in a home's network or a private one, the only ones that are talked to:
/// private and link-local IPv4, unique local (Tailscale's among them) and link-local IPv6, and
/// this computer itself.
pub fn is_local(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(a) => a.is_private() || a.is_link_local() || a.is_loopback(),
        IpAddr::V6(a) => a.is_unique_local() || a.is_unicast_link_local() || a.is_loopback(),
    }
}

/// Interfaces with only containers and virtual machines behind them.
fn is_virtual(name: &str) -> bool {
    ["docker", "veth", "br-", "virbr", "vmnet", "podman", "lxc"].iter().any(|p| name.starts_with(p))
}

/// This computer's addresses in its home network, for a phone to be told outright. Its own
/// loopback only if that's asked for by name, as the tests do.
pub fn addresses(only: &[String]) -> Vec<Ipv4Addr> {
    let all = if_addrs::get_if_addrs().unwrap_or_default();
    let mine = all.iter().filter(|i| if only.is_empty() { !is_virtual(&i.name) } else { only.contains(&i.name) });
    mine.filter_map(|i| match i.ip() {
        IpAddr::V4(a) if a.is_private() || a.is_loopback() && !only.is_empty() => Some(a),
        _ => None,
    })
    .take(3)
    .collect()
}

/// Where to look for a device that several say they are, as anybody can: the first address of each
/// before the second of any.
fn in_turn<'a>(them: impl Iterator<Item = &'a Seen>) -> Vec<SocketAddr> {
    let mut all: Vec<_> = them.flat_map(|s| s.at.iter().enumerate()).collect();
    all.sort_by_key(|(n, _)| *n);
    all.into_iter().map(|(_, a)| *a).collect()
}

/// `a`, the addresses a device names itself, before what its announcement resolved to: older
/// Androids resolve theirs to one that can't be reached.
fn places(s: &ResolvedService) -> Vec<SocketAddr> {
    let named = s.get_property_val_str("a").unwrap_or_default().split(',').take(3).filter_map(|a| Some(IpAddr::V4(a.trim().parse().ok()?)));
    let mut all: Vec<SocketAddr> = named.map(|ip| SocketAddr::new(ip, s.get_port())).collect();
    let mut resolved: Vec<SocketAddr> = s
        .get_addresses()
        .iter()
        .map(|a| match a {
            ScopedIp::V6(v6) if v6.addr().is_unicast_link_local() => {
                SocketAddrV6::new(*v6.addr(), s.get_port(), 0, v6.scope_id().index).into()
            }
            a => SocketAddr::new(a.to_ip_addr(), s.get_port()),
        })
        .collect();
    resolved.sort_by_key(|a| match a {
        SocketAddr::V4(_) => 0,
        SocketAddr::V6(a) => 1 + u8::from(a.ip().is_unicast_link_local()),
    });
    all.extend(resolved);
    let mut kept: Vec<SocketAddr> = Vec::new();
    for a in all {
        if is_local(a.ip()) && !a.ip().is_loopback() && a.port() != 0 && !kept.contains(&a) {
            kept.push(a);
        }
    }
    kept.truncate(5);
    kept
}

pub struct Announced {
    pub handoff: u16,
    pub sync: u16,
}

pub struct Discovery {
    mdns: ServiceDaemon,
    me: Me,
    only: Vec<String>,
    ports: Announced,
    /// The full names announced now.
    ours: std::cell::RefCell<Vec<String>>,
}

impl Discovery {
    /// `only`: the interfaces to use, all the real ones if there are none.
    pub fn new(me: Me, only: Vec<String>, ports: Announced) -> mdns_sd::Result<Self> {
        let mdns = ServiceDaemon::new()?;
        // How soon another network is noticed, against how often the interfaces are looked through.
        mdns.set_ip_check_interval(10)?;
        if only.is_empty() {
            mdns.disable_interface(IfKind::Predicate(mdns_sd::IfPredicate::new(|i| i.is_loopback() || is_virtual(&i.name))))?;
        } else {
            mdns.disable_interface(IfKind::All)?;
            mdns.enable_interface(only.iter().cloned().map(IfKind::Name).collect::<Vec<_>>())?;
        }
        Ok(Self { mdns, me, only, ports, ours: Default::default() })
    }

    fn announce(&self, phones: &[Phone]) -> mdns_sd::Result<()> {
        for name in self.ours.take() {
            let _ = self.mdns.unregister(&name);
        }
        let a = addresses(&self.only);
        if a.is_empty() || phones.is_empty() {
            return Ok(());
        }
        let host = format!("prismbridge-{}.local.", self.me.device.get(..8).unwrap_or("pc"));
        let ip: Vec<IpAddr> = a.iter().map(|a| IpAddr::V4(*a)).collect();
        let a = a.iter().map(ToString::to_string).collect::<Vec<_>>().join(",");
        let version = VERSION.to_string();
        let name = format!("Prism · {}", self.me.name.chars().take(40).collect::<String>());
        let props = [("id", self.me.device.as_str()), ("v", &version), ("a", &a), ("k", COMPUTER)];
        let mut services = vec![ServiceInfo::new(HANDOFF, &name, &host, &ip[..], self.ports.handoff, &props[..])?];
        if phones.iter().any(|p| p.live) {
            let (n, t) = sync::announcement(phones);
            let name = format!("prism-{}", &n[..12]);
            services.push(ServiceInfo::new(SYNC, &name, &host, &ip[..], self.ports.sync, &[("n", n.as_str()), ("t", &t)][..])?);
        }
        for s in services {
            self.ours.borrow_mut().push(s.get_fullname().to_owned());
            self.mdns.register(s)?;
        }
        Ok(())
    }

    /// Announces the bridge while a phone is paired, and keeps `found` as it is on the network.
    /// `changed`: something came, went or moved.
    pub async fn run(
        &self,
        mut paired: watch::Receiver<Vec<Phone>>,
        found: &watch::Sender<Found>,
        changed: &Notify,
    ) -> mdns_sd::Result<()> {
        let (handoff, sync, aeri) = (self.mdns.browse(HANDOFF)?, self.mdns.browse(SYNC)?, self.mdns.browse(AERI)?);
        let monitor = self.mdns.monitor()?;
        // An announcement's number is good for as long as Prism's own are.
        let mut renew = tokio::time::interval(std::time::Duration::from_secs(6 * 3600));
        loop {
            let event = tokio::select! {
                e = handoff.recv_async() => e,
                e = sync.recv_async() => e,
                e = aeri.recv_async() => e,
                e = monitor.recv_async() => {
                    match e {
                        Ok(DaemonEvent::IpAdd(_) | DaemonEvent::IpDel(_)) => {
                            self.say(&paired);
                            changed.notify_waiters();
                        }
                        Ok(DaemonEvent::Error(e)) => log::debug!("mDNS: {e}"),
                        Ok(_) => {}
                        Err(_) => return Ok(()),
                    }
                    continue;
                }
                p = paired.changed() => {
                    if p.is_err() {
                        return Ok(());
                    }
                    self.say(&paired);
                    continue;
                }
                _ = renew.tick() => {
                    self.say(&paired);
                    continue;
                }
            };
            let Ok(event) = event else { return Ok(()) };
            let news = found.send_if_modified(|f| match event {
                ServiceEvent::ServiceResolved(s) if self.ours.borrow().iter().all(|o| o != s.get_fullname()) => {
                    let text = |k: &str| s.get_property_val_str(k).unwrap_or_default().to_owned();
                    let kind = s.get_primary_type().to_owned();
                    let name = s.get_fullname().trim_end_matches(&kind).trim_end_matches('.').trim_start_matches("Prism · ");
                    let seen = Seen {
                        name: shown(&name.replace('\\', ""), 60),
                        id: if kind == SYNC { text("n") } else { text("id") },
                        tags: text("t"),
                        at: places(&s),
                    };
                    let all = f.of(&kind);
                    // A television or a computer is nothing to hand music to from here.
                    let wanted = !seen.at.is_empty()
                        && !(kind == HANDOFF && (s.get_property_val_str("tv").is_some() || s.get_property_val_str("k") == Some(COMPUTER)));
                    if !wanted || (all.len() >= MOST && !all.contains_key(s.get_fullname())) {
                        return false;
                    }
                    all.insert(s.get_fullname().to_owned(), seen.clone()) != Some(seen)
                }
                ServiceEvent::ServiceRemoved(kind, name) => f.of(&kind).remove(&name).is_some(),
                _ => false,
            });
            if news {
                changed.notify_waiters();
            }
        }
    }

    fn say(&self, paired: &watch::Receiver<Vec<Phone>>) {
        if let Err(e) = self.announce(&paired.borrow()) {
            log::warn!("can't announce the bridge on the network: {e}");
        }
    }

    /// Takes the announcements back, so that no phone shows a bridge that's gone.
    pub async fn stop(&self) {
        for name in self.ours.take() {
            if let Ok(done) = self.mdns.unregister(&name) {
                let _ = tokio::time::timeout(std::time::Duration::from_millis(500), done.recv_async()).await;
            }
        }
        let _ = self.mdns.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_false_announcement_doesnt_hide_the_phone() {
        let at = |n: u8| SocketAddr::from(([192, 168, 1, n], 1));
        let seen = |id: &str, n: &[u8]| Seen {
            name: String::new(),
            id: id.to_owned(),
            tags: String::new(),
            at: n.iter().map(|n| at(*n)).collect(),
        };
        let all = [("a", seen("phone", &[1, 2, 3])), ("b", seen("other", &[4])), ("c", seen("phone", &[5, 6]))];
        let found = Found { handoff: all.map(|(name, s)| (name.to_owned(), s)).into(), ..Default::default() };
        assert_eq!(found.handoff_of("phone"), [1, 5, 2, 6, 3].map(at));
    }

    #[test]
    fn only_private_networks_are_talked_to() {
        for yes in [
            "192.168.1.9",
            "10.0.0.2",
            "172.16.3.4",
            "169.254.1.1",
            "127.0.0.1",
            "::1",
            "fe80::1",
            "fd7a:115c:a1e0::1",
            "::ffff:192.168.1.9",
        ] {
            assert!(is_local(yes.parse().unwrap()), "{yes}");
        }
        for no in ["8.8.8.8", "100.64.0.1", "172.32.0.1", "0.0.0.0", "224.0.0.251", "2606:4700::1", "::ffff:8.8.8.8"] {
            assert!(!is_local(no.parse().unwrap()), "{no}");
        }
    }
}
