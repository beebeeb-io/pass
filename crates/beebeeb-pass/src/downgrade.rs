//! Account to local downgrade (po-12): owned vaults are copied into a new local root. The vault key stays
//! the same and is only re-wrapped under the new root, so every item envelope and attachment frame is copied
//! byte for byte. Nothing is ever written to the remote.
use beebeeb_core::product_keys::ProductKey;
use uuid::Uuid;

use crate::api::{CreateVault, PassTransport, PutItem, Role, b64, unb64};
use crate::attach::copy_frames;
use crate::cache::PassCache;
use crate::envelope::wrap_vault_key;
use crate::error::PassError;
use crate::local::LocalRoot;
use crate::store::{LocalBackend, LocalTransport};
use crate::sync::SyncClient;
use crate::upgrade::{PlanVault, Progress, VerifyReport};

/// What a copied account vault held at copy time: the vault row's revision (what a delete must send) and the
/// items revision (rises on every item write). If either has moved, something changed after the copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CopiedRevision {
    pub id: Uuid,
    pub vault: u64,
    pub items: u64,
}

pub struct DowngradePlan {
    pub vaults: Vec<PlanVault>,
    pub skipped_shared: Vec<(Uuid, String)>,
}

pub async fn plan<R: PassTransport, RC: PassCache>(
    remote: &mut SyncClient<R, RC>,
    account_root: &ProductKey,
) -> Result<DowngradePlan, PassError> {
    let infos = remote.list_vaults(account_root).await?;
    let mut out = DowngradePlan {
        vaults: vec![],
        skipped_shared: vec![],
    };
    for info in infos {
        if info.role != Role::Owner {
            out.skipped_shared.push((info.id, info.name));
            continue;
        }
        let (_, rows) = remote.fetch_since(&info.id, 0).await?;
        let mut pv = PlanVault {
            id: info.id,
            name: info.name,
            items: 0,
            passkeys: 0,
            totp: 0,
            attachments: 0,
            attachment_bytes: 0,
            history_dropped: 0,
        };
        for row in rows {
            let Some(item) = row.item.filter(|_| !row.deleted) else {
                continue;
            };
            pv.items += 1;
            pv.passkeys += item.passkeys.len();
            if item.totp.is_some() {
                pv.totp += 1;
            }
            pv.attachments += item.attachments.len();
            pv.attachment_bytes += item.attachments.iter().map(|a| a.size).sum::<u64>();
        }
        out.vaults.push(pv);
    }
    Ok(out)
}

pub async fn run<R: PassTransport, RC: PassCache, B: LocalBackend>(
    remote: &mut SyncClient<R, RC>,
    account_root: &ProductKey,
    local: &LocalTransport<B>,
    new_root: &LocalRoot,
    vaults: &[Uuid],
    progress: &mut dyn FnMut(Progress),
) -> Result<VerifyReport, PassError> {
    run_with_revisions(remote, account_root, local, new_root, vaults, progress)
        .await
        .map(|(rep, _)| rep)
}

/// Like `run`, and also returns each copied vault's revision as listed before its items were read. Deleting
/// the account vault at that revision fails with a conflict if anything changed after the copy.
pub async fn run_with_revisions<R: PassTransport, RC: PassCache, B: LocalBackend>(
    remote: &mut SyncClient<R, RC>,
    account_root: &ProductKey,
    local: &LocalTransport<B>,
    new_root: &LocalRoot,
    vaults: &[Uuid],
    progress: &mut dyn FnMut(Progress),
) -> Result<(VerifyReport, Vec<CopiedRevision>), PassError> {
    let list = remote.list_vaults(account_root).await?;
    // Validate the whole choice before writing anything locally.
    for id in vaults {
        match list.iter().find(|v| v.id == *id) {
            None => return Err(PassError::UnknownVault(*id)),
            Some(v) if v.role != Role::Owner => {
                return Err(PassError::Format(
                    "only vaults you own can be copied".into(),
                ));
            }
            _ => {}
        }
    }
    let rows = remote.vault_rows().to_vec();
    // (vault, item, ciphertext b64, attachments)
    let mut work = Vec::new();
    let mut revisions: Vec<CopiedRevision> = Vec::new();
    for id in vaults {
        let row = rows
            .iter()
            .find(|r| r.id == *id)
            .ok_or(PassError::UnknownVault(*id))?
            .clone();
        let key = remote.vault_key(id).ok_or(PassError::UnknownVault(*id))?;
        let wrapped = wrap_vault_key(new_root.pass_root(), id, key)?;
        let resp = remote.transport().list_items(id, 0).await?;
        let mut items = Vec::new();
        for r in resp.items {
            let (false, Some(ct)) = (r.deleted, r.ciphertext) else {
                continue;
            };
            let item = remote.open_item(id, &r.id, &unb64(&ct)?)?;
            items.push((r.id, ct, item.attachments));
        }
        revisions.push(CopiedRevision {
            id: *id,
            vault: row.revision,
            items: resp.revision,
        });
        work.push((*id, row, wrapped, items));
    }
    let total: u64 = work
        .iter()
        .map(|(_, _, _, it)| it.len() as u64 + it.iter().map(|i| i.2.len() as u64).sum::<u64>())
        .sum();
    let mut done = 0u64;
    progress(Progress { done, total });

    // One store write for the whole copy; on an error the previous store stays intact.
    local.begin_batch()?;
    let copied: Result<(), PassError> = async {
        for (id, row, wrapped, items) in &work {
            local
                .create_vault(&CreateVault {
                    id: *id,
                    wrapped_key: b64(wrapped),
                    encrypted_meta: row.encrypted_meta.clone(),
                })
                .await?;
            for (item_id, ct, atts) in items {
                local
                    .put_item(
                        id,
                        item_id,
                        &PutItem {
                            ciphertext: ct.clone(),
                            base_revision: 0,
                        },
                    )
                    .await?;
                done += 1;
                progress(Progress { done, total });
                for att in atts {
                    copy_frames(remote.transport(), (id, item_id), local, (id, item_id), att)
                        .await?;
                    done += 1;
                    progress(Progress { done, total });
                }
            }
        }
        Ok(())
    }
    .await;
    match copied {
        Ok(()) => local.commit_batch().await?,
        Err(e) => {
            local.abort_batch().await;
            return Err(e);
        }
    }

    // Verify: byte equality of every envelope and frame, read back from the local store.
    let mut rep = VerifyReport {
        items_ok: 0,
        items_total: 0,
        attachments_ok: 0,
        attachments_total: 0,
        mismatches: vec![],
        ..Default::default()
    };
    for (id, _, _, items) in &work {
        let back = local.list_items(id, 0).await?;
        for (item_id, ct, atts) in items {
            rep.items_total += 1;
            let ok = back
                .items
                .iter()
                .any(|r| r.id == *item_id && !r.deleted && r.ciphertext.as_deref() == Some(ct));
            if ok {
                rep.items_ok += 1;
            } else {
                rep.mismatches.push(*item_id);
            }
            for att in atts {
                rep.attachments_total += 1;
                let mut same = true;
                for i in 0..att.chunks {
                    let a = remote
                        .transport()
                        .attachment_get_chunk(id, item_id, &att.id, i)
                        .await?;
                    let b = local.attachment_get_chunk(id, item_id, &att.id, i).await;
                    if b.ok().as_deref() != Some(a.as_slice()) {
                        same = false;
                        break;
                    }
                }
                if same {
                    rep.attachments_ok += 1;
                } else {
                    rep.mismatches.push(*item_id);
                }
            }
        }
    }
    Ok((rep, revisions))
}
