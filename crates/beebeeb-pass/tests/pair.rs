//! Pairing and channel crypto between the desktop app and the extension (no I/O).

use beebeeb_core::kdf::MasterKey;
use beebeeb_core::opaque::derive_x25519_public;
use beebeeb_pass::pair::*;
use zeroize::Zeroizing;

const EMAIL: &str = "Ada@Example.org";

fn pair() -> (PairRecord, PairRecord, String) {
    let (ext, commit) = ExtHandshake::new(EMAIL);
    let (app, offer) = AppHandshake::new(" ada@example.org ", &commit).unwrap();
    let (mut ext_p, reveal) = ext.on_offer(&offer).unwrap();
    let mut app_p = app.on_reveal(&reveal).unwrap();
    assert_eq!(ext_p.code(), app_p.code());
    let code = ext_p.code();
    ext_p.verify_peer(&app_p.mac()).unwrap();
    app_p.verify_peer(&ext_p.mac()).unwrap();
    (ext_p.finish(), app_p.finish(), code)
}

fn channels() -> (Channel, Channel) {
    let (e, a, _) = pair();
    let (en, an) = (new_nonce(), new_nonce());
    (
        Channel::new(&e, Side::Ext, en, an),
        Channel::new(&a, Side::App, en, an),
    )
}

fn refused(r: Result<impl Sized>) -> Reason {
    match r {
        Err(PairError::Refused(r)) => r,
        Err(e) => panic!("expected refused, got {e}"),
        Ok(_) => panic!("expected refused, got Ok"),
    }
}

#[test]
fn honest_run_gives_same_code_and_record() {
    let (e, a, code) = pair();
    assert_eq!(code.len(), 6);
    assert!(code.bytes().all(|b| b.is_ascii_digit()));
    assert_eq!(e.pair_id, a.pair_id);
    assert_eq!(e.account, a.account);
    assert_eq!(*e.key, *a.key);
    assert_eq!(e.account, account_tag("ada@example.org"));
    let back: PairRecord = serde_json::from_str(&serde_json::to_string(&e).unwrap()).unwrap();
    assert_eq!((back.pair_id, *back.key), (e.pair_id, *e.key));
}

#[test]
fn reveal_not_matching_commit_is_refused() {
    let (ext, commit) = ExtHandshake::new(EMAIL);
    let (app, offer) = AppHandshake::new(EMAIL, &commit).unwrap();
    let (_, reveal) = ext.on_offer(&offer).unwrap();
    let Wire::PairReveal { public, mut salt } = reveal else {
        panic!()
    };
    salt[0] ^= 1;
    assert_eq!(
        refused(app.on_reveal(&Wire::PairReveal { public, salt })),
        Reason::Mismatch
    );
    // a different key under the same salt is refused too
    let (ext, commit) = ExtHandshake::new(EMAIL);
    let (app, offer) = AppHandshake::new(EMAIL, &commit).unwrap();
    let (_, Wire::PairReveal { salt, .. }) = ext.on_offer(&offer).unwrap() else {
        panic!()
    };
    let other = derive_x25519_public(&[7u8; 32]);
    assert_eq!(
        refused(app.on_reveal(&Wire::PairReveal {
            public: other,
            salt
        })),
        Reason::Mismatch
    );
}

#[test]
fn key_swapped_in_the_middle_gives_different_codes() {
    // The attacker (fixed key) sits between the two sides and runs a handshake with each.
    let mitm_priv = [9u8; 32];
    let mitm_pub = derive_x25519_public(&mitm_priv);
    let (ext, commit) = ExtHandshake::new(EMAIL);
    let (app, offer) = AppHandshake::new(EMAIL, &commit).unwrap();
    let Wire::PairOffer { pair_id, .. } = offer else {
        panic!()
    };
    let (ext_p, reveal) = ext
        .on_offer(&Wire::PairOffer {
            public: mitm_pub,
            pair_id,
        })
        .unwrap();
    // the app receives the reveal with the attacker's key where the extension's should be: commit check fails
    let Wire::PairReveal { salt, .. } = reveal else {
        panic!()
    };
    assert_eq!(
        refused(app.on_reveal(&Wire::PairReveal {
            public: mitm_pub,
            salt
        })),
        Reason::Mismatch
    );
    // and a MITM who relays the real commit/reveal but swaps only the app key: codes differ
    let (ext, commit) = ExtHandshake::new(EMAIL);
    let (app, offer) = AppHandshake::new(EMAIL, &commit).unwrap();
    let Wire::PairOffer { pair_id, .. } = offer else {
        panic!()
    };
    let (mut ext2, reveal) = ext
        .on_offer(&Wire::PairOffer {
            public: mitm_pub,
            pair_id,
        })
        .unwrap();
    let mut app2 = app.on_reveal(&reveal).unwrap();
    assert_ne!(ext2.code(), app2.code());
    assert!(ext2.verify_peer(&app2.mac()).is_err());
    assert!(app2.verify_peer(&ext2.mac()).is_err());
    drop(ext_p);
}

