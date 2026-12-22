//! A TURN client, sans-IO: one allocation on one server over UDP, relaying a
//! call's packets with Send and Data indications (RFC 8656). It says what to
//! send to the server and what came back from the peer; the engine owns the
//! socket and the clock.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, Instant};

use md5::{Digest, Md5};

use crate::stun::{self, Builder, Message, TransactionId};

const ALLOCATE: u16 = 0x0003;
const REFRESH: u16 = 0x0004;
const CREATE_PERMISSION: u16 = 0x0008;
const SEND: u16 = 0x0016;
const DATA_INDICATION: u16 = 0x0017;
/// A method's success and error responses are its request type with these.
const SUCCESS: u16 = 0x0100;
const ERROR: u16 = 0x0110;

const USERNAME: u16 = 0x0006;
#[cfg(test)]
const MESSAGE_INTEGRITY: u16 = 0x0008;
const LIFETIME: u16 = 0x000d;
const XOR_PEER_ADDRESS: u16 = 0x0012;
const DATA: u16 = 0x0013;
const REALM: u16 = 0x0014;
const NONCE: u16 = 0x0015;
const XOR_RELAYED_ADDRESS: u16 = 0x0016;
const REQUESTED_TRANSPORT: u16 = 0x0019;
const XOR_MAPPED_ADDRESS: u16 = 0x0020;

/// UDP, as REQUESTED-TRANSPORT spells it.
const UDP: [u8; 4] = [17, 0, 0, 0];

/// A permission lasts five minutes; it is renewed a minute early.
const PERMISSION_FOR: Duration = Duration::from_secs(240);
/// How long an unanswered request waits before it goes again, and how many
/// times it goes before the server is taken to be gone.
const RESEND_AFTER: Duration = Duration::from_millis(500);
const MOST_TRIES: u32 = 6;

/// `turn:host[:port]`, over UDP. `turns:` and `?transport=tcp` are not this.
pub(crate) fn server(url: &str) -> Option<(String, u16)> {
    let query = url
        .split_once('?')
        .map(|(_, query)| query.to_ascii_lowercase());
    if query.is_some_and(|query| query.contains("transport=") && !query.contains("transport=udp")) {
        return None;
    }
    stun::host_and_port(url, "turn:")
}

#[derive(Clone, Copy, Debug)]
enum Request {
    Allocate,
    Refresh { lifetime: u32 },
    Permission(IpAddr),
}

struct Pending {
    request: Request,
    packet: Vec<u8>,
    sent: Instant,
    tries: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Handled {
    /// A packet from the peer, relayed.
    Data(SocketAddr, Vec<u8>),
    /// Something to send the server.
    Send(Vec<u8>),
    /// The relay is there: its address, and this side's as the server saw it.
    Allocated {
        relayed: SocketAddr,
        mapped: Option<SocketAddr>,
    },
    /// The server would not relay, in words for the person calling.
    Refused(String),
    Nothing,
}

/// Leave for one peer's packets to pass.
#[derive(Default)]
struct Permission {
    /// When it was last granted. It stays good while a renewal is on its way.
    granted: Option<Instant>,
    /// A request for it is with the server.
    asked: bool,
}

pub(crate) struct Turn {
    username: String,
    password: String,
    realm: Option<Vec<u8>>,
    nonce: Option<Vec<u8>>,
    key: Option<[u8; 16]>,
    pending: HashMap<TransactionId, Pending>,
    relayed: Option<SocketAddr>,
    lifetime: Duration,
    refresh_at: Option<Instant>,
    permissions: HashMap<IpAddr, Permission>,
}

impl Turn {
    pub(crate) fn new(username: &str, password: &str) -> Turn {
        Turn {
            username: username.to_string(),
            password: password.to_string(),
            realm: None,
            nonce: None,
            key: None,
            pending: HashMap::new(),
            relayed: None,
            lifetime: Duration::from_secs(600),
            refresh_at: None,
            permissions: HashMap::new(),
        }
    }

    /// The first Allocate, which goes without credentials: the server's
    /// refusal is what says which realm and nonce to sign with.
    pub(crate) fn allocate(&mut self, now: Instant) -> Vec<u8> {
        self.request(now, Request::Allocate)
    }

