//! Decision 8: local mode is silent. One journey, then a scan of the data dir.

#[cfg(test)]
mod tests {
    use super::super::*;
    use crate::net::fake::Server;
    use std::path::Path;

    const PASSWORD: &str = "a long local test password 42";

    fn settle(s: &mut State) {
        for _ in 0..1200 {
            s.drain();
            if !s.busy {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("the worker never finished");
    }

    fn files(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                files(&p, out);
            } else {
                out.push(p);
            }
        }
    }

    fn has(hay: &[u8], needle: &[u8]) -> bool {
        !needle.is_empty() && hay.windows(needle.len()).any(|w| w == needle)
    }

    /// `word` appears as a whole JSON string value (`"word"`, not followed by `:`). Object keys are skipped (field names
    /// such as "row" or "kind" are also phrase words) and so is any match inside a longer base64 run, which holds short words
    /// by chance. Words under 4 letters are skipped.
    fn has_word(hay: &[u8], word: &str) -> bool {
        if word.len() < 4 {
            return false;
        }
        let quoted = format!("\"{word}\"").into_bytes();
        hay.windows(quoted.len())
            .enumerate()
            .any(|(i, w)| w == quoted && hay.get(i + quoted.len()) != Some(&b':'))
    }

    #[test]
    fn a_finished_import_shows_its_result_not_importing() {
        let root = std::env::temp_dir().join(format!("bbpass-po43-{}", Uuid::new_v4()));
        let mut s = State::with(
            root.join("data"),
            Net::new(Server::default()),
            "http://127.0.0.1:9".into(),
            false,
        );
        s.start_local();
        s.local.password.text = PASSWORD.into();
        s.local.confirm.text = PASSWORD.into();
        s.local_password_next();
        settle(&mut s);
        s.local_phrase_later();
        s.local_finish();
        assert_eq!(s.screen, Screen::Vault);

        let items: Vec<String> = (0..3)
            .map(|i| {
                format!(r#"{{"type":1,"name":"t{i}","login":{{"username":"u","password":"p"}}}}"#)
            })
            .collect();
        let bw = root.join("bw.json");
        std::fs::write(
            &bw,
            format!(
                r#"{{"encrypted":false,"folders":[],"items":[{}]}}"#,
                items.join(",")
            ),
        )
        .unwrap();
        s.open_import();
        s.import_format = Format::BitwardenJson;
        s.import_path
            .replace_text(bw.to_string_lossy().into_owned());
        s.preview_import();
        s.confirm_import();
        assert_eq!(s.import_note.as_deref(), Some("Importing 3 items…"));
        settle(&mut s);
        assert_eq!(s.pane, Pane::Import);
        assert_eq!(s.import_note.as_deref(), Some("Imported 3 items."));

        // A failed import ends on the reason too.
        s.import_note = Some("Importing 3 items…".into());
        s.changed(Err(Fail::NotSaved), None, None, false);
        let note = s.import_note.clone().unwrap();
        assert!(!note.starts_with("Importing"), "{note}");
        assert_eq!(Some(note), s.note);
    }

    #[test]
    fn an_offline_journey_makes_no_request_and_writes_no_plaintext() {
        let server = Server::default();
        let root = std::env::temp_dir().join(format!("bbpass-po26-{}", Uuid::new_v4()));
        let dir = root.join("data");
        let out = root.join("out");
        std::fs::create_dir_all(&out).unwrap();
        let mut s = State::with(
            dir.clone(),
            Net::new(server.clone()),
            // A closed port: any request that left the fake would fail loudly.
            "http://127.0.0.1:9".into(),
            false,
        );

        // Create.
        s.start_local();
        s.local.password.text = PASSWORD.into();
        s.local.confirm.text = PASSWORD.into();
        s.local_password_next();
        settle(&mut s);
        assert!(s.is_local(), "{:?}", s.problem);
        let words: Vec<String> = s.local.words.iter().cloned().collect();
        assert_eq!(words.len(), 12);
        s.local_phrase_later();
        s.local_finish();
        assert_eq!(s.screen, Screen::Vault);

        // Import 20 items.
        let titles: Vec<String> = (0..20).map(|i| format!("Zqx-title-{i:02}-kwv")).collect();
        let items: Vec<String> = titles
            .iter()
            .map(|t| {
                format!(
                    r#"{{"type":1,"name":"{t}","login":{{"username":"user-{t}","password":"pw-{t}","uris":[{{"uri":"https://{t}.example"}}]}}}}"#
                )
            })
            .collect();
        let bw = out.join("bw.json");
        std::fs::write(
            &bw,
            format!(
                r#"{{"encrypted":false,"folders":[],"items":[{}]}}"#,
                items.join(",")
            ),
        )
        .unwrap();
        s.open_import();
        s.import_format = Format::BitwardenJson;
        s.import_path
            .replace_text(bw.to_string_lossy().into_owned());
        s.preview_import();
        assert_eq!(
            s.import_preview.as_ref().map(|i| i.items.len()),
            Some(20),
            "{:?}",
            s.import_note
        );
        s.confirm_import();
        settle(&mut s);
        assert_eq!(
            s.open.as_ref().unwrap().items.len(),
            20,
            "{:?}",
            s.import_note
        );

        // Edit one item.
        let edited = "Zqx-edited-kwv".to_string();
        s.selected = Some(0);
        s.edit_item();
        s.draft.title.replace_text(edited.clone());
        s.save_item();
        settle(&mut s);
        assert!(s.problem.is_none(), "{:?}", s.problem);
        let id = s.selected_id().expect("the edited item stays selected");
        assert!(s
            .open
            .as_ref()
            .unwrap()
            .items
            .iter()
            .any(|(i, it)| *i == id && it.title == edited));

        // Attach 1 MiB.
        let blob: Vec<u8> = (0..1024 * 1024u32)
            .map(|i| (i.wrapping_mul(2654435761) >> 13) as u8)
            .collect();
        let att = out.join("blob.bin");
        std::fs::write(&att, &blob).unwrap();
        s.files
            .path
            .replace_text(att.to_string_lossy().into_owned());
        s.add_attachment();
        settle(&mut s);
        assert_eq!(
            s.files.status.as_deref().map(|t| t.starts_with("Added")),
            Some(true),
            "{:?}",
            s.files.status
        );

        // Restore the first revision of the item.
        s.open_history();
        settle(&mut s);
        let rev = s
            .hist
            .revisions
            .as_ref()
            .unwrap_or_else(|| panic!("{:?}", s.hist.failed))
            .last()
            .expect("a past version")
            .revision;
        s.restore_revision(rev);
        s.restore_revision(rev);
        settle(&mut s);
        assert!(s.hist.failed.is_none(), "{:?}", s.hist.failed);
        assert_eq!(s.screen, Screen::Vault);

        // Export CSV.
        let csv = out.join("export.csv");
        s.open_export();
        s.data.export_kind = ExportKind::Csv;
        s.data
            .export_path
            .replace_text(csv.to_string_lossy().into_owned());
        s.run_export();
        settle(&mut s);
        assert!(
            csv.exists(),
            "{:?} {:?} calls={}",
            s.note,
            s.problem,
            server.calls()
        );
        let text = std::fs::read_to_string(&csv).unwrap();
        assert!(text.contains("Zqx-title-07-kwv"));
        s.close_export();

        // Lock, unlock with the password. The lock-time backup goes to the temp dir, never the real Documents.
        let backups = out.join("backups");
        crate::flow::backup::BackupPrefs {
            folder: Some(backups.to_string_lossy().into_owned()),
            last_ms: None,
        }
        .save(&dir);
        s.backup.forget_prefs();
        s.lock();
        settle(&mut s);
        assert_eq!(s.screen, Screen::Locked);
        s.password.text = PASSWORD.into();
        s.submit_unlock();
        settle(&mut s);
        assert_eq!(s.screen, Screen::Vault, "{:?}", s.problem);
        assert_eq!(s.open.as_ref().unwrap().items.len(), 20);
        for _ in 0..100 {
            s.drain();
            if backups.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(
            backups.exists(),
            "the lock-time backup went to the temp folder"
        );

        // Quick panel search.
        s.quick_query.replace_text("zqx-title-07");
        assert_eq!(s.quick_matches().len(), 1);

        // Silent.
        assert_eq!(server.calls(), 0, "local mode made a request");

        // No plaintext on disk (the exported CSV lives outside the data dir).
        let mut all = Vec::new();
        files(&dir, &mut all);
        assert!(!all.is_empty());
        let mut needles: Vec<String> = titles.clone();
        needles.push(edited);
        needles.push(PASSWORD.into());
        for f in &all {
            let bytes = std::fs::read(f).unwrap();
            let name = f.file_name().unwrap().to_string_lossy().into_owned();
            for n in &needles {
                assert!(!has(&bytes, n.as_bytes()), "{name} holds plaintext");
            }
            assert!(!has(&bytes, &blob[..64]), "{name} holds the attachment");
            // Ciphertext (attachment chunks, item blobs) holds any 3-8 letter word by chance, so a lone word counts
            // only in text files (JSON); in every file, three words in a row (any separator) would be the phrase.
            // prefs.json holds app values (theme "system") that are also phrase words, never secrets.
            if std::str::from_utf8(&bytes).is_ok() && !name.ends_with("prefs.json") {
                for w in &words {
                    assert!(!has_word(&bytes, w), "{name} holds a phrase word");
                }
            }
            for run in words.windows(3) {
                for sep in [" ", "-", ",", "", "\n", "\",\""] {
                    assert!(
                        !has(&bytes, run.join(sep).as_bytes()),
                        "{name} holds the phrase"
                    );
                }
            }
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}
