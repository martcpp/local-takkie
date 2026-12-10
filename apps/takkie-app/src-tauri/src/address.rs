//! Reading an address someone typed to reach a peer by hand.

use std::net::{IpAddr, SocketAddr};

const EXAMPLE: &str = "like 192.168.1.24:50211";

/// An IPv4 address and port the engine can call. The error is a sentence for the screen.
pub fn peer_address(text: &str) -> Result<SocketAddr, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err(format!(
            "Type the address shown at the top of their Takkie, {EXAMPLE}."
        ));
    }
    let addr = match text.parse::<SocketAddr>() {
        Ok(SocketAddr::V4(addr)) => addr,
        Ok(SocketAddr::V6(_)) => return Err(format!("Only IPv4 addresses work, {EXAMPLE}.")),
        Err(_) => {
            return Err(match text.parse::<IpAddr>() {
                Ok(IpAddr::V4(_)) => format!("Add the port after a colon, {EXAMPLE}."),
                Ok(IpAddr::V6(_)) => format!("Only IPv4 addresses work, {EXAMPLE}."),
                Err(_) => format!("That isn’t an address. Type it {EXAMPLE}."),
            });
        }
    };
    if addr.port() == 0 {
        return Err("The port can’t be 0. Use the number after the colon on their screen.".into());
    }
    let ip = addr.ip();
    if ip.is_unspecified() || ip.is_broadcast() || ip.is_multicast() {
        return Err("That address isn’t one device. Use the one shown on their screen.".into());
    }
    Ok(SocketAddr::V4(addr))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_and_port_is_read_without_the_spaces_around_it() {
        assert_eq!(
            peer_address("  192.168.1.24:50211 ").unwrap(),
            SocketAddr::from(([192, 168, 1, 24], 50_211))
        );
        assert!(peer_address("127.0.0.1:40000").is_ok());
    }

    #[test]
    fn each_mistake_gets_its_own_sentence() {
        let why = |text: &str| peer_address(text).unwrap_err();
        assert!(why("").starts_with("Type the address"));
        assert!(why("192.168.1.24").starts_with("Add the port"));
        assert!(why("[fe80::1]:50211").starts_with("Only IPv4"));
        assert!(why("fe80::1").starts_with("Only IPv4"));
        assert!(why("studio-pc:50211").starts_with("That isn’t an address"));
        assert!(why("192.168.1.24:99999").starts_with("That isn’t an address"));
        assert!(why("192.168.1.24:0").starts_with("The port can’t be 0"));
        for one_device in ["0.0.0.0:50211", "255.255.255.255:50211", "224.0.0.251:5353"] {
            assert!(why(one_device).starts_with("That address isn’t one device"));
        }
    }
}
