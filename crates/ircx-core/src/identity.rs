//! This machine's call identity: a long-term Ed25519 key that signs every
//! handshake, so a server relaying it cannot swap the fingerprint inside
//! unnoticed once the two people have compared a code.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use ircx_ipc::CallTrust;
use ircx_store::{KnownKey, Store, StoreError};
use ring::digest;
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{self, Ed25519KeyPair, KeyPair, UnparsedPublicKey};

pub const PUBLIC_LEN: usize = 32;
pub const SIGNATURE_LEN: usize = 64;

/// Separates the code from any other hash of the same two keys.
const CODE_CONTEXT: &[u8] = b"ircx call code 1";

/// What a handshake's signature covers besides the call and the SDP.
const SEAL_CONTEXT: &[u8] = b"ircx call handshake 2";

/// Groups of five digits in a code: 20 digits, about 66 bits, which nobody
/// can grind a key to match.
const CODE_GROUPS: usize = 4;

#[derive(Debug, thiserror::Error)]
pub enum IdentityError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("this computer would not give out the randomness a call key needs")]
    Random,
    #[error("the call key in the keyring is damaged")]
    Damaged,
}

pub struct Identity {
    pair: Ed25519KeyPair,
}

impl Identity {
    /// The key kept in the keyring, made and kept there the first time.
    pub fn load_or_create(store: &Store) -> Result<Self, IdentityError> {
        if let Some(saved) = store.call_identity()? {
            let seed = STANDARD.decode(saved).map_err(|_| IdentityError::Damaged)?;
            return Self::from_seed(&seed).ok_or(IdentityError::Damaged);
        }
        let mut seed = [0u8; 32];
        SystemRandom::new()
            .fill(&mut seed)
            .map_err(|_| IdentityError::Random)?;
        let identity = Self::from_seed(&seed).ok_or(IdentityError::Random)?;
        store.save_call_identity(&STANDARD.encode(seed))?;
        Ok(identity)
    }

    /// A key for this run only, for a desktop whose keyring will not keep
    /// one. Nobody can stay verified with it.
    pub fn ephemeral() -> Option<Self> {
        let mut seed = [0u8; 32];
        SystemRandom::new().fill(&mut seed).ok()?;
        Self::from_seed(&seed)
    }

    pub(crate) fn from_seed(seed: &[u8]) -> Option<Self> {
        let pair = Ed25519KeyPair::from_seed_unchecked(seed).ok()?;
        Some(Self { pair })
    }

    pub fn public(&self) -> [u8; PUBLIC_LEN] {
        let mut public = [0u8; PUBLIC_LEN];
        public.copy_from_slice(self.pair.public_key().as_ref());
        public
    }

    pub fn sign(&self, message: &[u8]) -> [u8; SIGNATURE_LEN] {
        let mut signed = [0u8; SIGNATURE_LEN];
        signed.copy_from_slice(self.pair.sign(message).as_ref());
        signed
    }

    /// A packed SDP with this key and its signature over the call and the SDP
    /// after it, as one word.
    pub fn seal(&self, id: &str, packed: &str) -> String {
        let signed = self.sign(&sealed_message(id, packed));
        format!(
            "{packed}.{}.{}",
            STANDARD.encode(self.public()),
            STANDARD.encode(signed)
        )
    }
}

/// A sealed handshake whose signature holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    pub packed: String,
    pub key: Vec<u8>,
}

/// `None` for a handshake that is not sealed, or whose signature does not
/// hold for this call.
pub fn open(id: &str, sealed: &str) -> Option<Opened> {
    let mut parts = sealed.split('.');
    let (packed, key, signed) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let key = STANDARD.decode(key).ok()?;
    let signed = STANDARD.decode(signed).ok()?;
    verify(&key, &sealed_message(id, packed), &signed).then(|| Opened {
        packed: packed.to_string(),
        key,
    })
}

fn sealed_message(id: &str, packed: &str) -> Vec<u8> {
    [SEAL_CONTEXT, b"\0", id.as_bytes(), b"\0", packed.as_bytes()].concat()
}

pub fn verify(public: &[u8], message: &[u8], signed: &[u8]) -> bool {
    public.len() == PUBLIC_LEN
        && UnparsedPublicKey::new(&signature::ED25519, public)
            .verify(message, signed)
            .is_ok()
}

