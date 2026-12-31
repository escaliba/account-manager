use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::Aead;
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

type Outcome<T> = std::result::Result<T, String>;

const SALT: usize = 16;
const NONCE: usize = 24;
const MEMORY_KIB: u32 = 64 * 1024;
const PASSES: u32 = 3;

#[derive(Clone)]
pub struct Key {
    salt: [u8; SALT],
    secret: Zeroizing<[u8; 32]>,
}

impl Key {
    pub fn new(password: &str) -> Outcome<Self> {
        Self::derive(password, rand::random())
    }

    pub fn of(envelope: &[u8], password: &str) -> Option<Self> {
        let (salt, _) = envelope.split_first_chunk::<SALT>()?;
        Self::derive(password, *salt).ok()
    }

    fn derive(password: &str, salt: [u8; SALT]) -> Outcome<Self> {
        let params = Params::new(MEMORY_KIB, PASSES, 1, Some(32)).map_err(|it| it.to_string())?;
        let mut secret = Zeroizing::new([0; 32]);
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into(password.as_bytes(), &salt, secret.as_mut_slice())
            .map_err(|error| error.to_string())?;
        Ok(Self { salt, secret })
    }

    pub fn from_secret(secret: Zeroizing<[u8; 32]>) -> Self {
        Self {
            salt: [0; SALT],
            secret,
        }
    }

    // the way back doesn't exist, so an open app can't open its locked groups
    pub fn for_app(&self) -> Self {
        let digest = Sha256::new()
            .chain_update(b"account manager: app lock")
            .chain_update(self.secret.as_slice());
        Self {
            salt: self.salt,
            secret: Zeroizing::new(digest.finalize().into()),
        }
    }

    pub fn again(&self, password: &str) -> Option<Self> {
        Self::derive(password, self.salt).ok()
    }

    pub fn to_bytes(&self) -> Zeroizing<Vec<u8>> {
        Zeroizing::new([&self.salt[..], &self.secret[..]].concat())
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let (salt, secret) = bytes.split_first_chunk::<SALT>()?;
        Some(Self {
            salt: *salt,
            secret: Zeroizing::new(secret.try_into().ok()?),
        })
    }

    pub fn is(&self, other: &Self) -> bool {
        let pairs = self.secret.iter().zip(other.secret.iter());
        pairs.fold(0, |sum, (a, b)| sum | (a ^ b)) == 0
    }

    pub fn belongs_to(&self, password: &str) -> bool {
        self.again(password).is_some_and(|other| self.is(&other))
    }

    fn cipher(&self) -> XChaCha20Poly1305 {
        XChaCha20Poly1305::new_from_slice(self.secret.as_slice()).expect("the key is 32 bytes")
    }
}

pub fn lock(plain: &[u8], key: &Key) -> Outcome<Vec<u8>> {
    let nonce: [u8; NONCE] = rand::random();
    let hidden = key
        .cipher()
        .encrypt(&XNonce::from(nonce), plain)
        .map_err(|_| "encryption failed".to_owned())?;
    Ok([&key.salt[..], &nonce, &hidden].concat())
}

pub fn unlock(envelope: &[u8], key: &Key) -> Option<Zeroizing<Vec<u8>>> {
    let (_, rest) = envelope.split_first_chunk::<SALT>()?;
    let (nonce, hidden) = rest.split_first_chunk::<NONCE>()?;
    let plain = key.cipher().decrypt(&XNonce::from(*nonce), hidden).ok()?;
    Some(Zeroizing::new(plain))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(envelope: &[u8], password: &str) -> Option<Zeroizing<Vec<u8>>> {
        unlock(envelope, &Key::of(envelope, password)?)
    }

    #[test]
    fn only_the_right_password_opens_it() {
        let key = Key::new("correct horse").unwrap();
        let envelope = lock(b"cookie-value", &key).unwrap();
        assert!(!envelope.windows(6).any(|part| part == b"cookie"));
        assert!(open(&envelope, "Correct horse").is_none());
        assert!(open(&envelope, "").is_none());
        assert_eq!(*open(&envelope, "correct horse").unwrap(), b"cookie-value");
        assert!(key.belongs_to("correct horse") && !key.belongs_to("wrong horse"));
    }

    #[test]
    fn the_key_of_the_app_does_not_open_a_group() {
        let key = Key::new("correct horse").unwrap();
        let (group, app) = (
            lock(b"a", &key).unwrap(),
            lock(b"b", &key.for_app()).unwrap(),
        );
        assert!(unlock(&group, &key.for_app()).is_none() && unlock(&app, &key).is_none());
        let again = Key::of(&app, "correct horse").unwrap();
        assert_eq!(*unlock(&app, &again.for_app()).unwrap(), b"b");
        assert_eq!(*unlock(&group, &again).unwrap(), b"a");
    }

    #[test]
    fn every_save_looks_different_and_changes_are_noticed() {
        let key = Key::new("correct horse").unwrap();
        let first = lock(b"same", &key).unwrap();
        let mut second = lock(b"same", &key).unwrap();
        assert_ne!(first, second);
        let last = second.len() - 1;
        second[last] ^= 1;
        assert!(open(&second, "correct horse").is_none());
        assert!(open(&[], "correct horse").is_none());
    }
}
