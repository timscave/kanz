//! Which addresses a budget may be reached at. What passes is not encrypted, so they are those of a
//! private network, and of this computer.

use std::io;
use std::net::{IpAddr, Ipv6Addr, SocketAddr};

use tokio::net::{TcpStream, lookup_host};

/// Whether an address is one of a private network, such as Tailscale, or of this computer.
pub fn is_private(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => {
            // 100.64.0.0/10, which Tailscale gives. The rest is 10.0.0.0/8, 172.16.0.0/12,
            // 192.168.0.0/16 and 127.0.0.0/8.
            let shared = matches!(address.octets(), [100, 64..=127, ..]);
            address.is_private() || address.is_loopback() || shared
        }
        // fc00::/7 and ::1. An IPv4 address in the form of IPv6 is none of them.
        IpAddr::V6(address) => address.is_unique_local() || address.is_loopback(),
    }
}

/// Where a main server is: `http://100.64.0.10:4765`. Nothing else can be written in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    host: Host,
    port: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Host {
    At(IpAddr),
    /// Looked up each time.
    Named(String),
}

/// Letters, digits, dots and hyphens. No other character of an address, such as `@` or `/`, gets as far
/// as a request.
fn is_a_name(text: &str) -> bool {
    let fine = |one: u8| one.is_ascii_alphanumeric() || matches!(one, b'-' | b'.');
    (1..=253).contains(&text.len())
        && text.bytes().all(fine)
        && text.starts_with(|one: char| one.is_ascii_alphanumeric())
        // Anything like 010.1 or 0x7f.1 could be read as more than one address.
        && text.rsplit('.').next().is_some_and(|last| {
            last.starts_with(|one: char| one.is_ascii_alphabetic())
        })
}

impl Address {
    /// Nothing for an address that is not private, or is written in any other way.
    pub fn read(text: &str) -> Option<Self> {
        let (host, port) = text.strip_prefix("http://")?.rsplit_once(':')?;
        let is_a_port = !port.is_empty() && port.bytes().all(|one| one.is_ascii_digit());
        let port = port.parse().ok().filter(|port| is_a_port && *port > 0)?;
        let inside = host
            .strip_prefix('[')
            .and_then(|host| host.strip_suffix(']'));
        let host = match inside {
            Some(inside) => Host::At(inside.parse::<Ipv6Addr>().ok()?.into()),
            None => match host.parse() {
                Ok(IpAddr::V4(at)) => Host::At(at.into()),
                Ok(IpAddr::V6(_)) => return None,
                Err(_) => Host::Named(Some(host).filter(|host| is_a_name(host))?.to_owned()),
            },
        };
        match host {
            Host::At(at) if !is_private(at) => None,
            _ => Some(Self { host, port }),
        }
    }

    /// The value of the header `Host`.
    pub(crate) fn host(&self) -> String {
        match &self.host {
            Host::At(at) => SocketAddr::new(*at, self.port).to_string(),
            Host::Named(name) => format!("{name}:{}", self.port),
        }
    }

