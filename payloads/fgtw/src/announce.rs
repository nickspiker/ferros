//! This device's own addresses, published to fgtw.org's phonebook as one signed set (docs/FLEET-SESSION.md "What ferros lacks", item 0; owner, 2026-12-16: "the phonebook not getting distributed among everyone proper is causing a lot of problems").
//! Pure: no syscall, no clock, so the entry list, the comparison and the wait are tested on the host (the tests below); the calls and the signature are main.rs `announce_step`.
//! The set holds what `ip` says this device has and nothing more: no reflexive address is made up here.

use alloc::vec::Vec;
use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use fgtw::phonebook::{AddrKind, SetAddr};

/// The bytes of `ip`'s INFO reply this reads (payloads/ip op 3): the IPv4 address at 6, the IPv6 global address at 34, the flags at 50.
pub const INFO_BYTES: usize = 1 << 6;
/// The flags this service's announce follows (INFO's byte): an IPv4 route, an IPv6 route, the cellular call, a person present.
pub const FLAGS: u8 = (1 << 4) - 1;
/// The addresses another device could reach this one at, from INFO's reply: the IPv4 address traffic leaves with when there is an IPv4 route, and the IPv6 global address when there is an IPv6 route, each at `port` and stamped `seen`.
/// Both are bound on this device's own interfaces, so both are `AddrKind::Interface`.
/// The rule for which addresses go is Photon's (its `reachable_own`): a usable LAN IPv4 (never loopback, link-local or the CLAT block), and an IPv6 address that is global unicast (2000::/3) or unique-local (fc00::/7).
/// The IPv6 link-local address is left out, as Photon leaves it out: it needs a scope no other device can know.
pub fn entries(info: &[u8; INFO_BYTES], port: u16, seen: i64) -> Vec<SetAddr> {
    let mut out = Vec::new();
    let flags = info[50];
    let mut push = |ip: IpAddr| {
        let addr = SocketAddr::new(ip, port);
        // The gate every reader holds a set's entries to (fgtw::phonebook::address_set_entries): an entry it would drop is not sent.
        if !fgtw::traverse::gather::is_bogus_addr(&addr) {
            out.push(SetAddr { addr, kind: AddrKind::Interface, seen });
        }
    };
    if flags & 1 != 0 {
        let v4 = Ipv4Addr::new(info[6], info[7], info[8], info[9]);
        if fgtw::traverse::gather::is_usable_lan_ipv4(v4) {
            push(IpAddr::V4(v4));
        }
    }
    if flags & 2 != 0 {
        let mut b = [0u8; 16];
        b.copy_from_slice(&info[34..50]);
        // G#20 in the top three bits is 2000::/3, G#FC in the top seven is fc00::/7.
        if b[0] & 0xE0 == 0x20 || b[0] & 0xFE == 0xFC {
            push(IpAddr::V6(Ipv6Addr::from(b)));
        }
    }
    out
}

/// Whether two sets name the same addresses of the same kinds, in any order, whatever their `seen` stamps.
/// A set the same as the one last published is not published again.
pub fn same_set(a: &[SetAddr], b: &[SetAddr]) -> bool {
    let within = |x: &[SetAddr], y: &[SetAddr]| x.iter().all(|e| y.iter().any(|f| f.addr == e.addr && f.kind == e.kind));
    within(a, b) && within(b, a)
}

/// Where the announce stands (main.rs `announce_step`).
pub struct Announce {
    /// What the last pass saw: whether the device is bound with roots in hand, INFO's flags (`FLAGS`), whether Eagle time is known, and whether the fleet's chain is held. A change is the edge that makes a publish due.
    pub edge: (bool, u8, bool, bool),
    /// A publish is owed: an edge came, and the set it would send has not been compared or sent yet.
    pub due: bool,
    /// The set fgtw.org last took from this device under the identity in hand.
    pub published: Option<Vec<SetAddr>>,
}

impl Announce {
    pub fn new() -> Self {
        Announce { edge: (false, 0, false, false), due: false, published: None }
    }

