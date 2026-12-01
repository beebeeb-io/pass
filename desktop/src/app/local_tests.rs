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
        s.test_make_local(PASSWORD);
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
        let words = s.test_make_local(PASSWORD);
        assert!(s.is_local(), "{:?}", s.problem);
        assert_eq!(words.len(), 12);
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
        assert!(
            s.open
                .as_ref()
                .unwrap()
                .items
                .iter()
                .any(|(i, it)| *i == id && it.title == edited)
        );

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

    fn fresh() -> State {
        let dir = std::env::temp_dir().join(format!("bbpass-hyg-{}", Uuid::new_v4()));
        State::with(
            dir,
            Net::new(Server::default()),
            "http://t/api".into(),
            false,
        )
    }

    #[test]
    fn lock_clears_every_offline_secret() {
        let mut s = fresh();
        s.local.words = zeroize::Zeroizing::new(vec!["word".to_string(); 12]);
        s.local.pending = Some(zeroize::Zeroizing::new("pending-pw".into()));
        s.local.password.text = "pw".into();
        s.local.confirm.text = "pw".into();
        s.local.check[0].text = "word".into();
        s.upgrade.account_phrase.text = "account words".into();
        s.backup.password.text = "bp".into();
        s.backup.phrase.text = "bph".into();
        s.downgrade.password.text = "dp".into();
        s.downgrade.confirm.text = "dp".into();
        s.downgrade.typed.text = "DELETE".into();
        s.phrase.text = "typed remove words".into();
        s.lock_ui.show_import_password = true;
        s.lock();
        assert!(s.local.words.is_empty() && s.local.pending.is_none() && s.local.create.is_none());
        assert!(s.local.password.text.is_empty() && s.local.check[0].text.is_empty());
        assert!(s.upgrade.account_phrase.text.is_empty());
        assert!(s.backup.password.text.is_empty() && s.backup.phrase.text.is_empty());
        assert!(s.downgrade.password.text.is_empty() && s.downgrade.confirm.text.is_empty());
        assert!(s.downgrade.typed.text.is_empty() && s.downgrade.copied.is_none());
        assert!(s.phrase.text.is_empty() && !s.remove_is_open());
    }

    #[test]
    fn lock_and_open_import_hide_the_file_password_again() {
        let mut s = fresh();
        s.lock_ui.show_import_password = true;
        s.open_import();
        assert!(!s.lock_ui.show_import_password, "open resets it");
        s.lock_ui.show_import_password = true;
        s.lock();
        assert!(!s.lock_ui.show_import_password, "lock resets it");
    }

    #[test]
    fn save_as_file_is_unique_private_and_marked_secret() {
        let mut s = fresh();
        s.start_local();
        let words = s.local.words.join(" ");
        let out = std::env::temp_dir().join(format!("bbpass-key-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&out).unwrap();
        s.local_save_key_in(&out);
        s.local_save_key_in(&out);
        let mut names: Vec<_> = std::fs::read_dir(&out)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .collect();
        names.sort();
        assert_eq!(
            names.len(),
            2,
            "the second save never replaces the first: {names:?}"
        );
        for p in &names {
            let n = p.file_name().unwrap().to_str().unwrap();
            assert!(
                n.starts_with("beebeeb-master-key-") && n.ends_with(".txt"),
                "{n}"
            );
            let body = std::fs::read_to_string(p).unwrap();
            assert!(body.contains(&words) && body.contains("secret file"));
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(
                    std::fs::metadata(p).unwrap().permissions().mode() & 0o777,
                    0o600
                );
            }
        }
        assert!(s.local.save_note.as_deref().unwrap().contains("secret"));
        let _ = std::fs::remove_dir_all(out);
    }

    #[test]
    fn turning_on_hello_or_recovering_reloads_the_vault_file() {
        let mut s = fresh();
        let words = s.test_make_local(PASSWORD);
        s.lock();
        settle(&mut s);
        // The file in the window is stale; the unlock must read root.json again.
        let before = s.local.file.as_ref().unwrap().created_ms;
        s.local.file.as_mut().unwrap().created_ms = before + 1;
        s.lock_ui.forgot = true;
        s.lock_ui.phrase.text = words.join(" ");
        s.lock_ui.new_password.text = "another long password 77".into();
        s.submit_recover();
        settle(&mut s);
        assert_eq!(s.screen, Screen::Vault, "{:?}", s.problem);
        assert_eq!(
            s.local.file.as_ref().unwrap().created_ms,
            before,
            "the window's copy was read again from disk"
        );
    }
}

