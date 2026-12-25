//! The address on a private network where the owner's own devices reach the budget. It is opened only
//! when it was asked for by name, and never on an address that anyone else could reach.

use std::io::Write;
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use kanz_api::client::AtNetwork;
use kanz_api::{Api, is_private};
use kanz_ops::Problem;
use tokio::net::TcpListener;

/// The port when none is given: the file of a device names it, so it is the same each time.
const PORT: u16 = 4765;
/// How often an address is tried again that this computer does not have yet.
const AGAIN: Duration = Duration::from_secs(2);

/// Where devices reach the budget, or why that address is not opened. `allow` is how to say that it
/// may be.
pub(crate) fn address(
    host: &str,
    port: Option<u16>,
    allowed: bool,
    allow: &str,
) -> Result<SocketAddr, Problem> {
    let use_one = "Use the address that this computer has on a private network, such as Tailscale. \
                   It is in 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16, 100.64.0.0/10 or fc00::/7.";
    let ip: IpAddr = host.parse().map_err(|_| {
        Problem::invalid(format!("{host} is not an address like 100.64.0.10.")).next(use_one)
    })?;
    if !is_private(ip) {
        let why = if ip.is_unspecified() {
            "stands for every address of this computer, so others could reach the budget there"
        } else {
            "is not on a private network, so others could reach the budget there"
        };
        return Err(Problem::invalid(format!("{host} {why}.")).next(use_one));
    }
    if !allowed {
        let what =
            "This lets other machines reach the budget, and Kanz does not encrypt what passes.";
        return Err(Problem::invalid(what).next(format!(
            "On a network that encrypts it, such as Tailscale, {allow}."
        )));
    }
    match port.unwrap_or(PORT) {
        0 => Err(Problem::invalid(
            "Port 0 is another one each time, and a device needs to know it.",
        )
        .next(format!("Leave the port out to have {PORT}."))),
        port => Ok(SocketAddr::new(ip, port)),
    }
}

pub(crate) fn url(at: SocketAddr) -> String {
    format!("http://{at}")
}

/// The address as `server.json` has it once it was tried.
pub(crate) fn state(at: SocketAddr, tried: &std::io::Result<TcpListener>) -> AtNetwork {
    AtNetwork {
        url: url(at),
        open: tried.is_ok(),
        why: tried.as_ref().err().map(ToString::to_string),
    }
}

/// Answers the devices until the server stops. `tried` is how the first try to open the address
/// ended. A service may start before the network does, so it is tried again. The rest of the server
/// does not wait for it. `changed` is told what there is to say of the address from then on.
pub(crate) async fn serve(
    api: Api,
    at: SocketAddr,
    mut tried: std::io::Result<TcpListener>,
    changed: impl Fn(&AtNetwork),
) {
    if let Err(error) = &tried {
        // Whoever started it may be gone, which is no failure.
        let _ = writeln!(
            std::io::stderr(),
            "Your devices cannot reach the budget at {at} yet: {error}. Kanz goes on trying."
        );
    }
    let mut said = state(at, &tried);
    let open = async {
        loop {
            if let Ok(listener) = tried {
                break listener;
            }
            tokio::time::sleep(AGAIN).await;
            tried = TcpListener::bind(at).await;
            let now = state(at, &tried);
            if now != said {
                changed(&now);
                said = now;
            }
        }
    };
    let listener = tokio::select! {
        listener = open => listener,
        () = api.stopped() => return,
    };
    let _ = writeln!(std::io::stdout(), "Your devices reach it at {}.", url(at));
    api.serve_devices(listener).await;
}

#[cfg(test)]
mod tests {
    use kanz_ops::Code;

    use super::*;

    fn refused(host: &str, port: Option<u16>, allowed: bool) -> String {
        let refused = address(host, port, allowed, "add --allow-remote").unwrap_err();
        assert_eq!(refused.code, Code::InvalidInput);
        format!("{} {}", refused.message, refused.next.unwrap())
    }

    #[test]
    fn only_an_address_of_a_private_network_is_opened() {
        for host in [
            "100.64.0.10",
            "192.168.1.5",
            "10.1.2.3",
            "127.0.0.1",
            "::1",
            "fd7a::1",
        ] {
            let found = address(host, None, true, "").unwrap();
            assert_eq!(found.ip().to_string(), host);
            assert_eq!(found.port(), 4765);
            assert!(refused(host, None, false).contains("add --allow-remote"));
        }
        for host in ["0.0.0.0", "::"] {
            let said = refused(host, None, true);
            assert!(said.contains("every address of this computer"), "{said}");
            assert!(said.contains("such as Tailscale"), "{said}");
        }
        for host in [
            "8.8.8.8",
            "169.254.1.1",
            "fe80::1",
            "2001:db8::1",
            "::ffff:10.0.0.1",
        ] {
            let said = refused(host, None, true);
            assert!(said.contains("is not on a private network"), "{said}");
            assert!(said.contains("100.64.0.0/10"), "{said}");
        }
        for host in [
            "",
            "localhost",
            "10.0.0",
            "10.0.0.1:80",
            "10.0.0.0/8",
            "[::1]",
        ] {
            assert!(refused(host, None, true).contains("is not an address"));
        }
        assert!(refused("10.0.0.1", Some(0), true).contains("Port 0"));
        let own = address("::1", Some(80), true, "").unwrap();
        assert_eq!(url(own), "http://[::1]:80");
    }
}
