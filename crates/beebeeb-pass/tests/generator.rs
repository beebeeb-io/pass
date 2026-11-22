use beebeeb_pass::generator::*;
use beebeeb_pass::ssh::ssh_keygen;
use ssh_key::{HashAlg, PrivateKey, PublicKey};

#[test]
fn wordlist_is_eff_large() {
    let w = wordlist();
    assert_eq!(w.len(), 7776);
    assert!(
        w.iter()
            .all(|x| x.chars().all(|c| c.is_ascii_lowercase() || c == '-'))
    );
}

#[test]
fn passphrase_entropy_math() {
    let o = PassphraseOptions {
        words: 6,
        ..Default::default()
    };
    assert!((o.entropy_bits().unwrap() - 6.0 * 7776f64.log2()).abs() < 1e-9);
    let n = PassphraseOptions {
        words: 6,
        number: true,
        ..Default::default()
    };
    assert!((n.entropy_bits().unwrap() - (6.0 * 7776f64.log2() + 10f64.log2())).abs() < 1e-9);
    assert!((pin_entropy_bits(6).unwrap() - 6.0 * 10f64.log2()).abs() < 1e-9);
}

#[test]
fn passphrase_shape() {
    let list = wordlist();
    for words in 3..=12 {
        let o = PassphraseOptions {
            words,
            separator: "_".into(),
            capitalize: false,
            number: false,
        };
        let p = o.generate().unwrap();
        let parts: Vec<&str> = p.split('_').collect();
        assert_eq!(parts.len(), words);
        assert!(parts.iter().all(|w| list.contains(w)));
    }
    let o = PassphraseOptions {
        words: 4,
        separator: " ".into(),
        capitalize: true,
        number: true,
    };
    let p = o.generate().unwrap();
    let (body, digit) = p.split_at(p.len() - 1);
    assert!(digit.chars().all(|c| c.is_ascii_digit()));
    let parts: Vec<&str> = body.split(' ').collect();
    assert_eq!(parts.len(), 4);
    for w in parts {
        assert!(w.chars().next().unwrap().is_uppercase());
        assert!(list.contains(&w.to_lowercase().as_str()));
    }
    // empty separator is allowed
    let o = PassphraseOptions {
        words: 3,
        separator: String::new(),
        ..Default::default()
    };
    assert!(!o.generate().unwrap().contains('-') || list.iter().any(|w| w.contains('-')));
}

#[test]
fn passphrase_bounds() {
    for words in [2, 13] {
        let o = PassphraseOptions {
            words,
            ..Default::default()
        };
        assert_eq!(o.generate(), Err(GeneratorError::WordsOutOfRange));
    }
    let o = PassphraseOptions {
        separator: "123456789".into(),
        ..Default::default()
    };
    assert_eq!(o.generate(), Err(GeneratorError::SeparatorTooLong));
}

#[test]
fn pin_digits_only() {
    for len in 4..=12 {
        for _ in 0..50 {
            let p = generate_pin(len).unwrap();
            assert_eq!(p.len(), len);
            assert!(p.chars().all(|c| c.is_ascii_digit()));
        }
    }
    assert_eq!(generate_pin(3), Err(GeneratorError::PinLengthOutOfRange));
    assert_eq!(generate_pin(13), Err(GeneratorError::PinLengthOutOfRange));
}

#[test]
fn ssh_roundtrip_and_fingerprint_format() {
    let k = ssh_keygen("me@laptop").unwrap();
    assert!(k.private.starts_with("-----BEGIN OPENSSH PRIVATE KEY-----"));
    assert!(k.public.starts_with("ssh-ed25519 ") && k.public.ends_with(" me@laptop"));
    let public = PublicKey::from_openssh(&k.public).unwrap();
    assert_eq!(public.comment(), "me@laptop");
    let private = PrivateKey::from_openssh(&k.private).unwrap();
    assert_eq!(private.public_key().key_data(), public.key_data());
    // ssh-keygen -lf prints `SHA256:<43 chars unpadded base64>`
    assert_eq!(
        public.fingerprint(HashAlg::Sha256).to_string(),
        k.fingerprint
    );
    let b64 = k.fingerprint.strip_prefix("SHA256:").unwrap();
    assert_eq!(b64.len(), 43);
    assert!(!b64.contains('='));
    assert_ne!(
        ssh_keygen("x").unwrap().public,
        ssh_keygen("x").unwrap().public
    );
}