/// po-76: the platform step (3 of 4) pressed the way a person or the probe's uia-click presses it: a pointer press and
/// release in the middle of the keyed element, through the real view in a headless runtime. po-74's bug (the handler on
/// the wrapper row, none on the keyed button) passed every state test; these press the drawn element.
#[cfg(test)]
mod platform_step {
    use super::super::local::{TEST_SETTINGS_OPENED, TEST_UNLOCK_AVAILABLE};
    use super::super::*;
    use crate::net::fake::Server;
    use rune::accesskit::Action;
    use rune::{Env, Runtime};

    const PASSWORD: &str = "a long local test password 42";

    /// The create journey up to the platform step, by the state's own actions; `hello` picks the drawing
    /// (true: PW-K13 with the "Not now" link, false: PW-K13b with "Continue with password").
    fn at_the_platform_step(hello: bool) -> (Runtime<State>, PathBuf) {
        TEST_UNLOCK_AVAILABLE.with(|a| a.set(Some(hello)));
        let root = std::env::temp_dir().join(format!("bbpass-po76-{}", Uuid::new_v4()));
        let mut s = State::with(
            root.join("data"),
            Net::new(Server::default()),
            "http://127.0.0.1:9".into(),
            false,
        );
        s.start_local();
        let words: Vec<String> = s.local.words.iter().cloned().collect();
        s.local_toggle_saved();
        s.local_phrase_written();
        for i in 0..3 {
            let w = words[s.local.check_at[i]].clone();
            s.local.check[i].replace_text(w);
        }
        s.local_confirm();
        s.local.password.replace_text(PASSWORD.to_string());
        s.local.confirm.replace_text(PASSWORD.to_string());
        s.local_password_next();
        assert_eq!(s.local.step, LocalStep::Platform, "{:?}", s.problem);
        let mut rt = Runtime::new(
            s,
            crate::ui::view,
            MAIN_SIZE,
            Env {
                system_dark: false,
                scale: 1.0,
            },
        );
        frames(&mut rt);
        (rt, root)
    }

