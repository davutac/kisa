//! The format of everything sealed: `KISA1`, a 24-byte nonce, then the XChaCha20-Poly1305
//! ciphertext with its tag. The nonce is random, which XChaCha20's is long enough for.

use chacha20poly1305::aead::AeadInOut;
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use kisa_contracts::{SealContext, SealError};
use zeroize::Zeroizing;

pub(crate) const KEY_BYTES: usize = 32;

const FORMAT: &[u8] = b"KISA1";
const NONCE_BYTES: usize = 24;

pub(crate) fn seal(
    key: &[u8],
    context: SealContext<'_>,
    plaintext: &[u8],
) -> Result<Vec<u8>, SealError> {
    let mut nonce = [0; NONCE_BYTES];
    getrandom::fill(&mut nonce).map_err(|_| SealError::Unavailable)?;

    // Only ciphertext ever leaves this buffer, but a failure would leave it holding the plaintext.
    let mut text = Zeroizing::new(plaintext.to_vec());
    let tag = cipher(key)?
        .encrypt_inout_detached(
            &XNonce::from(nonce),
            &associated_data(context),
            text.as_mut_slice().into(),
        )
        .map_err(|_| SealError::Unavailable)?;

    Ok([FORMAT, &nonce, &text, &tag].concat())
}

pub(crate) fn open(
    key: &[u8],
    context: SealContext<'_>,
    sealed: &[u8],
) -> Result<Zeroizing<Vec<u8>>, SealError> {
    let (nonce, ciphertext) = sealed
        .strip_prefix(FORMAT)
        .and_then(<[u8]>::split_first_chunk::<NONCE_BYTES>)
        .ok_or(SealError::Unreadable)?;
    let mut text = Zeroizing::new(ciphertext.to_vec());
    cipher(key)?
        .decrypt_in_place(&XNonce::from(*nonce), &associated_data(context), &mut *text)
        .map_err(|_| SealError::Unreadable)?;

    Ok(text)
}

fn cipher(key: &[u8]) -> Result<XChaCha20Poly1305, SealError> {
    XChaCha20Poly1305::new_from_slice(key).map_err(|_| SealError::Unavailable)
}

/// What the blob belongs to, authenticated with it. No two contexts give the same bytes, whatever
/// an account is called. A change here makes every saved blob unreadable.
fn associated_data(context: SealContext<'_>) -> Vec<u8> {
    match context {
        SealContext::DatabaseKey => b"kisa database key".to_vec(),
        SealContext::Account(account_id) => {
            [b"kisa account:", account_id.as_str().as_bytes()].concat()
        }
    }
}
