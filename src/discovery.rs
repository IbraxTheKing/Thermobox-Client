//! Les serveurs ThermoBox du réseau local, pour la page de connexion.
//!
//! 1. [`announced`] : ceux qui s'annoncent (mDNS, service `_thermobox._tcp`).
//!    La question part d'un port ordinaire et chaque serveur répond
//!    directement : rien à écouter en permanence, ni permission à demander.
//! 2. [`search`] : à la demande seulement, essaie le port 8080 des adresses du
//!    réseau de cet appareil. Trouve aussi un serveur Docker, que l'annonce ne
//!    montre pas.
//!
//! Dans les deux cas, chaque serveur trouvé est interrogé (`GET /api/server`)
//! avant d'être montré. Appels bloquants : dans un fil de travail.

use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::api;
use crate::api::models::ServerInfo;

const PORT: u16 = 8080;
const GROUP: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(224, 0, 0, 251), 5353);
const SERVICE: [&str; 3] = ["_thermobox", "_tcp", "local"];

/// Un serveur trouvé, qui a répondu.
#[derive(Clone, Debug)]
pub struct Found {
    /// L'adresse à utiliser, en HTTPS s'il le propose : « https://192.168.1.20:8443/api ».
    pub base: String,
    pub info: ServerInfo,
}

/// Les adresses IPv4 de cet appareil (sans la boucle locale).
fn addresses() -> Vec<Ipv4Addr> {
    let mut v: Vec<Ipv4Addr> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(|i| !i.is_loopback())
        .filter_map(|i| match i.ip() {
            IpAddr::V4(a) if !a.is_link_local() => Some(a),
            _ => None,
        })
        .collect();
    v.sort();
    v.dedup();
    v
}

/// Ceux qui s'annoncent, et un éventuel serveur sur cette machine.
pub fn announced(wait: Duration) -> Vec<Found> {
    let question = question();
    let sockets: Vec<UdpSocket> = addresses()
        .into_iter()
        .filter_map(|a| {
            let s = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::DGRAM, None).ok()?;
            s.set_multicast_if_v4(&a).ok()?;
            s.bind(&SocketAddr::from((a, 0)).into()).ok()?;
            let s: UdpSocket = s.into();
            s.set_read_timeout(Some(Duration::from_millis(100))).ok()?;
            Some(s)
        })
        .collect();
    let mut at = BTreeSet::from([SocketAddrV4::new(Ipv4Addr::LOCALHOST, PORT)]);
    let start = Instant::now();
    let mut asked = 0;
    let mut buffer = [0u8; 9000];
    while !sockets.is_empty() && start.elapsed() < wait {
        // Une seconde question à mi-chemin : un paquet se perd facilement en Wi-Fi
        if asked == 0 || (asked == 1 && start.elapsed() > wait / 2) {
            asked += 1;
            for s in &sockets {
                let _ = s.send_to(&question, GROUP);
            }
        }
        for s in &sockets {
            while let Ok((n, SocketAddr::V4(from))) = s.recv_from(&mut buffer) {
                if let Some(port) = port_of(&buffer[..n]) {
                    at.insert(SocketAddrV4::new(*from.ip(), port));
                }
            }
        }
    }
    known(at.into_iter().collect())
}

/// Essaie le port 8080 des 254 adresses voisines de chaque adresse d'ici.
pub fn search() -> Vec<Found> {
    let mut at = BTreeSet::from([SocketAddrV4::new(Ipv4Addr::LOCALHOST, PORT)]);
    // Un réseau privé seulement : jamais des adresses d'Internet
    for a in addresses().into_iter().filter(|a| a.is_private()).take(4) {
        let [x, y, z, _] = a.octets();
        at.extend((1..255).map(|n| SocketAddrV4::new(Ipv4Addr::new(x, y, z, n), PORT)));
    }
    let open = each(at.into_iter().collect(), 64, |a| TcpStream::connect_timeout(&SocketAddr::V4(a), Duration::from_millis(500)).ok().map(|_| a));
    known(open)
}

/// Ceux de `at` qui sont bien des serveurs ThermoBox, un par serveur.
fn known(at: Vec<SocketAddrV4>) -> Vec<Found> {
    let here = addresses();
    let mut found: Vec<Found> = each(at, 8, |a| {
        let base = format!("http://{a}/api");
        let info = api::server_info_within(&base, Duration::from_secs(4)).ok()?;
        // Un autre programme sur le même port répond autre chose
        if info.name != "ThermoBox" {
            return None;
        }
        // Le serveur de cette machine, vu aussi par son adresse : une seule fois
        let ip = if here.contains(a.ip()) { Ipv4Addr::LOCALHOST } else { *a.ip() };
        Some(Found { base: base_of(ip, a.port(), info.https_port), info })
    });
    found.sort_by(|a, b| a.base.cmp(&b.base));
    found.dedup_by(|a, b| a.base == b.base);
    found
}

