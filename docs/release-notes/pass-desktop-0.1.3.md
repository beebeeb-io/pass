Beebeeb Pass 0.1.3 for macOS and Windows.

What's new:
- Scan a QR code with the Mac camera to approve a new device. Typing the code still works.
- Sign in a new device: ask from the new device, approve on this one with a short code, the six digits, and Touch ID, Windows Hello or your password.
- Your password now also opens your vault on a new device, and after a password change elsewhere.
- Sessions can be resumed: Beebeeb Pass stays unlocked for the time you choose (30 days by default) and locks again after.
- Passwords it generates now leave out look-alike characters by default.
- Unlocking from the browser asks only for the system prompt (Touch ID, Windows Hello).
- Browser add-on links (Chrome and Firefox) are set up when the app starts.
- The camera stops when you go back, lock, or finish.

Install on macOS: open the dmg, then drag "Beebeeb Pass.app" to Applications.
Install on Windows: run the setup. It installs for your user only and needs no administrator rights.

- Universal build: runs on Apple Silicon and Intel Macs.
- macOS: signed with Developer ID (Devidee B.V.) and notarized by Apple.
- Windows: signed with Authenticode (Initlabs B.V.).

No automatic updates yet: to update, download the new version from beebeeb.io and install it over the old one.

SHA-256: the .sha256 file attached to each download holds the expected value.
- macOS: `shasum -a 256 beebeeb-pass-macos-universal-0.1.3.dmg`
- Windows (PowerShell): `Get-FileHash .\beebeeb-pass-setup-windows-0.1.3.exe -Algorithm SHA256`
The result must equal the value in the .sha256 file.
