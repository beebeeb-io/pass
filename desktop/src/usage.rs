//! Recents: every copy of an item value and every Quick access fill is recorded in the synced sealed usage blob
//! (`SyncClient::record_use`), so it shows in "Recently used" on iOS and in the extension popup. Runs on a worker
//! thread, never the UI one; a failure is ignored (no dialog). Local vaults are never recorded.

use std::sync::PoisonError;

use beebeeb_pass::model::Item;

use crate::app::State;
use crate::net::block_on;

/// The key of a use: the item's first URL host (lowercase, no `www.`), else `app`.
pub fn key_for(item: &Item) -> String {
    item.urls
        .first()
        .and_then(|u| host_of(u))
        .unwrap_or_else(|| "app".to_string())
}

fn host_of(url: &str) -> Option<String> {
    let u = url.trim();
    let rest = u.find("://").map_or(u, |i| &u[i + 3..]);
    let auth = rest.split(['/', '?', '#']).next()?;
    let auth = auth.rsplit('@').next()?;
    let host = auth
        .split(':')
        .next()?
        .trim_end_matches('.')
        .to_ascii_lowercase();
    let host = host
        .strip_prefix("www.")
        .map_or(host.clone(), str::to_string);
    (!host.is_empty()).then_some(host)
}

/// Record a use of the item at `index` of the open vault. One call per user action.
pub fn record(s: &State, index: usize) {
    let Some(open) = s.open.as_ref() else { return };
    let Some((id, item)) = open.items.get(index) else {
        return;
    };
    let (vault, id, key) = (open.vault_id, id.to_string(), key_for(item));
    let session = s.session.clone();
    let at_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    let _ = rune::task::spawn("pass-usage", move || {
        // Only the client is built under the session: the request runs beside it, so copying a password holds up nothing.
        let client = {
            let sess = session.lock().unwrap_or_else(PoisonError::into_inner);
            sess.beside(&vault)
        };
        let Some(mut c) = client else { return };
        let _ = block_on(c.record_use(&vault, &id, &key, at_ms));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use beebeeb_pass::model::ItemType;

    fn with_url(u: Option<&str>) -> Item {
        let mut i = Item::new(ItemType::Login, "x", 0);
        i.urls = u.map(str::to_string).into_iter().collect();
        i
    }

    #[test]
    fn key_is_first_host_or_app() {
        assert_eq!(
            key_for(&with_url(Some("https://www.Crm.Northwind.studio:8443/x?y"))),
            "crm.northwind.studio"
        );
        assert_eq!(key_for(&with_url(Some("x.com"))), "x.com");
        assert_eq!(key_for(&with_url(None)), "app");
        assert_eq!(key_for(&with_url(Some(" "))), "app");
    }
}