#[test]
fn another_account_is_refused_at_new() {
    let (_ext, commit) = ExtHandshake::new("eve@example.org");
    assert_eq!(
        refused(AppHandshake::new(EMAIL, &commit)),
        Reason::OtherAccount
    );
}

#[test]
fn wrong_mac_is_refused_and_no_record_without_it() {
    let (ext, commit) = ExtHandshake::new(EMAIL);
    let (app, offer) = AppHandshake::new(EMAIL, &commit).unwrap();
    let (mut ext_p, reveal) = ext.on_offer(&offer).unwrap();
    let app_p = app.on_reveal(&reveal).unwrap();
    let mut bad = app_p.mac();
    bad[31] ^= 1;
    assert_eq!(refused(ext_p.verify_peer(&bad)), Reason::Mismatch);
    // a side's own MAC is not accepted as the peer's
    assert_eq!(refused(ext_p.verify_peer(&ext_p.mac())), Reason::Mismatch);
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ext_p.finish()));
    assert!(
        r.is_err(),
        "finish before a verified MAC must not yield a record"
    );
}

#[test]
fn channel_round_trips_both_ways() {
    let (mut e, mut a) = channels();
    let w = e.seal(&Inner::RequestUnlock).unwrap();
    assert!(matches!(a.open(&w).unwrap(), Inner::RequestUnlock));
    let w = a.seal(&Inner::State(AppState::Locked)).unwrap();
    assert!(matches!(
        e.open(&w).unwrap(),
        Inner::State(AppState::Locked)
    ));
    let w = e.seal(&Inner::Lock).unwrap();
    assert!(matches!(a.open(&w).unwrap(), Inner::Lock));
}

#[test]
fn channel_refuses_replay_reorder_truncation_tamper() {
    // replay
    let (mut e, mut a) = channels();
    let w1 = e.seal(&Inner::Lock).unwrap();
    a.open(&w1).unwrap();
    assert!(matches!(a.open(&w1), Err(PairError::Seq)));
    // reorder: frame 2 before frame 1
    let (mut e, mut a) = channels();
    let _w1 = e.seal(&Inner::Lock).unwrap();
    let w2 = e.seal(&Inner::SignedOut).unwrap();
    assert!(matches!(a.open(&w2), Err(PairError::Seq)));
    // truncated and tampered ciphertext, and a seq rewritten to the expected number
    for mutate in [0, 1, 2] {
        let (mut e, mut a) = channels();
        let Wire::Msg { seq, mut ct } = e.seal(&Inner::Lock).unwrap() else {
            panic!()
        };
        match mutate {
            0 => ct.truncate(ct.len() - 1),
            1 => {
                let i = ct.len() / 2;
                ct[i] ^= 1
            }
            _ => ct.truncate(10),
        }
        assert!(matches!(
            a.open(&Wire::Msg { seq, ct }),
            Err(PairError::Decrypt)
        ));
        // the channel is closed for good afterwards
        let ok = e.seal(&Inner::Lock).unwrap();
        assert!(matches!(a.open(&ok), Err(PairError::Closed)));
    }
    // frame whose seq is bumped while the aad says otherwise: same-number swap of two frames
    let (mut e, mut a) = channels();
    let Wire::Msg { ct: ct1, .. } = e.seal(&Inner::Lock).unwrap() else {
        panic!()
    };
    let Wire::Msg { ct: ct2, .. } = e.seal(&Inner::SignedOut).unwrap() else {
        panic!()
    };
    assert!(matches!(
        a.open(&Wire::Msg { seq: 1, ct: ct2 }),
        Err(PairError::Decrypt)
    ));
    drop(ct1);
}

