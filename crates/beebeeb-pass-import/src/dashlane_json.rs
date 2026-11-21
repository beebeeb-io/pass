//! Dashlane json importer: an object whose keys are record sections (`AUTHENTIFIANT`, `SECURENOTE`,
//! `PAYMENTMEANS_CREDITCARD`, `IDENTITY`, ...), each an array of flat records. Mapping is shared with
//! the csv importer.

use serde_json::Value;

use crate::dashlane_csv::{Kind, Row, build};
use crate::{Builder, Import, ImportError};

fn section_kind(key: &str) -> Option<Kind> {
    let k = key.to_uppercase();
    Some(
        if k.starts_with("AUTHENTIFIANT") || k.starts_with("CREDENTIAL") {
            Kind::Login
        } else if k.starts_with("SECURENOTE") || k == "NOTES" || k == "NOTE" {
            Kind::Note
        } else if k.contains("CREDITCARD") {
            Kind::Card
        } else if matches!(
            k.as_str(),
            "IDENTITY" | "ADDRESS" | "PHONE" | "EMAIL" | "COMPANY"
        ) {
            Kind::Personal
        } else if k.contains("PASSPORT") || k.contains("DRIVER") || k == "IDCARD" || k == "IDS" {
            Kind::Id
        } else {
            return None;
        },
    )
}

fn scalar(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Bool(_) | Value::Number(_) => v.to_string(),
        _ => v.to_string(),
    }
}

pub(crate) fn import(
    data: &[u8],
    now_ms: i64,
    _password: Option<&str>,
) -> Result<Import, ImportError> {
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    let root: Value = serde_json::from_slice(data)
        .map_err(|e| ImportError::Format("dashlane json", e.to_string()))?;
    let Some(sections) = root.as_object() else {
        return Err(ImportError::Format(
            "dashlane json",
            "expected an object of sections".into(),
        ));
    };
    let mut b = Builder::default();
    let mut any = false;
    for (key, val) in sections {
        let Some(entries) = val.as_array() else {
            continue;
        };
        any = true;
        let Some(kind) = section_kind(key) else {
            for (i, e) in entries.iter().enumerate() {
                let label = e
                    .get("title")
                    .and_then(Value::as_str)
                    .filter(|t| !t.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("{key} {}", i + 1));
                b.skip(label, format!("unsupported section {key}"));
            }
            continue;
        };
        for (i, e) in entries.iter().enumerate() {
            let Some(obj) = e.as_object() else {
                b.skip(format!("{key} {}", i + 1), "not an object");
                continue;
            };
            let label = obj
                .get("title")
                .and_then(Value::as_str)
                .filter(|t| !t.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| format!("{key} {}", i + 1));
            let mut pairs: Vec<(String, String)> =
                obj.iter().map(|(k, v)| (k.clone(), scalar(v))).collect();
            if kind == Kind::Id && !obj.contains_key("type") {
                pairs.push(("type".into(), key.to_lowercase())); // section name says passport / driver licence
            }
            build(kind, Row::new(pairs), label, now_ms, &mut b);
        }
    }
    if !any {
        return Err(ImportError::Format(
            "dashlane json",
            "no record sections".into(),
        ));
    }
    Ok(b.finish())
}
