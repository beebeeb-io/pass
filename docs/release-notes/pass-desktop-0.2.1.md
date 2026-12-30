Beebeeb Pass 0.2.1 for macOS and Windows.

What's new:
- Signed in to another Beebeeb app on this Mac? Continue with Touch ID.
- Pass opens faster: it only fetches what changed.
- Long lists scroll smoothly, and the letters beside the list take you there.
- Importing your own export into the vault it came from no longer adds every item twice.
- When Pass locks while you share, make a Send link or go offline, it tells you afterwards what happened.
- You can decline an invite to a vault.
- After Turn on sync the vault you just uploaded opens.
- Names in Shared with me can be read, and a vault that can't be read is mentioned.
- An open invite to a trusted contact shows the address you typed.
- The window keeps the size you gave it, also after a lock.
- A switch that is off can be seen in light mode.
- Importing from more than one app keeps the notes of each.

Install on macOS: open the dmg, then drag "Beebeeb Pass.app" to Applications.
Install on Windows: run the setup. It installs for your user only and needs no administrator rights.

- Universal build: runs on Apple Silicon and Intel Macs.
- macOS: signed with Developer ID (Devidee B.V.) and notarized by Apple.
- Windows: signed with Authenticode (Initlabs B.V.).

No automatic updates yet: to update, download the new version from beebeeb.io and install it over the old one.

SHA-256: the .sha256 file attached to each download holds the expected value.
- macOS: `shasum -a 256 beebeeb-pass-macos-universal-0.2.1.dmg`
- Windows (PowerShell): `Get-FileHash .\beebeeb-pass-setup-windows-0.2.1.exe -Algorithm SHA256`
The result must equal the value in the .sha256 file.
