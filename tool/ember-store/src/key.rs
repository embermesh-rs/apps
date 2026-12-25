//! The signature of the catalog. It covers a domain and the exact bytes of the file, so it can never
//! be taken for a signature of anything else.

use std::io::Read;

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use em_manifest::{from_hex_lower, parse_sig};
use zeroize::Zeroizing;

use crate::catalog::{SIGNATURE, hex};
use crate::report::Error;

const DOMAIN: &[u8] = b"EMBERMESH-APPS-1\0";
/// The length of the signature file: 128 digits and a line feed.
pub const SIGNATURE_MAX: usize = 129;
/// The most bytes read as a key, white space included.
const SEED_MAX: usize = 128;

fn message(catalog: &[u8]) -> Vec<u8> {
    [DOMAIN, catalog].concat()
}

/// A public key from 64 lowercase hex digits.
///
/// # Errors
///
/// It is written in another way, or is no usable key.
pub fn public(text: &str) -> Result<VerifyingKey, String> {
    from_hex_lower::<32>(text.as_bytes())
        .and_then(|bytes| VerifyingKey::from_bytes(&bytes).ok())
        .filter(|key| !key.is_weak())
        .ok_or_else(|| "the public key is not 64 lowercase hex digits of an Ed25519 key".into())
}

/// Checks the text of the signature file `sig` over `catalog`.
///
/// # Errors
///
/// The signature is malformed or does not match.
pub fn verify(key: &VerifyingKey, catalog: &[u8], sig: &[u8]) -> Result<(), Error> {
    let bad = |text| Error::rule("E_SIGNATURE", SIGNATURE, text);
    let sig = parse_sig(sig)
        .ok()
        .filter(|_| sig.len() == SIGNATURE_MAX)
        .ok_or_else(|| bad("is not 128 lowercase hex digits and one line feed"))?;
    key.verify_strict(&message(catalog), &Signature::from_bytes(&sig))
        .map_err(|_| bad("the signature does not match the catalog and the public key"))
}

/// Reads a seed of 64 hex digits, as `ember-keygen` writes it. No error shows what was read.
///
/// # Errors
///
/// `from` cannot be read, or holds something else.
pub fn read_seed(from: impl Read) -> Result<SigningKey, String> {
    // There is room for all of it, so reading never leaves a copy behind in a smaller buffer.
    let mut text = Zeroizing::new(Vec::with_capacity(2 * SEED_MAX));
    from.take(SEED_MAX as u64 + 1)
        .read_to_end(&mut text)
        .map_err(|e| format!("standard input: {e}"))?;
    text.make_ascii_lowercase();
    let seed = (text.len() <= SEED_MAX).then_some(text.trim_ascii());
    let seed = seed.and_then(from_hex_lower::<32>).map(Zeroizing::new);
    let seed = seed.ok_or("standard input does not hold a signing key (64 hex digits)")?;
    Ok(SigningKey::from_bytes(&seed))
}

/// Makes a new seed from the next 32 bytes of `random`: the text of its file, 64 lowercase hex digits
/// and a line feed. Every buffer it was in is wiped after use.
///
/// # Errors
///
/// `random` cannot be read, ends early, or gives only zeros.
pub fn new_seed(mut random: impl Read) -> Result<Zeroizing<String>, String> {
    let mut seed = Zeroizing::new([0; 32]);
    random
        .read_exact(&mut *seed)
        .map_err(|e| format!("cannot read random bytes: {e}"))?;
    if *seed == [0; 32] {
        return Err("the random bytes are all zero".into());
    }
    // There is room for all of it, so growing never leaves a copy behind in a smaller buffer.
    let mut text = Zeroizing::new(String::with_capacity(2 * seed.len() + 1));
    for byte in seed.iter() {
        for digit in [byte >> 4, byte & 0xf] {
            text.push(char::from(b"0123456789abcdef"[usize::from(digit)]));
        }
    }
    text.push('\n');
    Ok(text)
}

/// The text of the signature file for `catalog`.
///
/// # Errors
///
/// `key` does not belong to `public`.
pub fn sign(key: &SigningKey, public: &VerifyingKey, catalog: &[u8]) -> Result<String, Error> {
    if key.verifying_key() != *public {
        let text = "the signing key does not belong to --pubkey";
        return Err(Error::rule("E_KEY", SIGNATURE, text));
    }
    let sig = key.sign(&message(catalog)).to_bytes();
    let text = format!("{}\n", hex(&sig));
    verify(public, catalog, text.as_bytes())?;
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made up here, for tests only.
    fn test_key(n: u8) -> SigningKey {
        SigningKey::from_bytes(&[n; 32])
    }

    #[test]
    fn a_signature_is_for_one_key_domain_and_file() {
        let (key, other) = (test_key(1), test_key(2).verifying_key());
        let public = key.verifying_key();
        let sig = sign(&key, &public, b"{}\n").unwrap();
        assert!(verify(&public, b"{}\n", sig.as_bytes()).is_ok());
        assert!(verify(&public, b"{}", sig.as_bytes()).is_err());
        assert!(verify(&other, b"{}\n", sig.as_bytes()).is_err());
        assert!(sign(&key, &other, b"{}\n").is_err());
        for domain in [&b""[..], b"EMBERMESH-MANIFEST-1\0", b"EMBERMESH-APPS-1"] {
            let bytes = key.sign(&[domain, b"{}\n"].concat()).to_bytes();
            assert!(verify(&public, b"{}\n", format!("{}\n", hex(&bytes)).as_bytes()).is_err());
        }
        for bad in [
            sig.trim_end().into(),
            sig.to_uppercase(),
            format!("{sig}\n"),
            String::new(),
        ] {
            assert!(verify(&public, b"{}\n", bad.as_bytes()).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn keys_as_text() {
        let text = hex(test_key(1).verifying_key().as_bytes());
        assert!(public(&text).is_ok());
        assert!(public(&text.to_uppercase()).is_err());
        assert!(public(&format!("{text}\n")).is_err());
        // The neutral element would accept signatures nobody made.
        assert!(public(&format!("01{}", "0".repeat(62))).is_err());
    }

    #[test]
    fn new_seeds() {
        let bytes: [u8; 33] = std::array::from_fn(|i| i as u8 * 7);
        let text = new_seed(&bytes[..]).unwrap();
        assert_eq!(*text, format!("{}\n", hex(&bytes[..32])));
        let seed = read_seed(text.as_bytes()).unwrap();
        assert_eq!(seed.as_bytes()[..], bytes[..32]);
        assert!(new_seed(&bytes[..31]).is_err(), "too few bytes");
        assert!(new_seed(&[0; 32][..]).is_err(), "only zeros");
    }

    #[test]
    fn seeds_as_text() {
        let text = "0a".repeat(32);
        for good in [text.clone(), format!("{text}\n"), text.to_uppercase()] {
            assert!(read_seed(good.as_bytes()).is_ok());
        }
        for bad in [
            "",
            "0a",
            &format!("{text}0a"),
            &format!("{text}{}", " ".repeat(99)),
        ] {
            let why = read_seed(bad.as_bytes()).unwrap_err();
            assert!(!why.contains("0a"), "the text is not shown");
        }
    }
}