#[test]
fn channel_refuses_wrong_direction_and_other_pair_key() {
    let (mut e, mut a) = channels();
    // a frame fed back into its sender
    let w = e.seal(&Inner::Lock).unwrap();
    assert!(matches!(e.open(&w), Err(PairError::Decrypt)));
    let w = a.seal(&Inner::Lock).unwrap();
    assert!(matches!(a.open(&w), Err(PairError::Decrypt)));
    // a frame under another pair key
    let (e1, _, _) = pair();
    let (_, a2, _) = pair();
    let (en, an) = (new_nonce(), new_nonce());
    let mut ch_e = Channel::new(&e1, Side::Ext, en, an);
    let mut ch_a = Channel::new(&a2, Side::App, en, an);
    let w = ch_e.seal(&Inner::Lock).unwrap();
    assert!(matches!(ch_a.open(&w), Err(PairError::Decrypt)));
    // same pair key, other connection nonces
    let (e, a, _) = pair();
    let mut ch_e = Channel::new(&e, Side::Ext, new_nonce(), new_nonce());
    let mut ch_a = Channel::new(&a, Side::App, new_nonce(), new_nonce());
    let w = ch_e.seal(&Inner::Lock).unwrap();
    assert!(matches!(ch_a.open(&w), Err(PairError::Decrypt)));
}

#[test]
fn unlock_round_trips_master_and_token() {
    let (mut e, mut a) = channels();
    let handoff = Handoff {
        master: MasterKey::from_bytes([42u8; 32]),
        token: Zeroizing::new("tok-123".to_string()),
        account: account_tag(EMAIL),
    };
    let w = a.seal(&Inner::Unlock(handoff)).unwrap();
    let Inner::Unlock(h) = e.open(&w).unwrap() else {
        panic!("not unlock")
    };
    assert_eq!(*h.master.to_bytes(), [42u8; 32]);
    assert_eq!(h.token.as_str(), "tok-123");
    assert_eq!(h.account, account_tag(EMAIL));
}

#[test]
fn wire_json_shapes() {
    let (_, commit) = ExtHandshake::new(EMAIL);
    let v: serde_json::Value = serde_json::to_value(&commit).unwrap();
    assert_eq!(v["t"], "pair_commit");
    let w = Wire::PairReveal {
        public: [1u8; 32],
        salt: [2u8; 16],
    };
    let v = serde_json::to_value(&w).unwrap();
    assert!(v["pub"].is_string() && v["salt"].is_string());
    let back: Wire = serde_json::from_value(v).unwrap();
    assert_eq!(back, w);
    let r = serde_json::to_value(Wire::Refused {
        reason: Reason::OtherAccount,
    })
    .unwrap();
    assert_eq!(r["reason"], "other_account");
    let bad = serde_json::json!({"t":"pair_done","mac":"AAAA"});
    assert!(serde_json::from_value::<Wire>(bad).is_err());
}

#[test]
fn debug_output_leaks_nothing() {
    let (e, _, _) = pair();
    let key_b64 = base64_of(&*e.key);
    let dbg = format!("{e:?}");
    assert!(dbg.contains("redacted"));
    assert!(!dbg.contains(&key_b64));
    assert!(!dbg.contains(&format!("{:?}", &e.key[..8])));

    let handoff = Handoff {
        master: MasterKey::from_bytes([42u8; 32]),
        token: Zeroizing::new("secret-token-xyz".to_string()),
        account: [0u8; 32],
    };
    let dbg = format!("{handoff:?}");
    assert!(!dbg.contains("secret-token-xyz") && !dbg.contains("42"));
    let dbg = format!("{:?}", Inner::Unlock(handoff));
    assert!(!dbg.contains("secret-token-xyz") && !dbg.contains("42"));
}

fn base64_of(b: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(b)
}
