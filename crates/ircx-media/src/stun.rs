//! Asking a STUN server which address this side's sockets have on the far
//! side of a NAT: RFC 5389's Binding request and nothing else of it.

use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

pub(crate) const MAGIC: u32 = 0x2112_A442;
const BINDING_REQUEST: u16 = 0x0001;
const BINDING_SUCCESS: u16 = 0x0101;
const MAPPED_ADDRESS: u16 = 0x0001;
const XOR_MAPPED_ADDRESS: u16 = 0x0020;
pub(crate) const HEADER: usize = 20;

/// The port a `stun:` URL means when it names none.
pub(crate) const DEFAULT_PORT: u16 = 3478;

pub(crate) type TransactionId = [u8; 12];

/// A fresh id, so an answer can be told from a stray packet.
pub(crate) fn transaction_id() -> TransactionId {
    let mut id = [0; 12];
    let state = RandomState::new();
    id[..8].copy_from_slice(&state.hash_one(0u8).to_le_bytes());
    id[8..].copy_from_slice(&state.hash_one(1u8).to_le_bytes()[..4]);
    id
}

/// A Binding request with no attributes.
pub(crate) fn request(id: &TransactionId) -> [u8; HEADER] {
    let mut packet = [0; HEADER];
    packet[..2].copy_from_slice(&BINDING_REQUEST.to_be_bytes());
    packet[4..8].copy_from_slice(&MAGIC.to_be_bytes());
    packet[8..].copy_from_slice(id);
    packet
}

/// The address a Binding success reports, when `packet` is the answer to `id`.
pub(crate) fn mapped(packet: &[u8], id: &TransactionId) -> Option<SocketAddr> {
    let header = packet.get(..HEADER)?;
    if u16::from_be_bytes([header[0], header[1]]) != BINDING_SUCCESS
        || header[4..8] != MAGIC.to_be_bytes()
        || &header[8..] != id
    {
        return None;
    }
    let length = usize::from(u16::from_be_bytes([header[2], header[3]]));
    let mut body = packet.get(HEADER..HEADER + length)?;
    let mut plain = None;
    while body.len() >= 4 {
        let kind = u16::from_be_bytes([body[0], body[1]]);
        let length = usize::from(u16::from_be_bytes([body[2], body[3]]));
        let value = body.get(4..4 + length)?;
        match kind {
            XOR_MAPPED_ADDRESS => return address(value, Some(id)),
            MAPPED_ADDRESS => plain = address(value, None),
            _ => {}
        }
        // Attributes are padded to four bytes.
        body = body
            .get((4 + length).next_multiple_of(4)..)
            .unwrap_or_default();
    }
    plain
}

/// One address attribute, unmasked with the id when it is the XOR kind.
pub(crate) fn address(value: &[u8], xor: Option<&TransactionId>) -> Option<SocketAddr> {
    let magic = MAGIC.to_be_bytes();
    let mut port = u16::from_be_bytes([*value.get(2)?, *value.get(3)?]);
    if xor.is_some() {
        port ^= (MAGIC >> 16) as u16;
    }
    let ip = match value.get(1)? {
        0x01 => {
            let mut octets: [u8; 4] = value.get(4..8)?.try_into().ok()?;
            if xor.is_some() {
                octets.iter_mut().zip(magic).for_each(|(o, m)| *o ^= m);
            }
            IpAddr::V4(Ipv4Addr::from(octets))
        }
        0x02 => {
            let mut octets: [u8; 16] = value.get(4..20)?.try_into().ok()?;
            if let Some(id) = xor {
                let mask = magic.iter().chain(id.iter());
                octets.iter_mut().zip(mask).for_each(|(o, m)| *o ^= m);
            }
            IpAddr::V6(Ipv6Addr::from(octets))
        }
        _ => return None,
    };
    Some(SocketAddr::new(ip, port))
}

/// A STUN message taken apart: its type, id and attributes in order.
pub(crate) struct Message {
    pub(crate) kind: u16,
    pub(crate) id: TransactionId,
    pub(crate) attributes: Vec<(u16, Vec<u8>)>,
}