    /// The last pass's facts against this one's: a change makes a publish due.
    /// No clock is kept (owner, 2026-12-16, of the wait after a failure: "drop"): a try that fails is tried again at the next edge and not before.
    pub fn follow(&mut self, edge: (bool, u8, bool, bool)) {
        if edge != self.edge {
            self.edge = edge;
            self.due = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PORT: u16 = 4383;

    fn info(v4: [u8; 4], v6: [u8; 16], flags: u8) -> [u8; INFO_BYTES] {
        let mut i = [0u8; INFO_BYTES];
        i[6..10].copy_from_slice(&v4);
        // A link-local address is always there, and never published.
        i[18] = 0xFE;
        i[19] = 0x80;
        i[33] = 1;
        i[34..50].copy_from_slice(&v6);
        i[50] = flags;
        i
    }

    fn global() -> [u8; 16] {
        let mut b = [0u8; 16];
        b[0] = 0x20;
        b[1] = 0x01;
        b[2] = 0x0D;
        b[3] = 0xB8;
        b[15] = 7;
        b
    }

    #[test]
    fn both_families_when_both_routes_are_up() {
        let e = entries(&info([192, 168, 1, 156], global(), 3), PORT, 9);
        assert_eq!(e.len(), 2);
        assert_eq!(e[0].addr, "192.168.1.156:4383".parse().unwrap());
        assert_eq!(e[1].addr, "[2001:db8::7]:4383".parse().unwrap());
        assert!(e.iter().all(|a| a.kind == AddrKind::Interface && a.seen == 9));
    }

    #[test]
    fn a_family_without_a_route_is_not_published() {
        // The address bytes are there, the route is not: INFO's flags decide.
        assert_eq!(entries(&info([192, 168, 1, 156], global(), 1), PORT, 0).len(), 1);
        assert_eq!(entries(&info([192, 168, 1, 156], global(), 2), PORT, 0).len(), 1);
        assert!(entries(&info([192, 168, 1, 156], global(), 0), PORT, 0).is_empty());
        // The cellular and person bits alone publish nothing.
        assert!(entries(&info([192, 168, 1, 156], global(), 12), PORT, 0).is_empty());
    }

    #[test]
    fn addresses_no_device_could_reach_are_left_out() {
        // The CLAT block, IPv4 link-local, loopback, unspecified.
        for v4 in [[192, 0, 0, 4], [169, 254, 3, 4], [127, 0, 0, 1], [0, 0, 0, 0]] {
            assert!(entries(&info(v4, [0; 16], 1), PORT, 0).is_empty(), "{v4:?}");
        }
        // IPv6 link-local, unspecified, multicast.
        let mut ll = [0u8; 16];
        ll[0] = 0xFE;
        ll[1] = 0x80;
        ll[15] = 1;
        let mut mc = [0u8; 16];
        mc[0] = 0xFF;
        mc[1] = 2;
        for v6 in [ll, [0u8; 16], mc] {
            assert!(entries(&info([0; 4], v6, 2), PORT, 0).is_empty(), "{v6:?}");
        }
        // Unique-local is the LAN, and goes.
        let mut ula = [0u8; 16];
        ula[0] = 0xFD;
        ula[15] = 1;
        assert_eq!(entries(&info([0; 4], ula, 2), PORT, 0).len(), 1);
        // The carrier's shared space is an interface's address like any other.
        assert_eq!(entries(&info([100, 89, 95, 206], [0; 16], 1), PORT, 0).len(), 1);
        // Port zero is nowhere a device listens.
        assert!(entries(&info([192, 168, 1, 156], global(), 3), 0, 0).is_empty());
    }

    #[test]
    fn a_set_built_here_reads_back_whole() {
        let e = entries(&info([192, 168, 1, 156], global(), 3), PORT, 1 << 40);
        let blob = fgtw::phonebook::address_set_blob(&e, 1 << 40);
        let back = fgtw::phonebook::address_set_entries(&blob).unwrap();
        assert!(same_set(&e, &back));
        assert_eq!(back.len(), 2);
    }

    #[test]
    fn same_set_ignores_order_and_seen() {
        let a = entries(&info([192, 168, 1, 156], global(), 3), PORT, 1);
        let mut b = entries(&info([192, 168, 1, 156], global(), 3), PORT, 2);
        b.reverse();
        assert!(same_set(&a, &b));
        assert!(same_set(&[], &[]));
    }

    #[test]
    fn same_set_tells_a_change() {
        let a = entries(&info([192, 168, 1, 156], global(), 3), PORT, 1);
        // Another address, one fewer, another port, another kind.
        assert!(!same_set(&a, &entries(&info([192, 168, 1, 157], global(), 3), PORT, 1)));
        assert!(!same_set(&a, &entries(&info([192, 168, 1, 156], global(), 1), PORT, 1)));
        assert!(!same_set(&entries(&info([192, 168, 1, 156], global(), 1), PORT, 1), &a));
        assert!(!same_set(&a, &entries(&info([192, 168, 1, 156], global(), 3), PORT + 1, 1)));
        let mut k = a.clone();
        k[0].kind = AddrKind::Reflexive;
        assert!(!same_set(&a, &k));
        assert!(!same_set(&a, &[]));
    }

    #[test]
    fn an_edge_makes_a_publish_due() {
        let mut a = Announce::new();
        assert!(!a.due);
        a.follow((false, 0, false, false));
        assert!(!a.due, "nothing changed");
        a.follow((true, 3, true, true));
        assert!(a.due);
        // A try that failed waits for the next edge.
        a.due = false;
        a.follow((true, 3, true, true));
        assert!(!a.due);
        a.follow((true, 7, true, true));
        assert!(a.due);
    }
}
