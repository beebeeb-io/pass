Beebeeb Pass 0.2.2 for macOS and Windows.

What's new:
- Who has access also lists single items that others shared from your vault, and invites that are still open.
- Opening Pass a second time brings the window you have to the front.
- With Microsoft Edge, Pass shows you where to get its browser extension.
- Your vault opens at once; what changed follows.
- An import of 1,500 items takes seconds, and shows how far it is.
- Files go up and down while you go on working.
- Health shows its lists at once.
- Search also finds websites.
- A press on Unlock counts, also while Pass is still finishing something.
- Quick access has its own size on Windows.
- Browse opens the file window at once on Windows.
- On a Mac, Install the browser extension opens the store page. With Chrome it did nothing.
- When you sign out in your browser while typing an item, Pass asks first.

Install on macOS: open the dmg, then drag "Beebeeb Pass.app" to Applications.
Install on Windows: run the setup. It installs for your user only and needs no administrator rights.

- Universal build: runs on Apple Silicon and Intel Macs.
- macOS: signed with Developer ID (Devidee B.V.) and notarized by Apple.
- Windows: signed with Authenticode (Initlabs B.V.).

No automatic updates yet: to update, download the new version from beebeeb.io and install it over the old one.

SHA-256: the .sha256 file attached to each download holds the expected value.
- macOS: `shasum -a 256 beebeeb-pass-macos-universal-0.2.2.dmg`
- Windows (PowerShell): `Get-FileHash .\beebeeb-pass-setup-windows-0.2.2.exe -Algorithm SHA256`
The result must equal the value in the .sha256 file.