    /// Wraps a packet for the peer. Before the server lets it through, the
    /// peer's address needs a permission; the packet is dropped while that is
    /// asked for, and ICE sends its checks again anyway.
    pub(crate) fn send(&mut self, now: Instant, peer: SocketAddr, data: &[u8]) -> Vec<Vec<u8>> {
        match self.permissions.get(&peer.ip()) {
            Some(Permission {
                granted: Some(_), ..
            }) => vec![Builder::new(SEND, stun::transaction_id())
                .address(XOR_PEER_ADDRESS, peer)
                .attribute(DATA, data)
                .build()],
            Some(_) => Vec::new(),
            None => vec![self.ask_permission(now, peer.ip())],
        }
    }

    /// What is due: the allocation's refresh, permissions running out, and
    /// requests that went unanswered.
    pub(crate) fn tick(&mut self, now: Instant) -> Result<Vec<Vec<u8>>, String> {
        let mut out = Vec::new();
        for pending in self.pending.values_mut() {
            if now.duration_since(pending.sent) >= RESEND_AFTER * 2u32.pow(pending.tries - 1) {
                if pending.tries >= MOST_TRIES {
                    return Err("the TURN server stopped answering".into());
                }
                pending.tries += 1;
                pending.sent = now;
                out.push(pending.packet.clone());
            }
        }
        if self.refresh_at.is_some_and(|at| now >= at) {
            self.refresh_at = None;
            let lifetime = self.lifetime.as_secs() as u32;
            out.push(self.request(now, Request::Refresh { lifetime }));
        }
        let due: Vec<IpAddr> = self
            .permissions
            .iter()
            .filter(|(_, permission)| {
                !permission.asked
                    && permission
                        .granted
                        .is_some_and(|at| now.duration_since(at) >= PERMISSION_FOR)
            })
            .map(|(ip, _)| *ip)
            .collect();
        for ip in due {
            out.push(self.ask_permission(now, ip));
        }
        Ok(out)
    }

    fn ask_permission(&mut self, now: Instant, ip: IpAddr) -> Vec<u8> {
        self.permissions.entry(ip).or_default().asked = true;
        self.request(now, Request::Permission(ip))
    }

    /// Gives the allocation back, for a call that is over.
    pub(crate) fn release(&mut self, now: Instant) -> Option<Vec<u8>> {
        self.relayed?;
        Some(self.request(now, Request::Refresh { lifetime: 0 }))
    }

    /// A packet from the server.
    pub(crate) fn handle(&mut self, now: Instant, packet: &[u8]) -> Handled {
        let Some(message) = Message::parse(packet) else {
            return Handled::Nothing;
        };
        if message.kind == DATA_INDICATION {
            return match (message.address(XOR_PEER_ADDRESS), message.get(DATA)) {
                (Some(peer), Some(data)) => Handled::Data(peer, data.to_vec()),
                _ => Handled::Nothing,
            };
        }
        let Some(pending) = self.pending.remove(&message.id) else {
            return Handled::Nothing;
        };
        let method = message.kind & !ERROR;
        if message.kind & ERROR == ERROR {
            return self.refused(now, &message, pending.request);
        }
        if message.kind != method | SUCCESS {
            return Handled::Nothing;
        }
        match pending.request {
            Request::Allocate => {
                let Some(relayed) = message.address(XOR_RELAYED_ADDRESS) else {
                    return Handled::Refused("the TURN server gave no relay address".into());
                };
                self.relayed = Some(relayed);
                self.set_lifetime(now, &message);
                Handled::Allocated {
                    relayed,
                    mapped: message.address(XOR_MAPPED_ADDRESS),
                }
            }
            Request::Refresh { .. } => {
                self.set_lifetime(now, &message);
                Handled::Nothing
            }
            Request::Permission(ip) => {
                let permission = Permission {
                    granted: Some(now),
                    asked: false,
                };
                self.permissions.insert(ip, permission);
                Handled::Nothing
            }
        }
    }

