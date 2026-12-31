Beebeeb Pass 0.2.3 for macOS and Windows.

What's new:
- Setup has a window: it shows what it does and opens Pass when it is ready.
- Pass keeps its icon in the taskbar and the Start menu.
- A one-time code that stands in a field of its own shows the code, with its seconds, and Copy copies the code.
- Passkeys have their own row and show their website, user name and date.
- A second one-time code in a 1Password file comes along.
- Icons instead of words for Copy and Reveal on Windows.
- On Windows an update puts the new version in place in one go; until then you keep the Pass you have.

Install on macOS: open the dmg, then drag "Beebeeb Pass.app" to Applications.
Install on Windows: run the setup. It installs for your user only and needs no administrator rights.

- Universal build: runs on Apple Silicon and Intel Macs.
- macOS: signed with Developer ID (Devidee B.V.) and notarized by Apple.
- Windows: signed with Authenticode (Initlabs B.V.).

No automatic updates yet: to update, download the new version from beebeeb.io and install it over the old one.

SHA-256: the .sha256 file attached to each download holds the expected value.
- macOS: `shasum -a 256 beebeeb-pass-macos-universal-0.2.3.dmg`
- Windows (PowerShell): `Get-FileHash .\beebeeb-pass-setup-windows-0.2.3.exe -Algorithm SHA256`
The result must equal the value in the .sha256 file.
