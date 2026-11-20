Fixtures for the Proton Pass and Beebeeb Pass importers. Hand-made, no real data.

- `proton.json`: Proton Pass unencrypted JSON export (`Proton Pass/Data.json` inside the export zip; the test
  also wraps it in a zip). Format: https://proton.me/support/pass-export (export) and the open-source
  `ProtonPass` export model (`ExportedData` / `ItemData`, `contentFormatVersion` 6); times are unix seconds,
  `state` 2 = trash.
- `proton.csv`: Proton Pass csv export, header `type,name,url,email,username,password,note,totp,createTime,modifyTime,vault`
  (same support page).
- `beebeeb-pass.json`: the content of our own encrypted file, as documented in
  `crates/beebeeb-pass/src/export.rs` (task 46). The test packs it into a ZIP with AES-256 entries (password
  `fixture-pass`) the way `export_encrypted` does, so no binary fixture is stored.
