# KeePass fixtures

Hand-made, no real secrets (every password is a `fixture-pass-N` placeholder).

- `keepass.xml`: KeePass 2 XML export (`KeePassFile`), as written by Database > Export > "KeePass XML (2.x)".
  Format docs: <https://keepass.info/help/base/importexport.html> and <https://keepass.info/help/kb/kdbx_4.html>
  (element names). Covers groups, nested groups, tags, custom strings, `otp`, `TimeOtp-*`, history (ignored),
  an attachment (skipped with a reason) and the recycle bin (imported as trashed).
- `keepass.csv`: KeePass 2 CSV export (default columns). `keepassxc.csv`: KeePassXC CSV export
  (<https://keepassxc.org/docs/KeePassXC_UserGuide#_exporting_databases>).
- `keepass.kdbx`: KDBX 4 database, written once with the `keepass` crate (`save_kdbx4`, Argon2d with
  small cost, ChaCha20 inner cipher) with the same content as the XML. Master password: `fixture-master-pw`.
  No key file.
