//! Lumis's way to the network: chameleon's fetch (`chameleon::set_fetch`), which brings the colour target's measurements (and a newer profiles bundle) from the calibration server the first time a target is scanned. A plain HTTP GET over the ip server's client TCP (ferros_rt `tcp`) on the network right's slot, the response decoded by ferros_kist's (`fetch::Response`: by length, in chunks, or up to the close).
//! The network is asked for at the person's tap, as the camera and Bluetooth are (docs/KISTS.md "Asking at use"): the calibration's scan runs on from the tap on the calibration button, and only a target whose measurements Lumis does not hold yet reaches here, so the question is put under that tap's ticket, and the scan waits for the answer on the rights' bell.
//! Plain HTTP: ferros speaks no TLS. The server answers port 80 as it answers 443, and nothing fetched is taken on the wire's word: chameleon verifies every document against the VERICHROME key before it keeps it.

use crate::sys;
use ferros_kist::fetch::{split_url, Response};
use ferros_rt::tcp::{self, Family, Ip, Until};
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

/// The network right's slot: the fourth asked want (camera 7, items 8, bluetooth 9, udp 10; KISTS.md "The slots", tools/lumis-kist.sh).
pub const UDP: u64 = 10;

/// A connection that brings nothing for this long is given up: a server gone silent mid-body would hold the scan for ever (sat's `net` and Mahere's rule and length).
const STALL: Duration = Duration::from_secs(1 << 5);

/// The most body a fetch takes (WHY: the server's bytes are external input, and the body is held whole in memory until chameleon verifies it; the profiles bundle is 7914 bytes and a target's measurements well under 2^20, so 2^24 is room and a bound against a server that sends without end).
const BODY_MOST: usize = 1 << 24;

/// `url`'s body, or why not; said on the console either way. An `https://` URL is fetched as `http://` (above).
pub fn get(url: &str) -> Result<Vec<u8>, String> {
    let r = fetch(url);
    match &r {
        Ok(b) => println!("lumis: fetched {url}: A#{} bytes", b.len()),
        Err(e) => println!("lumis: fetch {url}: {e}"),
    }
    r
}

fn fetch(url: &str) -> Result<Vec<u8>, String> {
    network()?;
    let plain = match url.strip_prefix("https://") {
        Some(rest) => format!("http://{rest}"),
        None => url.to_owned(),
    };
    let (host, port, path) = split_url(&plain).ok_or("not an http URL")?;
    let ip = Ip::at(UDP);
    let until = Until::after(STALL);
    // An address written out is itself; a name is ip's to resolve.
    let addr = match host.parse::<IpAddr>() {
        Ok(a) => a,
        Err(_) => ip.resolve(host, Family::Any, until).map_err(|e| format!("{host} did not resolve: {e:?}"))?,
    };
    let conn = tcp::Conn::connect(ip, SocketAddr::new(addr, port), until).map_err(|e| format!("no connection to {host}: {e:?}"))?;
    let got = exchange(&conn, host, path);
    // Let go without a close: ip frees a connection its app has not asked about for 32 s and gives its handle to the next CONNECT, so a close sent after a stall that long could close another app's connection (sat's `net`, plain_http `Conn::abandon`).
    std::mem::forget(conn);
    got
}

/// The request written and the response read, to its end or the server's close.
fn exchange(conn: &tcp::Conn, host: &str, path: &str) -> Result<Vec<u8>, String> {
    let request = format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n");
    conn.write_all(request.as_bytes(), Until::after(STALL)).map_err(|e| format!("the request was not sent: {e:?}"))?;
    let mut response = Response::new();
    let mut body = Vec::new();
    let mut buf = vec![0u8; 1 << 14];
    while !response.done {
        let n = conn.read(&mut buf, Until::after(STALL)).map_err(|e| format!("the response broke off: {e:?}"))?;
        if n == 0 {
            response.closed().map_err(|e| e.to_owned())?;
            break;
        }
        response
            .feed(&buf[..n], &mut |b: &[u8]| {
                if body.len() + b.len() > BODY_MOST {
                    return Err("a body past 2^24 bytes");
                }
                body.extend_from_slice(b);
                Ok(())
            })
            .map_err(|e| format!("{e} (HTTP {})", response.status))?;
    }
    Ok(body)
}

/// The network right held, asked for at the person's tap when it is not (mount.rs `connect` does the same for Bluetooth).
fn network() -> Result<(), String> {
    if sys::held(UDP) {
        return Ok(());
    }
    let since = crate::rights::rings();
    match sys::ask(sys::RIGHT_UDP) {
        Some(true) if crate::rights::listening() => {
            println!("lumis: the network asked for at the person's tap (the colour target's measurements)");
            crate::rights::wait_past(since);
            if sys::held(UDP) {
                println!("lumis: the network given");
                Ok(())
            } else {
                Err("the network was not given to Lumis".into())
            }
        }
        Some(true) => Err("the network is asked for; with no rights' bell a yes relaunches Lumis".into()),
        Some(false) => Ok(()),
        None => Err("the network is not given to Lumis, and the kernel takes no ask".into()),
    }
}
