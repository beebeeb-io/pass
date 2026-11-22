//! Firefox (and Firefox-based) password csv: `url,username,password,httpRealm,formActionOrigin,guid,
//! timeCreated,timeLastUsed,timePasswordChanged`, times in unix ms.

use beebeeb_pass::model::{FieldKind, Item, ItemType};

use crate::{Builder, Import, ImportError, add_field, add_url};

pub(crate) fn import(
    data: &[u8],
    now_ms: i64,
    _password: Option<&str>,
) -> Result<Import, ImportError> {
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    let mut rdr = csv::ReaderBuilder::new().flexible(true).from_reader(data);
    let err = |e: csv::Error| ImportError::Format("firefox csv", e.to_string());
    let headers: Vec<String> = rdr
        .headers()
        .map_err(err)?
        .iter()
        .map(|h| h.trim().to_lowercase())
        .collect();
    let col = |n: &str| headers.iter().position(|h| h == n);
    let (Some(url_c), Some(user_c), Some(pass_c)) = (col("url"), col("username"), col("password"))
    else {
        return Err(ImportError::Format(
            "firefox csv",
            "missing url/username/password columns".into(),
        ));
    };
    let (realm_c, created_c, changed_c) = (
        col("httprealm"),
        col("timecreated"),
        col("timepasswordchanged"),
    );
    let mut b = Builder::default();
    for (i, rec) in rdr.records().enumerate() {
        let rec = rec.map_err(err)?;
        let get = |c: Option<usize>| c.and_then(|c| rec.get(c)).unwrap_or("").trim();
        let (url, user, pass) = (
            get(Some(url_c)),
            get(Some(user_c)),
            rec.get(pass_c).unwrap_or(""),
        );
        let label = if url.is_empty() {
            format!("row {}", i + 2)
        } else {
            url.to_string()
        };
        if url.is_empty() && user.is_empty() && pass.is_empty() {
            b.skip(label, "empty entry");
            continue;
        }
        // Title: the host of the url, falling back to the url itself.
        let host = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
        let host = host.split(['/', '?', '#']).next().unwrap_or(host);
        let mut item = Item::new(
            ItemType::Login,
            if host.is_empty() { url } else { host },
            now_ms,
        );
        add_field(&mut item, "Username", FieldKind::Text, user);
        add_field(&mut item, "Password", FieldKind::Hidden, pass);
        add_url(&mut item, url);
        add_field(&mut item, "HTTP realm", FieldKind::Text, get(realm_c));
        if let Ok(ms) = get(created_c).parse::<i64>()
            && ms > 0
        {
            item.created = ms;
            item.updated = ms;
        }
        if let Ok(ms) = get(changed_c).parse::<i64>()
            && ms >= item.created
        {
            item.updated = ms;
        }
        b.push(item);
    }
    Ok(b.finish())
}