/// The code two people read to each other. It is the same on both ends,
/// whichever key is whose.
pub fn code(one: &[u8], other: &[u8]) -> String {
    let (first, second) = if one <= other {
        (one, other)
    } else {
        (other, one)
    };
    let mut hashing = digest::Context::new(&digest::SHA256);
    hashing.update(CODE_CONTEXT);
    hashing.update(first);
    hashing.update(second);
    let hash = hashing.finish();
    hash.as_ref()
        .chunks(5)
        .take(CODE_GROUPS)
        .map(|chunk| {
            let number = chunk.iter().fold(0u64, |n, byte| n << 8 | u64::from(*byte));
            format!("{:05}", number % 100_000)
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// What a presented key means against the one last seen from that nick.
pub fn trust(known: Option<&KnownKey>, presented: &[u8]) -> CallTrust {
    match known {
        Some(known) if known.verified && known.key == presented => CallTrust::Verified,
        Some(known) if known.verified => CallTrust::KeyChanged,
        _ => CallTrust::Unverified,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_is_made_once_and_kept() {
        let store = Store::open_in_memory().unwrap();
        let made = Identity::load_or_create(&store).unwrap();
        let loaded = Identity::load_or_create(&store).unwrap();
        assert_eq!(made.public(), loaded.public());
    }

    #[test]
    fn a_damaged_key_is_said_to_be_damaged_and_not_replaced() {
        let store = Store::open_in_memory().unwrap();
        store.save_call_identity("not base64!").unwrap();
        assert!(matches!(
            Identity::load_or_create(&store),
            Err(IdentityError::Damaged)
        ));
        assert_eq!(
            store.call_identity().unwrap().as_deref(),
            Some("not base64!")
        );
    }

    #[test]
    fn a_signature_holds_only_for_its_message_and_key() {
        let one = Identity::from_seed(&[1; 32]).unwrap();
        let other = Identity::from_seed(&[2; 32]).unwrap();
        let signed = one.sign(b"offer");
        assert!(verify(&one.public(), b"offer", &signed));
        assert!(!verify(&one.public(), b"other offer", &signed));
        assert!(!verify(&other.public(), b"offer", &signed));
        assert!(!verify(&one.public()[1..], b"offer", &signed));
    }

    #[test]
    fn a_sealed_handshake_opens_only_for_its_call() {
        let one = Identity::from_seed(&[1; 32]).unwrap();
        let sealed = one.seal("abc", "b3Vycw==");
        assert_eq!(
            open("abc", &sealed),
            Some(Opened {
                packed: "b3Vycw==".into(),
                key: one.public().to_vec(),
            })
        );
        assert_eq!(open("abd", &sealed), None);
        assert_eq!(open("abc", "b3Vycw=="), None);
        assert_eq!(
            open("abc", &sealed.replacen("b3Vycw==", "b3Vycx==", 1)),
            None
        );
        assert_eq!(open("abc", &format!("{sealed}.x")), None);

        // A server swapping in its own key has to sign with it, which makes
        // the key it presents its own.
        let other = Identity::from_seed(&[2; 32]).unwrap();
        let (_, rest) = sealed.split_once('.').unwrap();
        let (_, signed) = rest.split_once('.').unwrap();
        let swapped = format!("b3Vycw==.{}.{signed}", STANDARD.encode(other.public()));
        assert_eq!(open("abc", &swapped), None);
    }

    #[test]
    fn both_ends_read_the_same_code() {
        let one = Identity::from_seed(&[1; 32]).unwrap().public();
        let other = Identity::from_seed(&[2; 32]).unwrap().public();
        let code = code(&one, &other);
        assert_eq!(code, super::code(&other, &one));
        assert_eq!(code.len(), 23);
        assert!(code
            .split(' ')
            .all(|group| group.len() == 5 && group.bytes().all(|b| b.is_ascii_digit())));
        let third = Identity::from_seed(&[3; 32]).unwrap().public();
        assert_ne!(code, super::code(&one, &third));
    }

    #[test]
    fn only_the_compared_key_is_verified() {
        let verified = KnownKey {
            key: b"one".to_vec(),
            verified: true,
        };
        let seen = KnownKey {
            key: b"one".to_vec(),
            verified: false,
        };
        assert_eq!(trust(None, b"one"), CallTrust::Unverified);
        assert_eq!(trust(Some(&seen), b"two"), CallTrust::Unverified);
        assert_eq!(trust(Some(&verified), b"one"), CallTrust::Verified);
        assert_eq!(trust(Some(&verified), b"two"), CallTrust::KeyChanged);
    }
}
