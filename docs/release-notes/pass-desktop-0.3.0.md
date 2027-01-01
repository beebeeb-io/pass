Beebeeb Pass 0.3.0 for macOS and Windows.

What's new:
- Import shows you, step by step, how to get your passwords out of your old password manager.
- An empty vault shows where to begin.
- Health only says Healthy when there is nothing to look at.
- An item that somebody no longer shares with you closes by itself within a minute.

Install on macOS: open the dmg, then drag "Beebeeb Pass.app" to Applications.
Install on Windows: run the setup. It installs for your user only and needs no administrator rights.

- Universal build: runs on Apple Silicon and Intel Macs.
- macOS: signed with Developer ID (Devidee B.V.) and notarized by Apple.
- Windows: signed with Authenticode (Initlabs B.V.).

No automatic updates yet: to update, download the new version from beebeeb.io and install it over the old one.

SHA-256: the .sha256 file attached to each download holds the expected value.
- macOS: `shasum -a 256 beebeeb-pass-macos-universal-0.3.0.dmg`
- Windows (PowerShell): `Get-FileHash .\beebeeb-pass-setup-windows-0.3.0.exe -Algorithm SHA256`
The result must equal the value in the .sha256 file.