    fn refused(&mut self, now: Instant, message: &Message, request: Request) -> Handled {
        let code = message.error().unwrap_or(0);
        let realm = message.get(REALM).map(<[u8]>::to_vec);
        let nonce = message.get(NONCE).map(<[u8]>::to_vec);
        match code {
            // The first, unsigned Allocate is meant to get this, and a stale
            // nonce is answered with a fresh one: sign and go again, once.
            401 if self.key.is_none() || nonce != self.nonce => {
                if let (Some(realm), Some(nonce)) = (realm, nonce) {
                    self.key = Some(long_term_key(&self.username, &realm, &self.password));
                    self.realm = Some(realm);
                    self.nonce = Some(nonce);
                    return Handled::Send(self.request(now, request));
                }
                Handled::Refused("the TURN server asked for a login it did not describe".into())
            }
            438 if nonce.is_some() => {
                self.nonce = nonce;
                Handled::Send(self.request(now, request))
            }
            401 => Handled::Refused("the TURN server refused the username and password".into()),
            486 => Handled::Refused("the TURN server has no more relays for this login".into()),
            508 => Handled::Refused("the TURN server is out of relays".into()),
            _ => match request {
                Request::Allocate => {
                    Handled::Refused(format!("the TURN server refused to relay (error {code})"))
                }
                // A peer it will not reach, or a refresh it would not take:
                // the call goes on and finds out for itself.
                Request::Permission(_) | Request::Refresh { .. } => Handled::Nothing,
            },
        }
    }

    fn set_lifetime(&mut self, now: Instant, message: &Message) {
        if let Some(value) = message
            .get(LIFETIME)
            .and_then(|value| value.try_into().ok())
        {
            self.lifetime = Duration::from_secs(u64::from(u32::from_be_bytes(value)));
        }
        // Renewed when half of it is gone, which leaves room for retries.
        self.refresh_at = Some(now + self.lifetime / 2);
    }

