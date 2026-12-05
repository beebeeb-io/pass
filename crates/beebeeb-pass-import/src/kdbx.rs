//! KeePass database (`.kdbx`, versions 3 and 4) opened with its master password through the `keepass`
//! crate. Key files and challenge-response are not supported (the password is the only key).

use keepass::db::{Group, Value};
use keepass::error::{DatabaseKeyError, DatabaseOpenError};
use keepass::{Database, DatabaseKey};

use crate::keepass_xml::{Rec, emit};
use crate::time::parse_rfc3339_ms;
use crate::{Builder, Import, ImportError};

fn walk(
    b: &mut Builder,
    g: &Group,
    path: &mut Vec<String>,
    in_bin: bool,
    bin: &Option<String>,
    now: i64,
) {
    let bin_here = in_bin || bin.as_deref() == Some(g.uuid.to_string().as_str());
    for e in &g.entries {
        let mut r = Rec {
            group: path.clone(),
            in_recycle_bin: bin_here,
            tags: e.tags.clone(),
            ..Rec::default()
        };
        for (k, v) in &e.fields {
            match v {
                Value::Unprotected(s) => r.strings.push((k.clone(), s.clone())),
                Value::Protected(p) => r.strings.push((
                    k.clone(),
                    String::from_utf8_lossy(p.unsecure()).into_owned(),
                )),
                Value::Bytes(_) => r.attachments.push(k.clone()),
            }
        }
        // the map has no order: keep the output stable
        r.strings.sort();
        r.created = e
            .times
            .get_creation()
            .and_then(|t| parse_rfc3339_ms(&t.to_string()));
        r.updated = e
            .times
            .get_last_modification()
            .and_then(|t| parse_rfc3339_ms(&t.to_string()));
        if e.times.expires {
            r.expires = e.times.get_expiry().map(|t| t.to_string());
        }
        emit(b, r, now, "(untitled)");
    }
    for sub in &g.groups {
        path.push(sub.name.clone());
        walk(b, sub, path, bin_here, bin, now);
        path.pop();
    }
}

pub(crate) fn import(
    data: &[u8],
    now_ms: i64,
    password: Option<&str>,
) -> Result<Import, ImportError> {
    let pw = password
        .filter(|p| !p.is_empty())
        .ok_or_else(|| ImportError::Format("kdbx", "password required".into()))?;
    // The file picks its own key-derivation cost: refuse an absurd one before the keepass crate runs it.
    crate::limits::check_kdbx(data)?;
    let db = Database::parse(data, DatabaseKey::new().with_password(pw)).map_err(|e| match e {
        DatabaseOpenError::Key(DatabaseKeyError::IncorrectKey) => {
            ImportError::Format("kdbx", "wrong password".into())
        }
        DatabaseOpenError::UnsupportedVersion => {
            ImportError::Format("kdbx", "unsupported kdbx version; export as XML".into())
        }
        _ => ImportError::Format("kdbx", "not a readable kdbx file".into()),
    })?;
    let mut b = Builder::default();
    walk(
        &mut b,
        &db.root,
        &mut Vec::new(),
        false,
        &db.meta.recyclebin_uuid.map(|u| u.to_string()),
        now_ms,
    );
    Ok(b.finish())
}