    fn frames(rt: &mut Runtime<State>) {
        rt.frame(0.0);
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);
    }

    /// Where the accessibility tree (what UIA reads) says the element keyed `key` is: x, y, w, h in window points.
    fn bounds(rt: &Runtime<State>, key: &str) -> Option<[f32; 4]> {
        fn find<'a>(v: &'a serde_json::Value, key: &str) -> Option<&'a serde_json::Value> {
            if v["key"] == key {
                return Some(v);
            }
            v["children"].as_array()?.iter().find_map(|c| find(c, key))
        }
        let tree = rt.accessibility_json();
        let b = find(&tree, key)?["bounds"].as_array()?;
        let n = |i: usize| b.get(i).and_then(|v| v.as_f64()).map(|v| v as f32);
        Some([n(0)?, n(1)?, n(2)?, n(3)?])
    }

    /// A pointer press and release in the middle of the element keyed `key`.
    fn tap(rt: &mut Runtime<State>, key: &str) {
        let b = bounds(rt, key).unwrap_or_else(|| panic!("no element keyed {key} on the screen"));
        assert!(b[2] > 0.0 && b[3] > 0.0, "{key} has no size: {b:?}");
        let (x, y) = (b[0] + b[2] / 2.0, b[1] + b[3] / 2.0);
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        frames(rt);
    }

    /// Lets the worker (Argon2, the vault files) finish, then draws again.
    fn settle(rt: &mut Runtime<State>) {
        for _ in 0..1200 {
            rt.state.drain();
            if !rt.state.busy {
                frames(rt);
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("the worker never finished");
    }

    /// The vault exists, is open behind the card, and the card shows the last step with "Open my vault".
    fn assert_finish_step(rt: &Runtime<State>, how: &str) {
        let s = &rt.state;
        assert_eq!(s.local.step, LocalStep::Import, "{how}: {:?}", s.problem);
        assert_eq!(s.screen, Screen::Local, "{how}");
        assert!(s.problem.is_none(), "{how}: {:?}", s.problem);
        assert!(
            s.is_local() && s.open.is_some(),
            "{how}: no open local vault"
        );
        assert!(
            bounds(rt, "local-skip").is_some(),
            "{how}: no local-skip on the screen"
        );
        assert!(
            bounds(rt, "local-hello-off").is_none(),
            "{how}: still on the platform step"
        );
    }

    #[test]
    fn hello_off_pressed_where_it_is_drawn_moves_to_the_finish_step() {
        // Both drawings carry the id local-hello-off: the link under "Turn on …" and the primary of "isn't available".
        for hello in [true, false] {
            let how = if hello {
                "Not now link (Hello available)"
            } else {
                "Continue with password (Hello unavailable)"
            };
            let (mut rt, root) = at_the_platform_step(hello);
            assert_eq!(bounds(&rt, "local-hello-on").is_some(), hello, "{how}");
            assert_eq!(
                bounds(&rt, "local-open-settings").is_some(),
                !hello,
                "{how}"
            );
            tap(&mut rt, "local-hello-off");
            assert!(
                rt.state.busy || rt.state.local.step == LocalStep::Import,
                "{how}: the press did nothing"
            );
            settle(&mut rt);
            assert_finish_step(&rt, how);
            // No platform unlock was set up, and the last step opens the vault.
            tap(&mut rt, "local-skip");
            assert_eq!(rt.state.screen, Screen::Vault, "{how}");
            let _ = std::fs::remove_dir_all(root);
        }
        TEST_UNLOCK_AVAILABLE.with(|a| a.set(None));
    }

    #[test]
    fn hello_off_invoked_by_an_assistive_client_moves_to_the_finish_step() {
        // UIA Invoke (a screen reader, or the probe when the element has no rectangle) goes through the same handler.
        for hello in [true, false] {
            let (mut rt, root) = at_the_platform_step(hello);
            assert!(
                rt.accessibility_action("local-hello-off", Action::Click, None),
                "local-hello-off takes no Click (hello {hello})"
            );
            frames(&mut rt);
            settle(&mut rt);
            assert_finish_step(
                &rt,
                if hello {
                    "invoke, link"
                } else {
                    "invoke, primary"
                },
            );
            let _ = std::fs::remove_dir_all(root);
        }
        TEST_UNLOCK_AVAILABLE.with(|a| a.set(None));
    }

    #[test]
    fn a_second_press_while_the_vault_is_made_changes_nothing() {
        // The probe's uia-go and an impatient person press twice: one vault, one finish step.
        let (mut rt, root) = at_the_platform_step(true);
        tap(&mut rt, "local-hello-off");
        if bounds(&rt, "local-hello-off").is_some() {
            tap(&mut rt, "local-hello-off");
        }
        settle(&mut rt);
        assert_finish_step(&rt, "pressed twice");
        TEST_UNLOCK_AVAILABLE.with(|a| a.set(None));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn open_settings_pressed_where_it_is_drawn_reaches_its_action() {
        // The other link_center caller (PW-K13b): pressed and invoked, it runs open_unlock_settings and stays on the step.
        let (mut rt, root) = at_the_platform_step(false);
        TEST_SETTINGS_OPENED.with(|n| n.set(0));
        tap(&mut rt, "local-open-settings");
        assert_eq!(
            TEST_SETTINGS_OPENED.with(|n| n.get()),
            1,
            "the press did nothing"
        );
        assert!(rt.accessibility_action("local-open-settings", Action::Click, None));
        frames(&mut rt);
        assert_eq!(
            TEST_SETTINGS_OPENED.with(|n| n.get()),
            2,
            "the invoke did nothing"
        );
        assert_eq!(rt.state.local.step, LocalStep::Platform);
        assert!(!rt.state.busy);
        // The password still waits: "Continue with password" finishes the create afterwards.
        tap(&mut rt, "local-hello-off");
        settle(&mut rt);
        assert_finish_step(&rt, "after Open settings");
        TEST_UNLOCK_AVAILABLE.with(|a| a.set(None));
        let _ = std::fs::remove_dir_all(root);
    }

    /// The name the accessibility tree gives the element keyed `key` (UIA's Name: what the probe's read-secret and
    /// uia-words read).
    fn name(rt: &Runtime<State>, key: &str) -> Option<String> {
        fn find<'a>(v: &'a serde_json::Value, key: &str) -> Option<&'a serde_json::Value> {
            if v["key"] == key {
                return Some(v);
            }
            v["children"].as_array()?.iter().find_map(|c| find(c, key))
        }
        let tree = rt.accessibility_json();
        let v = find(&tree, key)?;
        v["name"]
            .as_str()
            .or_else(|| v["value"].as_str())
            .map(str::to_string)
    }

    /// po-95: the first steps of the real check's step A (offline-probe-final-a.txt), pressed where they are drawn on a
    /// fresh data dir: welcome-offline, the twelve local-word-N, local-saved, local-wrote, then local-check-0..2 named
    /// "Word N" and local-confirm-go. A step-A run that stops before local-check-0 while this passes is not the app
    /// (11-25: a Windows Security prompt left on the VM's desktop took the clicks).
    #[test]
    fn step_a_first_steps_pressed_where_they_are_drawn_reach_the_confirm_fields() {
        let root = std::env::temp_dir().join(format!("bbpass-po95-{}", Uuid::new_v4()));
        let s = State::with(
            root.join("data"),
            Net::new(Server::default()),
            "http://127.0.0.1:9".into(),
            false,
        );
        assert_eq!(s.screen, Screen::Welcome);
        let mut rt = Runtime::new(
            s,
            crate::ui::view,
            MAIN_SIZE,
            Env {
                system_dark: false,
                scale: 1.0,
            },
        );
        frames(&mut rt);
        tap(&mut rt, "welcome-offline");
        assert_eq!(rt.state.screen, Screen::Local, "{:?}", rt.state.problem);
        assert_eq!(rt.state.local.step, LocalStep::Phrase);
        // read-secret:local-word- reads the twelve words by their ids.
        let words: Vec<String> = (1..=12)
            .map(|n| {
                name(&rt, &format!("local-word-{n}"))
                    .unwrap_or_else(|| panic!("no local-word-{n} on the screen"))
            })
            .collect();
        assert_eq!(words, *rt.state.local.words, "the ids are not the words");
        // The box comes first: unticked, "I saved it, verify" is drawn off and a press changes nothing.
        tap(&mut rt, "local-wrote");
        assert_eq!(rt.state.local.step, LocalStep::Phrase);
        tap(&mut rt, "local-saved");
        assert!(
            rt.state.local.saved_ack,
            "the press on local-saved did nothing"
        );
        tap(&mut rt, "local-wrote");
        assert_eq!(rt.state.local.step, LocalStep::Confirm);
        // uia-words:local-check-:local-word- reads "Word N" from each field and types word N.
        for i in 0..3 {
            let key = format!("local-check-{i}");
            assert!(bounds(&rt, &key).is_some(), "no {key} on the screen");
            let label = name(&rt, &key).unwrap_or_else(|| panic!("{key} has no name"));
            let n: usize = label
                .strip_prefix("Word ")
                .and_then(|n| n.parse().ok())
                .unwrap_or_else(|| panic!("{key} is named {label:?}, not \"Word N\""));
            assert_eq!(n, rt.state.local.check_at[i] + 1, "{key}");
            rt.state.local.check[i].replace_text(words[n - 1].clone());
        }
        frames(&mut rt);
        tap(&mut rt, "local-confirm-go");
        assert_eq!(
            rt.state.local.step,
            LocalStep::Password,
            "{:?}",
            rt.state.problem
        );
        assert!(bounds(&rt, "local-password").is_some());
        let _ = std::fs::remove_dir_all(root);
    }
}
