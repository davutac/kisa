use std::ptr::null_mut;

use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData,
};
use zeroize::{Zeroize, Zeroizing};

/// Opens what a program of this user protected with `CryptProtectData`, on this computer. `None`
/// when it is another user's, or damaged.
pub fn unprotect(protected: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(protected.len()).ok()?,
        // It is only read, though its type does not say so.
        pbData: protected.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };

    // SAFETY: `input` points at `protected`, which outlives the call, and `output` is written.
    unsafe {
        CryptUnprotectData(
            &raw const input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &raw mut output,
        )
    }
    .ok()?;

    // SAFETY: on success `output` is a buffer of that length which is the caller's to free.
    unsafe {
        let secret = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let copy = Zeroizing::new(secret.to_vec());
        secret.zeroize();
        LocalFree(Some(HLOCAL(output.pbData.cast())));

        Some(copy)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use windows::Win32::Security::Cryptography::CryptProtectData;

    use super::*;

    #[test]
    fn opens_what_this_user_protected_and_nothing_else() {
        let secret = b"a made-up key";
        let input = CRYPT_INTEGER_BLOB {
            cbData: 13,
            pbData: secret.as_ptr().cast_mut(),
        };
        let mut output = CRYPT_INTEGER_BLOB::default();
        // SAFETY: as above.
        let protected = unsafe {
            CryptProtectData(&raw const input, None, None, None, None, 0, &raw mut output).unwrap();
            std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec()
        };

        assert_eq!(*unprotect(&protected).unwrap(), secret);
        assert!(unprotect(b"something else").is_none());
    }
}