impl Message {
    pub(crate) fn parse(packet: &[u8]) -> Option<Message> {
        let header = packet.get(..HEADER)?;
        if header[0] & 0xc0 != 0 || header[4..8] != MAGIC.to_be_bytes() {
            return None;
        }
        let kind = u16::from_be_bytes([header[0], header[1]]);
        let id = header[8..].try_into().ok()?;
        let length = usize::from(u16::from_be_bytes([header[2], header[3]]));
        let mut body = packet.get(HEADER..HEADER + length)?;
        let mut attributes = Vec::new();
        while body.len() >= 4 {
            let kind = u16::from_be_bytes([body[0], body[1]]);
            let length = usize::from(u16::from_be_bytes([body[2], body[3]]));
            attributes.push((kind, body.get(4..4 + length)?.to_vec()));
            body = body
                .get((4 + length).next_multiple_of(4)..)
                .unwrap_or_default();
        }
        Some(Message {
            kind,
            id,
            attributes,
        })
    }

    pub(crate) fn get(&self, kind: u16) -> Option<&[u8]> {
        self.attributes
            .iter()
            .find(|(found, _)| *found == kind)
            .map(|(_, value)| value.as_slice())
    }

    /// An XOR-masked address attribute.
    pub(crate) fn address(&self, kind: u16) -> Option<SocketAddr> {
        address(self.get(kind)?, Some(&self.id))
    }

    /// ERROR-CODE as a number, 401 and the like.
    pub(crate) fn error(&self) -> Option<u16> {
        let value = self.get(0x0009)?;
        Some(u16::from(*value.get(2)? & 7) * 100 + u16::from(*value.get(3)?))
    }
}

/// A STUN message put together an attribute at a time.
pub(crate) struct Builder {
    bytes: Vec<u8>,
    id: TransactionId,
}

impl Builder {
    pub(crate) fn new(kind: u16, id: TransactionId) -> Builder {
        let mut bytes = Vec::with_capacity(128);
        bytes.extend(kind.to_be_bytes());
        bytes.extend([0, 0]);
        bytes.extend(MAGIC.to_be_bytes());
        bytes.extend(id);
        Builder { bytes, id }
    }

    pub(crate) fn attribute(mut self, kind: u16, value: &[u8]) -> Builder {
        self.bytes.extend(kind.to_be_bytes());
        self.bytes.extend((value.len() as u16).to_be_bytes());
        self.bytes.extend(value);
        let padded = self.bytes.len().next_multiple_of(4);
        self.bytes.resize(padded, 0);
        self
    }

    /// An address attribute, XOR-masked as RFC 5389 has it.
    pub(crate) fn address(self, kind: u16, address: SocketAddr) -> Builder {
        let magic = MAGIC.to_be_bytes();
        let mut value = vec![0, 0];
        value.extend((address.port() ^ (MAGIC >> 16) as u16).to_be_bytes());
        match address.ip() {
            IpAddr::V4(ip) => {
                value[1] = 1;
                value.extend(ip.octets().iter().zip(magic).map(|(o, m)| o ^ m));
            }
            IpAddr::V6(ip) => {
                value[1] = 2;
                let mask = magic.iter().chain(self.id.iter());
                value.extend(ip.octets().iter().zip(mask).map(|(o, m)| o ^ m));
            }
        }
        self.attribute(kind, &value)
    }

    /// MESSAGE-INTEGRITY: an HMAC-SHA1 over everything before it, with the
    /// length already counting it.
    pub(crate) fn integrity(mut self, key: &[u8]) -> Builder {
        use hmac::{Hmac, Mac};
        self.set_length(self.bytes.len() - HEADER + 24);
        let mut mac = Hmac::<sha1::Sha1>::new_from_slice(key).expect("any key length");
        mac.update(&self.bytes);
        let mac = mac.finalize().into_bytes();
        self.attribute(0x0008, &mac)
    }

    pub(crate) fn build(mut self) -> Vec<u8> {
        self.set_length(self.bytes.len() - HEADER);
        self.bytes
    }

    fn set_length(&mut self, length: usize) {
        self.bytes[2..4].copy_from_slice(&(length as u16).to_be_bytes());
    }
}

/// `stun:host`, `stun:host:port` or `stun:[v6]:port` as something to look
/// up, or `None` for a URL that is not a plain STUN one.
pub(crate) fn server(url: &str) -> Option<(String, u16)> {
    host_and_port(url, "stun:")
}

/// The host and port of a `scheme:host[:port][?query]` URL.
pub(crate) fn host_and_port(url: &str, scheme: &str) -> Option<(String, u16)> {
    let url = url.trim();
    if !url.get(..scheme.len())?.eq_ignore_ascii_case(scheme) {
        return None;
    }
    let rest = url[scheme.len()..].split('?').next()?;
    let (host, port) = if let Some(bracketed) = rest.strip_prefix('[') {
        let (host, after) = bracketed.split_once(']')?;
        let port = match after.strip_prefix(':') {
            Some(port) => port.parse().ok()?,
            None if after.is_empty() => DEFAULT_PORT,
            None => return None,
        };
        (host, port)
    } else {
        match rest.split_once(':') {
            Some((host, port)) => (host, port.parse().ok()?),
            None => (rest, DEFAULT_PORT),
        }
    };
    (!host.is_empty()).then(|| (host.to_string(), port))
}

