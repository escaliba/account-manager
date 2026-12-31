use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use windows::core::{PCWSTR, Result};

fn blob(data: &[u8]) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr().cast_mut(),
    }
}

fn take(output: CRYPT_INTEGER_BLOB) -> Vec<u8> {
    unsafe {
        let bytes = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let copy = bytes.to_vec();
        bytes.fill(0);
        LocalFree(Some(HLOCAL(output.pbData.cast())));
        copy
    }
}

pub fn protect(data: &[u8]) -> Result<Vec<u8>> {
    protect_with(data, &[])
}

pub fn unprotect(data: &[u8]) -> Result<Vec<u8>> {
    unprotect_with(data, &[])
}

pub fn protect_with(data: &[u8], entropy: &[u8]) -> Result<Vec<u8>> {
    let mut output = CRYPT_INTEGER_BLOB::default();
    let entropy = (!entropy.is_empty()).then(|| blob(entropy));
    unsafe {
        CryptProtectData(
            &blob(data),
            PCWSTR::null(),
            entropy.as_ref().map(std::ptr::from_ref),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )?;
    }
    Ok(take(output))
}

pub fn unprotect_with(data: &[u8], entropy: &[u8]) -> Result<Vec<u8>> {
    let mut output = CRYPT_INTEGER_BLOB::default();
    let entropy = (!entropy.is_empty()).then(|| blob(entropy));
    unsafe {
        CryptUnprotectData(
            &blob(data),
            None,
            entropy.as_ref().map(std::ptr::from_ref),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )?;
    }
    Ok(take(output))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_hides_the_input() {
        let secret = b"_|WARNING:-DO-NOT-SHARE-THIS";
        let sealed = protect(secret).unwrap();
        assert!(!sealed.windows(secret.len()).any(|part| part == secret));
        assert_eq!(unprotect(&sealed).unwrap(), secret);
    }

    #[test]
    fn rejects_tampered_data() {
        let mut sealed = protect(b"secret").unwrap();
        let last = sealed.len() - 1;
        sealed[last] ^= 0xff;
        assert!(unprotect(&sealed).is_err());
    }
}
