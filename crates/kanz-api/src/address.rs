//! Which addresses a budget may be reached at. What passes is not encrypted, so they are those of a
//! private network, and of this computer.

use std::net::IpAddr;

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
}
