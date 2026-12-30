use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::Aead;
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use zeroize::Zeroizing;

use crate::dpapi;

type Outcome<T> = std::result::Result<T, String>;

const MARK: &[u8] = b"AMLOCK1\0";
const SALT: usize = 16;
const NONCE: usize = 24;
const MEMORY_KIB: u32 = 64 * 1024;
const PASSES: u32 = 3;

pub struct Key {
    salt: [u8; SALT],
    secret: Zeroizing<[u8; 32]>,
}

pub enum Content {
    Plain(Zeroizing<Vec<u8>>),
    Locked(Vec<u8>),
}

impl Key {
    pub fn new(password: &str) -> Outcome<Self> {
        Self::derive(password, rand::random())
    }

    fn derive(password: &str, salt: [u8; SALT]) -> Outcome<Self> {
        let params = Params::new(MEMORY_KIB, PASSES, 1, Some(32)).map_err(|it| it.to_string())?;
        let mut secret = Zeroizing::new([0; 32]);
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into(password.as_bytes(), &salt, secret.as_mut_slice())
            .map_err(|error| error.to_string())?;
        Ok(Self { salt, secret })
    }

    fn cipher(&self) -> XChaCha20Poly1305 {
        XChaCha20Poly1305::new_from_slice(self.secret.as_slice()).expect("the key is 32 bytes")
    }
}

pub fn seal(plain: &[u8], key: Option<&Key>) -> Outcome<Vec<u8>> {
    let sealed = match key {
        None => dpapi::protect(plain),
        Some(key) => {
            let nonce: [u8; NONCE] = rand::random();
            let hidden = key
                .cipher()
                .encrypt(&XNonce::from(nonce), plain)
                .map_err(|_| "encryption failed".to_owned())?;
            dpapi::protect(&[MARK, &key.salt, &nonce, &hidden].concat())
        }
    };
    sealed.map_err(|error| error.message())
}

pub fn open(sealed: &[u8]) -> Outcome<Content> {
    let content = dpapi::unprotect(sealed).map_err(|error| error.message())?;
    Ok(match content.strip_prefix(MARK) {
        Some(envelope) => Content::Locked(envelope.to_vec()),
        None => Content::Plain(Zeroizing::new(content)),
    })
}

pub fn unlock(envelope: &[u8], password: &str) -> Option<(Zeroizing<Vec<u8>>, Key)> {
    let (salt, rest) = envelope.split_first_chunk::<SALT>()?;
    let (nonce, hidden) = rest.split_first_chunk::<NONCE>()?;
    let key = Key::derive(password, *salt).ok()?;
    let plain = key.cipher().decrypt(&XNonce::from(*nonce), hidden).ok()?;
    Some((Zeroizing::new(plain), key))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn envelope(sealed: &[u8]) -> Vec<u8> {
        match open(sealed).unwrap() {
            Content::Locked(envelope) => envelope,
            Content::Plain(_) => panic!("not locked"),
        }
    }

    #[test]
    fn a_password_is_needed_even_after_windows_decrypts_it() {
        let key = Key::new("correct horse").unwrap();
        let sealed = seal(b"cookie-value", Some(&key)).unwrap();
        let envelope = envelope(&sealed);
        assert!(!envelope.windows(6).any(|part| part == b"cookie"));
        assert!(unlock(&envelope, "Correct horse").is_none());
        assert!(unlock(&envelope, "").is_none());
        assert_eq!(
            *unlock(&envelope, "correct horse").unwrap().0,
            b"cookie-value"
        );
    }

    #[test]
    fn every_save_looks_different_and_changes_are_noticed() {
        let key = Key::new("correct horse").unwrap();
        let first = envelope(&seal(b"same", Some(&key)).unwrap());
        let mut second = envelope(&seal(b"same", Some(&key)).unwrap());
        assert_ne!(first, second);
        let last = second.len() - 1;
        second[last] ^= 1;
        assert!(unlock(&second, "correct horse").is_none());
        assert!(unlock(&[], "correct horse").is_none());
    }

    #[test]
    fn files_without_a_password_stay_readable() {
        let old = dpapi::protect(b"[]").unwrap();
        assert!(matches!(open(&old).unwrap(), Content::Plain(plain) if *plain == b"[]"));
    }
}
