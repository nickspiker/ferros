//! The puck's way to the network: connections over the ip server's client TCP (ferros_rt `tcp`), the server's address from ip's resolver, for Mahere's plain HTTP client (`Dial`), which the library's `source` fetches thru.
//! Every wait is a call ip holds until something comes; the one deadline is a real one: a connection that brings nothing for 32 s is given up, since a server gone silent mid-body would hold the puck for ever (Mahere's own rule and length).

use ferros_rt::tcp::{self, Family, Ip, Until};
use mahere_engine::plain_http::{Conn, Dial};
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

const STALL: Duration = Duration::from_secs(1 << 5);

fn other(e: tcp::Error) -> io::Error {
    io::Error::other(format!("{e:?}"))
}

/// The ip server at the puck's `udp` slot.
pub struct Net(pub Ip);

impl Dial for Net {
    fn dial(&self, host: &str, port: u16) -> io::Result<Box<dyn Conn>> {
        let until = Until::after(STALL);
        // An address written out is itself; a name is ip's to resolve.
        let addr = match host.parse::<IpAddr>() {
            Ok(a) => a,
            Err(_) => self.0.resolve(host, Family::Any, until).map_err(other)?,
        };
        Ok(Box::new(Stream(Some(tcp::Conn::connect(self.0, SocketAddr::new(addr, port), until).map_err(other)?))))
    }
}

/// One connection; None once abandoned.
struct Stream(Option<tcp::Conn>);

impl Stream {
    fn conn(&self) -> io::Result<&tcp::Conn> {
        self.0.as_ref().ok_or_else(|| io::Error::other("the connection was let go"))
    }
}

impl io::Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.conn()?.read(buf, Until::after(STALL)).map_err(other)
    }
}

impl io::Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.conn()?.write(buf, Until::after(STALL)).map_err(other)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Conn for Stream {
    /// Let go without a close: ip frees a connection its app has not asked about for 32 s and gives its handle to the next CONNECT, so a close sent on a handle kept that long could close another app's connection (plain_http `Conn::abandon`).
    fn abandon(&mut self) {
        if let Some(c) = self.0.take() {
            std::mem::forget(c);
        }
    }
}