    /// Connects to the very address that was looked at: a name that is looked up twice can be another
    /// one the second time. One address that is not private is enough to refuse the name.
    pub(crate) async fn connect(&self) -> io::Result<TcpStream> {
        let all: Vec<SocketAddr> = match &self.host {
            Host::At(at) => vec![(*at, self.port).into()],
            Host::Named(name) => lookup_host((name.as_str(), self.port)).await?.collect(),
        };
        let mut last = io::Error::from(io::ErrorKind::AddrNotAvailable);
        if !are_private(&all) {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        for one in all {
            match TcpStream::connect(one).await {
                Ok(stream) => {
                    stream.set_nodelay(true)?;
                    return Ok(stream);
                }
                Err(error) => last = error,
            }
        }
        Err(last)
    }
}

fn are_private(all: &[SocketAddr]) -> bool {
    all.iter().all(|one| is_private(one.ip()))
}

impl std::fmt::Display for Address {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "http://{}", self.host())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_private_ranges_and_no_other() {
        let all = |addresses: &[&str], expected| {
            for one in addresses {
                assert_eq!(is_private(one.parse().unwrap()), expected, "{one}");
            }
        };
        // The first and the last of each range.
        let private = [
            "10.0.0.0",
            "10.255.255.255",
            "172.16.0.0",
            "172.31.255.255",
            "192.168.0.0",
            "192.168.255.255",
            "100.64.0.0",
            "100.127.255.255",
            "127.0.0.0",
            "127.255.255.255",
            "fc00::",
            "fdff:ffff:ffff:ffff:ffff:ffff:ffff:ffff",
            "::1",
        ];
        all(&private, true);
        // Their neighbours, and what stands for more than one address.
        let others = [
            "0.0.0.0",
            "9.255.255.255",
            "11.0.0.0",
            "172.15.255.255",
            "172.32.0.0",
            "192.167.255.255",
            "192.169.0.0",
            "100.63.255.255",
            "100.128.0.0",
            "126.255.255.255",
            "128.0.0.0",
            "169.254.1.1",
            "224.0.0.1",
            "255.255.255.255",
            "8.8.8.8",
            "::",
            "::2",
            "fbff:ffff::",
            "fe00::",
            "fe80::1",
            "ff02::1",
            "2001:db8::1",
            "::ffff:192.168.1.1",
            "::ffff:127.0.0.1",
            "64:ff9b::a00:1",
        ];
        all(&others, false);
    }
    #[test]
    fn an_address_is_written_in_one_way() {
        for fine in [
            "http://100.64.0.10:4765",
            "http://127.0.0.1:1",
            "http://[fd00::1]:4765",
            "http://desktop:4765",
            "http://desktop.tail1234.ts.net:65535",
        ] {
            let read = Address::read(fine).map(|address| address.to_string());
            assert_eq!(read.as_deref(), Some(fine));
        }
        for wrong in [
            "",
            "100.64.0.10:4765",
            "https://100.64.0.10:4765",
            "http://100.64.0.10",
            "http://100.64.0.10:",
            "http://100.64.0.10:0",
            "http://100.64.0.10:+1",
            "http://100.64.0.10:65536",
            "http://100.64.0.10:4765/",
            "http://100.64.0.10:4765/v1",
            "http://me@100.64.0.10:4765",
            "http://100.64.0.10:4765@8.8.8.8:80",
            "http://100.64.0.10:4765?to=8.8.8.8:80",
            "http://8.8.8.8:4765",
            "http://0.0.0.0:4765",
            "http://[::]:4765",
            "http://[::ffff:127.0.0.1]:4765",
            "http://::1:4765",
            "http://0x7f.0.0.1:4765",
            "http://127.1:4765",
            "http://2130706433:4765",
            "http://a b:4765",
            "http://a\r\nb:4765",
            "http://-a:4765",
            "http://a.:4765",
            " http://127.0.0.1:1",
        ] {
            assert_eq!(Address::read(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn one_address_that_is_not_private_is_enough() {
        let at = |all: &[&str]| -> Vec<SocketAddr> {
            all.iter().map(|one| one.parse().unwrap()).collect()
        };
        assert!(are_private(&at(&["10.0.0.1:1", "[::1]:1"])));
        assert!(!are_private(&at(&["10.0.0.1:1", "8.8.8.8:1"])));
    }

    /// Every resolver knows this one, with no network.
    #[tokio::test]
    async fn a_name_is_looked_up_and_connected_to() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let address = Address::read(&format!("http://localhost:{port}")).unwrap();
        let stream = address.connect().await.unwrap();
        assert_eq!(stream.peer_addr().unwrap().port(), port);
        assert_eq!(address.host(), format!("localhost:{port}"));
    }
}