    fn request(&mut self, now: Instant, request: Request) -> Vec<u8> {
        let id = stun::transaction_id();
        let builder = match request {
            Request::Allocate => Builder::new(ALLOCATE, id).attribute(REQUESTED_TRANSPORT, &UDP),
            Request::Refresh { lifetime } => {
                Builder::new(REFRESH, id).attribute(LIFETIME, &lifetime.to_be_bytes())
            }
            Request::Permission(ip) => Builder::new(CREATE_PERMISSION, id)
                .address(XOR_PEER_ADDRESS, SocketAddr::new(ip, 0)),
        };
        let packet = match (&self.key, &self.realm, &self.nonce) {
            (Some(key), Some(realm), Some(nonce)) => builder
                .attribute(USERNAME, self.username.as_bytes())
                .attribute(REALM, realm)
                .attribute(NONCE, nonce)
                .integrity(key)
                .build(),
            _ => builder.build(),
        };
        self.pending.insert(
            id,
            Pending {
                request,
                packet: packet.clone(),
                sent: now,
                tries: 1,
            },
        );
        packet
    }
}

/// RFC 5389's long-term credential key: MD5 of `username:realm:password`.
fn long_term_key(username: &str, realm: &[u8], password: &str) -> [u8; 16] {
    let mut md5 = Md5::new();
    md5.update(username.as_bytes());
    md5.update(b":");
    md5.update(realm);
    md5.update(b":");
    md5.update(password.as_bytes());
    md5.finalize().into()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// RFC 5769 2.4: a request signed with long-term credentials. The
    /// password is the sample's after SASLprep.
    #[test]
    fn signs_as_rfc_5769_does() {
        let expected: &[u8] = &[
            0x00, 0x01, 0x00, 0x60, 0x21, 0x12, 0xa4, 0x42, 0x78, 0xad, 0x34, 0x33, 0xc6, 0xad,
            0x72, 0xc0, 0x29, 0xda, 0x41, 0x2e, 0x00, 0x06, 0x00, 0x12, 0xe3, 0x83, 0x9e, 0xe3,
            0x83, 0x88, 0xe3, 0x83, 0xaa, 0xe3, 0x83, 0x83, 0xe3, 0x82, 0xaf, 0xe3, 0x82, 0xb9,
            0x00, 0x00, 0x00, 0x15, 0x00, 0x1c, 0x66, 0x2f, 0x2f, 0x34, 0x39, 0x39, 0x6b, 0x39,
            0x35, 0x34, 0x64, 0x36, 0x4f, 0x4c, 0x33, 0x34, 0x6f, 0x4c, 0x39, 0x46, 0x53, 0x54,
            0x76, 0x79, 0x36, 0x34, 0x73, 0x41, 0x00, 0x14, 0x00, 0x0b, 0x65, 0x78, 0x61, 0x6d,
            0x70, 0x6c, 0x65, 0x2e, 0x6f, 0x72, 0x67, 0x00, 0x00, 0x08, 0x00, 0x14, 0xf6, 0x70,
            0x24, 0x65, 0x6d, 0xd6, 0x4a, 0x3e, 0x02, 0xb8, 0xe0, 0x71, 0x2e, 0x85, 0xc9, 0xa2,
            0x8c, 0xa8, 0x96, 0x66,
        ];
        let id: TransactionId = expected[8..20].try_into().unwrap();
        let username = "\u{30de}\u{30c8}\u{30ea}\u{30c3}\u{30af}\u{30b9}";
        let key = long_term_key(username, b"example.org", "TheMatrIX");
        let built = Builder::new(0x0001, id)
            .attribute(USERNAME, username.as_bytes())
            .attribute(NONCE, b"f//499k954d6OL34oL9FSTvy64sA")
            .attribute(REALM, b"example.org")
            .integrity(&key)
            .build();
        assert_eq!(built, expected);
    }

    #[test]
    fn reads_a_turn_url() {
        assert_eq!(
            server("turn:turn.example.org"),
            Some(("turn.example.org".into(), 3478))
        );
        assert_eq!(
            server("turn:1.2.3.4:3479?transport=udp"),
            Some(("1.2.3.4".into(), 3479))
        );
        assert_eq!(server("turn:host?transport=tcp"), None);
        assert_eq!(server("turns:host"), None);
    }

    /// A TURN server that wants one login, in as few lines as it takes to
    /// answer what this client asks.
    pub(crate) struct FakeServer {
        pub(crate) relayed: SocketAddr,
        pub(crate) permitted: Vec<IpAddr>,
        key: [u8; 16],
    }

    impl FakeServer {
        pub(crate) fn new(relayed: SocketAddr) -> FakeServer {
            FakeServer {
                relayed,
                permitted: Vec::new(),
                key: long_term_key("sykk", b"ircx", "hunter2"),
            }
        }

        /// The server's answer to one request, if it answers.
        pub(crate) fn answer(&mut self, packet: &[u8], from: SocketAddr) -> Option<Vec<u8>> {
            let request = Message::parse(packet)?;
            if request.kind == SEND {
                return None;
            }
            let signed = request.get(MESSAGE_INTEGRITY).is_some_and(|mac| {
                let mut check = Builder::new(request.kind, request.id);
                for (kind, value) in &request.attributes {
                    if *kind == MESSAGE_INTEGRITY {
                        break;
                    }
                    check = check.attribute(*kind, value);
                }
                let built = check.integrity(&self.key).build();
                built[built.len() - 20..] == *mac
            });
            if !signed {
                let code = [0, 0, 4, 1];
                return Some(
                    Builder::new(request.kind | ERROR, request.id)
                        .attribute(0x0009, &code)
                        .attribute(REALM, b"ircx")
                        .attribute(NONCE, b"nonce")
                        .build(),
                );
            }
            let answer = Builder::new(request.kind | SUCCESS, request.id);
            Some(match request.kind {
                ALLOCATE => answer
                    .address(XOR_RELAYED_ADDRESS, self.relayed)
                    .address(XOR_MAPPED_ADDRESS, from)
                    .attribute(LIFETIME, &600u32.to_be_bytes())
                    .build(),
                CREATE_PERMISSION => {
                    self.permitted.push(request.address(XOR_PEER_ADDRESS)?.ip());
                    answer.build()
                }
                _ => answer.attribute(LIFETIME, &600u32.to_be_bytes()).build(),
            })
        }

        /// What arrives at the relay address, as the server hands it on.
        pub(crate) fn indicate(&self, peer: SocketAddr, data: &[u8]) -> Vec<u8> {
            Builder::new(DATA_INDICATION, stun::transaction_id())
                .address(XOR_PEER_ADDRESS, peer)
                .attribute(DATA, data)
                .build()
        }

        /// A Send indication taken apart: the peer and the packet.
        pub(crate) fn unwrap_send(packet: &[u8]) -> Option<(SocketAddr, Vec<u8>)> {
            let message = Message::parse(packet)?;
            (message.kind == SEND).then(|| {
                Some((
                    message.address(XOR_PEER_ADDRESS)?,
                    message.get(DATA)?.to_vec(),
                ))
            })?
        }
    }

    #[test]
    fn logs_in_allocates_permits_and_relays() {
        let now = Instant::now();
        let me: SocketAddr = "192.0.2.10:5000".parse().unwrap();
        let peer: SocketAddr = "203.0.113.4:6000".parse().unwrap();
        let mut server = FakeServer::new("198.51.100.1:50000".parse().unwrap());
        let mut turn = Turn::new("sykk", "hunter2");

        let refusal = server.answer(&turn.allocate(now), me).unwrap();
        let Handled::Send(signed) = turn.handle(now, &refusal) else {
            panic!("no signed retry");
        };
        let allocated = server.answer(&signed, me).unwrap();
        assert_eq!(
            turn.handle(now, &allocated),
            Handled::Allocated {
                relayed: server.relayed,
                mapped: Some(me)
            }
        );

        let asked = turn.send(now, peer, b"check");
        assert_eq!(asked.len(), 1, "a permission first, the packet dropped");
        assert!(turn.send(now, peer, b"again").is_empty(), "asked once");
        let granted = server.answer(&asked[0], me).unwrap();
        assert_eq!(turn.handle(now, &granted), Handled::Nothing);
        assert_eq!(server.permitted, vec![peer.ip()]);

        let sent = turn.send(now, peer, b"media");
        assert_eq!(
            FakeServer::unwrap_send(&sent[0]),
            Some((peer, b"media".to_vec()))
        );
        let back = server.indicate(peer, b"reply");
        assert_eq!(
            turn.handle(now, &back),
            Handled::Data(peer, b"reply".to_vec())
        );

        // A permission being renewed still lets packets through.
        let renewing = now + PERMISSION_FOR;
        let asked = turn.tick(renewing).unwrap();
        assert_eq!(asked.len(), 1);
        assert!(turn.tick(renewing).unwrap().is_empty(), "asked once");
        assert!(FakeServer::unwrap_send(&turn.send(renewing, peer, b"media")[0]).is_some());
        let granted = server.answer(&asked[0], me).unwrap();
        turn.handle(renewing, &granted);

        // Half the lifetime on, the allocation is refreshed, signed.
        let later = now + Duration::from_secs(301);
        let due = turn.tick(later).unwrap();
        assert!(due
            .iter()
            .any(|packet| Message::parse(packet).unwrap().kind == REFRESH));
        assert!(due
            .iter()
            .all(|packet| server.answer(packet, me).unwrap()[0] == 0x01));
    }

    #[test]
    fn says_when_the_password_is_wrong() {
        let now = Instant::now();
        let me: SocketAddr = "192.0.2.10:5000".parse().unwrap();
        let mut server = FakeServer::new("198.51.100.1:50000".parse().unwrap());
        let mut turn = Turn::new("sykk", "wrong");
        let refusal = server.answer(&turn.allocate(now), me).unwrap();
        let Handled::Send(signed) = turn.handle(now, &refusal) else {
            panic!("no signed retry");
        };
        let refusal = server.answer(&signed, me).unwrap();
        assert_eq!(
            turn.handle(now, &refusal),
            Handled::Refused("the TURN server refused the username and password".into())
        );
    }

    #[test]
    fn gives_up_on_a_server_that_does_not_answer() {
        let now = Instant::now();
        let mut turn = Turn::new("sykk", "hunter2");
        turn.allocate(now);
        let mut at = now;
        let mut sent = 0;
        let gave_up = loop {
            at += Duration::from_millis(100);
            match turn.tick(at) {
                Ok(packets) => sent += packets.len(),
                Err(why) => break why,
            }
            assert!(at < now + Duration::from_secs(60), "never gave up");
        };
        assert_eq!(sent, (MOST_TRIES - 1) as usize);
        assert_eq!(gave_up, "the TURN server stopped answering");
    }
}
