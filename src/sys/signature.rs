//! Checks that an update was signed with the key of this project.

use windows::core::Result;
use windows::Win32::Foundation::{LocalFree, HLOCAL, STATUS_SUCCESS};
use windows::Win32::Security::Cryptography::*;

/// The private part is the secret `UPDATE_SIGNING_KEY` of the repository.
const PUBLIC_KEY: &[u8] = include_bytes!("../../assets/update_key.pem");

fn public_key() -> Result<BCRYPT_KEY_HANDLE> {
    let mut key = BCRYPT_KEY_HANDLE::default();
    unsafe {
        let mut der = vec![0u8; PUBLIC_KEY.len()];
        let mut length = der.len() as u32;
        CryptStringToBinaryA(PUBLIC_KEY, CRYPT_STRING_BASE64HEADER, Some(der.as_mut_ptr()), &mut length, None, None)?;
        der.truncate(length as usize);

        let mut info: *mut CERT_PUBLIC_KEY_INFO = std::ptr::null_mut();
        CryptDecodeObjectEx(
            X509_ASN_ENCODING,
            X509_PUBLIC_KEY_INFO,
            &der,
            CRYPT_DECODE_ALLOC_FLAG,
            None,
            Some((&mut info as *mut *mut CERT_PUBLIC_KEY_INFO).cast()),
            &mut length,
        )?;
        let imported =
            CryptImportPublicKeyInfoEx2(X509_ASN_ENCODING, info, CRYPT_IMPORT_PUBLIC_KEY_FLAGS(0), None, &mut key);
        let _ = LocalFree(Some(HLOCAL(info.cast())));
        imported?;
    }
    Ok(key)
}

/// The signature covers the version too, so that an old program cannot be
/// passed off as a new one.
pub fn is_genuine(version: &str, program: &[u8], signature: &[u8]) -> bool {
    let Ok(key) = public_key().inspect_err(|error| crate::log::error(&format!("Unusable update key: {error}"))) else {
        return false;
    };
    let signed = [version.as_bytes(), b"\n", program].concat();
    let mut hash = [0u8; 32];
    let padding = BCRYPT_PKCS1_PADDING_INFO { pszAlgId: BCRYPT_SHA256_ALGORITHM };
    unsafe {
        let hashed = BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, &signed, &mut hash);
        let verified =
            BCryptVerifySignature(key, Some((&raw const padding).cast()), &hash, signature, BCRYPT_PAD_PKCS1);
        let _ = BCryptDestroyKey(key);
        hashed == STATUS_SUCCESS && verified == STATUS_SUCCESS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made with the private key for version 1.0.0 and the program "MZ test".
    const SIGNATURE: &[&str] = &[
        "3ffb5f81ad8c3c2f948e15139d0e5aa62ddabf275fc5dffcd07e350eafbfc4f401c86d1f9f2a5cb1c8dffbd4f945d0ca",
        "fa187d64c35d5a488bc9f6ccb6fe679276c4fed45e990eff76d7950121d1c67d0be6112f11724007218001c6b528451b",
        "32c147459939c51335a6afaa387df72e5d8739db8f6ba3bf7fc835b0f2b6b8c0ec06029fa3d98dde372556b07cffed7a",
        "06cd14ae56030a40065533a747e62bebcc98602adeb99a7bde0ff6a8c62dd91074e2a75f8a706172ba59528988ec3688",
        "082f6663b7c6dced92251e14e1232dacc2d1da8c373276301598984a49daeb6bce515021290dc059f5fa8386041281a4",
        "fd1f38f35b59da25af5eae6523fc26782d70949dff19c90a39cec8c97f33c4e68f60322e4880ea88bc2a4145757ffc7e",
        "e38b66a8e4073a7862a333e21c801f95c7b8a4145eb5108218e06788065ba80f56dec2dfc5d9efadf333144329801a4d",
        "fbbc8e71d9e2d50f4763516c468d5a8e4e3248b57689e8747897147b88da999e76ac7c26b725c8cb74fdafc7b9948703",
    ];

    #[test]
    fn accepts_only_what_was_signed() {
        let signature = crate::files::from_hex(&SIGNATURE.concat()).unwrap();
        assert!(is_genuine("1.0.0", b"MZ test", &signature));
        assert!(!is_genuine("1.0.1", b"MZ test", &signature));
        assert!(!is_genuine("1.0.0", b"MZ tesT", &signature));
        assert!(!is_genuine("1.0.0", b"MZ test", &signature[1..]));
        assert!(!is_genuine("1.0.0", b"MZ test", b""));
    }
}
