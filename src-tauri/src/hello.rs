use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use windows::Security::Credentials::UI::{UserConsentVerifier, UserConsentVerifierAvailability};
use windows::Security::Credentials::{
    KeyCredential, KeyCredentialCreationOption, KeyCredentialManager, KeyCredentialRetrievalResult,
    KeyCredentialStatus,
};
use windows::Security::Cryptography::CryptographicBuffer;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetForegroundWindow, SetForegroundWindow,
};
use windows::core::{Array, HSTRING, w};
use zeroize::Zeroizing;

use crate::error::{Error, Result};
use crate::seal::{self, Key};

// the key is stored under this name, another one would end PIN unlock
const NAME: &str = "Account Manager";
const LOOK_FOR_PROMPT: Duration = Duration::from_millis(150);

#[derive(Clone, Serialize, Deserialize)]
pub struct Hello {
    challenge: String,
    key: String,
}

impl Hello {
    pub fn wrap(key: &Key, sign: impl FnOnce(&[u8]) -> Result<Vec<u8>>) -> Result<Self> {
        let challenge: [u8; 32] = rand::random();
        let outer = outer_key(&sign(&challenge)?);
        let sealed = seal::lock(&key.to_bytes(), &outer).map_err(Error::StoreWrite)?;
        Ok(Self {
            challenge: BASE64_STANDARD.encode(challenge),
            key: BASE64_STANDARD.encode(sealed),
        })
    }

    pub fn unwrap(&self, sign: impl FnOnce(&[u8]) -> Result<Vec<u8>>) -> Result<Key> {
        let decode = |text: &str| BASE64_STANDARD.decode(text).ok();
        let (challenge, sealed) = decode(&self.challenge)
            .zip(decode(&self.key))
            .ok_or(Error::HelloChanged)?;
        let plain = seal::unlock(&sealed, &outer_key(&sign(&challenge)?));
        plain
            .and_then(|plain| Key::from_bytes(&plain))
            .ok_or(Error::HelloChanged)
    }
}

fn outer_key(signature: &[u8]) -> Key {
    Key::from_secret(Zeroizing::new(Sha256::digest(signature).into()))
}

pub fn is_available() -> bool {
    let supported = KeyCredentialManager::IsSupportedAsync().and_then(|it| it.join());
    let available = UserConsentVerifier::CheckAvailabilityAsync().and_then(|it| it.join());
    supported.unwrap_or(false)
        && available.is_ok_and(|it| it == UserConsentVerifierAvailability::Available)
}

pub fn sign_with_new_key(challenge: &[u8]) -> Result<Vec<u8>> {
    with_prompt_in_front(|| {
        let option = KeyCredentialCreationOption::FailIfExists;
        let made = KeyCredentialManager::RequestCreateAsync(&HSTRING::from(NAME), option)
            .and_then(|it| it.join())
            .map_err(Error::Hello)?;
        let credential = match made.Status().map_err(Error::Hello)? {
            KeyCredentialStatus::CredentialAlreadyExists => open(NAME)?,
            _ => credential(&made)?,
        };
        sign(&credential, challenge)
    })
}

pub fn sign_with_saved_key(challenge: &[u8]) -> Result<Vec<u8>> {
    with_prompt_in_front(|| sign(&open(NAME)?, challenge))
}

pub fn forget_key() {
    let _ = KeyCredentialManager::DeleteAsync(&HSTRING::from(NAME)).and_then(|it| it.join());
}

fn open(name: &str) -> Result<KeyCredential> {
    let found = KeyCredentialManager::OpenAsync(&HSTRING::from(name)).and_then(|it| it.join());
    credential(&found.map_err(Error::Hello)?)
}

fn credential(found: &KeyCredentialRetrievalResult) -> Result<KeyCredential> {
    check(found.Status().map_err(Error::Hello)?)?;
    found.Credential().map_err(Error::Hello)
}

fn sign(credential: &KeyCredential, challenge: &[u8]) -> Result<Vec<u8>> {
    let signed = CryptographicBuffer::CreateFromByteArray(challenge)
        .and_then(|buffer| credential.RequestSignAsync(&buffer))
        .and_then(|it| it.join())
        .map_err(Error::Hello)?;
    check(signed.Status().map_err(Error::Hello)?)?;
    let mut signature = Array::new();
    signed
        .Result()
        .and_then(|buffer| CryptographicBuffer::CopyToByteArray(&buffer, &mut signature))
        .map_err(Error::Hello)?;
    Ok(signature.to_vec())
}

fn check(status: KeyCredentialStatus) -> Result<()> {
    match status {
        KeyCredentialStatus::Success => Ok(()),
        KeyCredentialStatus::NotFound => Err(Error::HelloChanged),
        KeyCredentialStatus::UserCanceled | KeyCredentialStatus::UserPrefersPassword => {
            Err(Error::HelloCancelled)
        }
        KeyCredentialStatus::SecurityDeviceLocked => Err(Error::HelloLocked),
        _ => Err(Error::HelloFailed),
    }
}

// Windows opens this prompt behind the window of a desktop app
fn with_prompt_in_front<T>(work: impl FnOnce() -> T) -> T {
    let done = AtomicBool::new(false);
    thread::scope(|scope| {
        scope.spawn(|| {
            while !done.load(Ordering::Relaxed) {
                unsafe {
                    if let Ok(prompt) = FindWindowW(w!("Credential Dialog Xaml Host"), None)
                        && prompt != GetForegroundWindow()
                    {
                        let _ = SetForegroundWindow(prompt);
                    }
                }
                thread::sleep(LOOK_FOR_PROMPT);
            }
        });
        let outcome = work();
        done.store(true, Ordering::Relaxed);
        outcome
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signer(secret: &'static [u8]) -> impl Fn(&[u8]) -> Result<Vec<u8>> {
        move |challenge| Ok([secret, challenge].concat())
    }

    #[test]
    fn only_the_same_windows_key_gives_the_app_key_back() {
        let key = Key::new("long enough").unwrap();
        let hello = Hello::wrap(&key, signer(b"this pc")).unwrap();
        let again = hello.unwrap(signer(b"this pc")).unwrap();
        assert!(again.belongs_to("long enough"));
        let other = hello.unwrap(signer(b"another pc"));
        assert!(matches!(other, Err(Error::HelloChanged)));
        let cancelled = hello.unwrap(|_| Err(Error::HelloCancelled));
        assert!(matches!(cancelled, Err(Error::HelloCancelled)));
    }

    #[test]
    fn a_missing_windows_key_is_noticed_without_a_prompt() {
        assert!(matches!(
            open("account manager test, never made"),
            Err(Error::HelloChanged | Error::Hello(_))
        ));
        is_available();
    }
}
