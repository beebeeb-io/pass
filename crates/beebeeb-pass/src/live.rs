//! The live socket, read the same way by every Rust and web client.
//!
//! The server pushes `{"type":"pass.vault_changed","data":{"vault_id":"<uuid>","revision":12},"timestamp":".."}`
//! (usage: `pass.usage_changed` with `"version"`). Frames carry no secrets, only ids and counters; the client
//! pulls to learn what changed. Anything else (other types, bad JSON) reads as `None`, never a panic.

use rand::Rng;
use serde::Deserialize;
use uuid::Uuid;

/// What a frame announces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveKind {
    /// The vault reached `revision`.
    Vault { revision: u64 },
    /// The vault's usage blob reached `version`.
    Usage { version: u64 },
}

/// One parsed frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiveEvent {
    pub vault_id: Uuid,
    pub kind: LiveKind,
}

#[derive(Deserialize)]
struct Frame {
    #[serde(rename = "type")]
    ty: String,
    data: Data,
}

#[derive(Deserialize)]
struct Data {
    vault_id: Uuid,
    revision: Option<u64>,
    version: Option<u64>,
}

/// Reads a socket frame; `None` for an unknown type, a missing counter or bad JSON.
pub fn parse(text: &str) -> Option<LiveEvent> {
    let f: Frame = serde_json::from_str(text).ok()?;
    let kind = match f.ty.as_str() {
        "pass.vault_changed" => LiveKind::Vault {
            revision: f.data.revision?,
        },
        "pass.usage_changed" => LiveKind::Usage {
            version: f.data.version?,
        },
        _ => return None,
    };
    Some(LiveEvent {
        vault_id: f.data.vault_id,
        kind,
    })
}

/// True when the event is a vault change past `cached_revision`. Usage events never ask for an item pull.
pub fn needs_pull(cached_revision: u64, ev: &LiveEvent) -> bool {
    matches!(ev.kind, LiveKind::Vault { revision } if revision > cached_revision)
}

/// Delay before reconnect attempt `attempt` (0 first): 1 s doubling to 30 s, +-20 % jitter.
pub fn backoff_ms(attempt: u32) -> u64 {
    jittered(attempt, rand::thread_rng().gen_range(0.8..=1.2))
}

fn jittered(attempt: u32, factor: f64) -> u64 {
    let base = 1000u64 << attempt.min(5);
    ((base.min(30_000) as f64) * factor).round() as u64
}

/// The socket URL for an API base (`http` -> `ws`, `https` -> `wss`). The caller appends the token.
/// Takes the server origin or the API root the clients hold (`.../api`): both give `.../api/v1/pass/ws`.
pub fn ws_url(api_base: &str) -> String {
    let base = api_base.trim_end_matches('/');
    let base = base.strip_suffix("/api").unwrap_or(base);
    let rest = if let Some(r) = base.strip_prefix("https://") {
        format!("wss://{r}")
    } else if let Some(r) = base.strip_prefix("http://") {
        format!("ws://{r}")
    } else {
        base.to_string()
    };
    format!("{rest}/api/v1/pass/ws")
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "7c1f0c52-0000-4000-8000-000000000001";

    #[test]
    fn parses_both_kinds() {
        let v = parse(&format!(
            r#"{{"type":"pass.vault_changed","data":{{"vault_id":"{ID}","revision":12}},"timestamp":"t"}}"#
        ))
        .unwrap();
        assert_eq!(v.kind, LiveKind::Vault { revision: 12 });
        let u = parse(&format!(
            r#"{{"type":"pass.usage_changed","data":{{"vault_id":"{ID}","version":3}}}}"#
        ))
        .unwrap();
        assert_eq!(u.kind, LiveKind::Usage { version: 3 });
    }

    #[test]
    fn junk_is_none() {
        assert!(parse("nope").is_none());
        assert!(parse(r#"{"type":"file.created","data":{}}"#).is_none());
        assert!(
            parse(&format!(
                r#"{{"type":"pass.vault_changed","data":{{"vault_id":"{ID}"}}}}"#
            ))
            .is_none()
        );
        assert!(
            parse(r#"{"type":"pass.vault_changed","data":{"vault_id":"x","revision":1}}"#)
                .is_none()
        );
    }

    #[test]
    fn pull_only_when_ahead() {
        let ev = |kind| LiveEvent {
            vault_id: Uuid::nil(),
            kind,
        };
        assert!(needs_pull(4, &ev(LiveKind::Vault { revision: 5 })));
        assert!(!needs_pull(5, &ev(LiveKind::Vault { revision: 5 })));
        assert!(!needs_pull(0, &ev(LiveKind::Usage { version: 9 })));
    }

    #[test]
    fn backoff_doubles_to_cap_with_jitter() {
        assert_eq!(jittered(0, 1.0), 1000);
        assert_eq!(jittered(3, 1.0), 8000);
        assert_eq!(jittered(5, 1.0), 30_000);
        assert_eq!(jittered(40, 1.0), 30_000);
        for a in 0..12 {
            let b = backoff_ms(a);
            let base = jittered(a, 1.0) as f64;
            assert!(b as f64 >= base * 0.79 && b as f64 <= base * 1.21);
        }
    }

    #[test]
    fn url_scheme() {
        assert_eq!(
            ws_url("https://api.beebeeb.io"),
            "wss://api.beebeeb.io/api/v1/pass/ws"
        );
        assert_eq!(
            ws_url("http://localhost:3001/"),
            "ws://localhost:3001/api/v1/pass/ws"
        );
        // The desktop and web clients pass their API root.
        assert_eq!(
            ws_url("http://localhost:3001/api"),
            "ws://localhost:3001/api/v1/pass/ws"
        );
        assert_eq!(
            ws_url("https://api.beebeeb.io/api/"),
            "wss://api.beebeeb.io/api/v1/pass/ws"
        );
    }
}