#[cfg(test)]
pub(crate) fn success(id: &TransactionId, mapped: SocketAddr) -> Vec<u8> {
    let magic = MAGIC.to_be_bytes();
    let mut value = vec![0, 0];
    value.extend(((mapped.port()) ^ (MAGIC >> 16) as u16).to_be_bytes());
    match mapped.ip() {
        IpAddr::V4(ip) => {
            value[1] = 1;
            value.extend(ip.octets().iter().zip(magic).map(|(o, m)| o ^ m));
        }
        IpAddr::V6(ip) => {
            value[1] = 2;
            let mask = magic.iter().chain(id.iter());
            value.extend(ip.octets().iter().zip(mask).map(|(o, m)| o ^ m));
        }
    }
    let mut packet = Vec::new();
    packet.extend(BINDING_SUCCESS.to_be_bytes());
    packet.extend(((4 + value.len()) as u16).to_be_bytes());
    packet.extend(magic);
    packet.extend(id);
    packet.extend(XOR_MAPPED_ADDRESS.to_be_bytes());
    packet.extend((value.len() as u16).to_be_bytes());
    packet.extend(value);
    packet
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 5769's sample IPv4 response, which carries a software name and a
    /// fingerprint beside the address.
    #[test]
    fn reads_the_rfc_sample_response() {
        let id = [
            0xb7, 0xe7, 0xa7, 0x01, 0xbc, 0x34, 0xd6, 0x86, 0xfa, 0x87, 0xdf, 0xae,
        ];
        let packet: [u8; 80] = [
            0x01, 0x01, 0x00, 0x3c, 0x21, 0x12, 0xa4, 0x42, 0xb7, 0xe7, 0xa7, 0x01, 0xbc, 0x34,
            0xd6, 0x86, 0xfa, 0x87, 0xdf, 0xae, 0x80, 0x22, 0x00, 0x0b, 0x74, 0x65, 0x73, 0x74,
            0x20, 0x76, 0x65, 0x63, 0x74, 0x6f, 0x72, 0x20, 0x00, 0x20, 0x00, 0x08, 0x00, 0x01,
            0xa1, 0x47, 0xe1, 0x12, 0xa6, 0x43, 0x00, 0x08, 0x00, 0x14, 0x2b, 0x91, 0xf5, 0x99,
            0xfd, 0x9e, 0x90, 0xc3, 0x8c, 0x74, 0x89, 0xf9, 0x2a, 0xf9, 0xba, 0x53, 0xf0, 0x6b,
            0xe7, 0xd7, 0x80, 0x28, 0x00, 0x04, 0xc0, 0x7d, 0x4c, 0x96,
        ];
        assert_eq!(
            mapped(&packet, &id),
            Some("192.0.2.1:32853".parse().unwrap())
        );
        let other = [0; 12];
        assert_eq!(
            mapped(&packet, &other),
            None,
            "an answer to another request"
        );
    }

    #[test]
    fn reads_back_what_it_would_be_told() {
        let id = transaction_id();
        for address in ["203.0.113.9:40000", "[2001:db8::7]:5000"] {
            let address = address.parse().unwrap();
            assert_eq!(mapped(&success(&id, address), &id), Some(address));
        }
        assert_eq!(
            mapped(&request(&id), &id),
            None,
            "a request is not an answer"
        );
        assert_eq!(mapped(&[1, 1, 0], &id), None);
    }

    #[test]
    fn reads_a_stun_url() {
        let read = |url| server(url);
        assert_eq!(
            read("stun:stun.example.org"),
            Some(("stun.example.org".into(), 3478))
        );
        assert_eq!(
            read(" STUN:example.org:19302 "),
            Some(("example.org".into(), 19302))
        );
        assert_eq!(
            read("stun:[2001:db8::1]:3479"),
            Some(("2001:db8::1".into(), 3479))
        );
        assert_eq!(
            read("stun:[2001:db8::1]"),
            Some(("2001:db8::1".into(), 3478))
        );
        assert_eq!(read("stun:host?transport=udp"), Some(("host".into(), 3478)));
        assert_eq!(read("stuns:example.org"), None);
        assert_eq!(read("stun:"), None);
        assert_eq!(read("stun:host:port"), None);
    }
}