fn base_of(ip: Ipv4Addr, port: u16, https: Option<u16>) -> String {
    let host = if ip == Ipv4Addr::LOCALHOST { "localhost".to_string() } else { ip.to_string() };
    match https {
        Some(p) => format!("https://{host}:{p}/api"),
        None => format!("http://{host}:{port}/api"),
    }
}

/// `f` sur chaque élément, dans `threads` fils au plus.
fn each<T: Copy + Send + Sync, R: Send>(items: Vec<T>, threads: usize, f: impl Fn(T) -> Option<R> + Sync) -> Vec<R> {
    let (next, out) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    std::thread::scope(|s| {
        for _ in 0..threads.min(items.len()) {
            s.spawn(|| {
                while let Some(x) = items.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if let Some(r) = f(*x) {
                        out.lock().unwrap_or_else(|e| e.into_inner()).push(r);
                    }
                }
            });
        }
    });
    out.into_inner().unwrap_or_else(|e| e.into_inner())
}

// ── DNS ─────────────────────────────────────────────────────────────────

/// « Qui propose `_thermobox._tcp.local` ? »
fn question() -> Vec<u8> {
    let mut q = vec![0x54, 0x42, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for l in SERVICE {
        q.push(l.len() as u8);
        q.extend(l.bytes());
    }
    q.extend([0, 0, 12, 0, 1]);
    q
}

/// Le port de l'enregistrement SRV d'une réponse au sujet de ThermoBox.
fn port_of(p: &[u8]) -> Option<u16> {
    let u16_at = |i: usize| Some(u16::from_be_bytes([*p.get(i)?, *p.get(i + 1)?]));
    if u16_at(2)? & 0x8000 == 0 {
        return None;
    }
    let questions = u16_at(4)?;
    let records = u16_at(6)?.checked_add(u16_at(8)?)?.checked_add(u16_at(10)?)?;
    let mut i = 12;
    for _ in 0..questions {
        i = name(p, i)?.1 + 4;
    }
    for _ in 0..records {
        let (labels, at) = name(p, i)?;
        let (kind, length) = (u16_at(at)?, u16_at(at + 8)? as usize);
        let ours = labels.len() == 4 && labels[1..].iter().zip(SERVICE).all(|(a, b)| a.eq_ignore_ascii_case(b));
        if kind == 33 && ours {
            return u16_at(at + 14);
        }
        i = at + 10 + length;
    }
    None
}

/// Le nom écrit en `i`, et la position qui suit.
fn name(p: &[u8], mut i: usize) -> Option<(Vec<String>, usize)> {
    let (mut labels, mut end, mut jumps) = (Vec::new(), None, 0);
    loop {
        let n = *p.get(i)? as usize;
        match n {
            0 => return Some((labels, end.unwrap_or(i + 1))),
            1..=63 => {
                labels.push(String::from_utf8_lossy(p.get(i + 1..i + 1 + n)?).into_owned());
                i += n + 1;
            }
            0xC0.. => {
                jumps += 1;
                if jumps > 20 {
                    return None;
                }
                end.get_or_insert(i + 2);
                i = (n & 0x3F) << 8 | *p.get(i + 1)? as usize;
            }
            _ => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(service: &str) -> Vec<u8> {
        let mut a = vec![0, 0, 0x84, 0, 0, 1, 0, 1, 0, 0, 0, 0];
        a.extend(&question()[12..]);
        a.push(9);
        a.extend(b"ThermoBox");
        for l in [service, "_tcp"] {
            a.push(l.len() as u8);
            a.extend(l.bytes());
        }
        // « local », par renvoi à la question
        a.extend([0xC0, 12 + 11 + 5]);
        a.extend([0, 33, 0x80, 1, 0, 0, 0, 120, 0, 7, 0, 0, 0, 0, 0x1F, 0x90, 0]);
        a
    }

    #[test]
    fn port_of_an_answer() {
        assert_eq!(port_of(&answer("_thermobox")), Some(8080));
        assert_eq!(port_of(&answer("_printer")), None);
        assert_eq!(port_of(&question()), None);
        let a = answer("_thermobox");
        for n in 0..a.len() - 1 {
            assert_eq!(port_of(&a[..n]), None, "{n}");
        }
        // Un nom qui renvoie à lui-même
        assert_eq!(port_of(&[0, 0, 0x84, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0xC0, 12, 0, 0]), None);
    }

    #[test]
    fn https_when_offered() {
        assert_eq!(base_of(Ipv4Addr::new(192, 168, 1, 20), 8080, Some(8443)), "https://192.168.1.20:8443/api");
        assert_eq!(base_of(Ipv4Addr::LOCALHOST, 8080, None), "http://localhost:8080/api");
    }

    /// Sur un vrai réseau : `cargo test -- --ignored --nocapture network`
    #[test]
    #[ignore]
    fn network() {
        println!("{:#?}", announced(Duration::from_secs(2)));
        let t = Instant::now();
        println!("{:#?} {:?}", search(), t.elapsed());
    }
}
