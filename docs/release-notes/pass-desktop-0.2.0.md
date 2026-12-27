Beebeeb Pass 0.2.0 for macOS and Windows.

What's new:
- Vaults and items that others share with you are in the app. You can open them, and leave a shared vault.
- Trash: deleted items stay there for at least 30 days. You can restore them or choose Delete forever.
- You can remove a trusted contact, decline an invite to be one, and stop being one.
- An import of a Beebeeb Pass export brings the files of your items along.
- Notes can have several lines.
- A list with more items than fit in the window scrolls.
- Auto-lock counts the time your computer sleeps, and Pass keeps the auto-lock time you choose.
- When your plan has ended, you can still read, copy and export everything, and nothing on your device goes away. New items wait until you have a plan again.
- You can delete your account from the app. We email you a link. Nothing is deleted until you open it and confirm.
- Signing out first offers to show your 12 words.
- A "Forgot password" link when you sign in.
- Revoke access also takes back the single items you shared with that person from the vault.
- Importing the same file again makes no second copies.
- When Pass locks while it saves or imports, the lock screen says what may be missing.
- Windows: Pass starts on a PC without Microsoft's Visual C++ package.

Install on macOS: open the dmg, then drag "Beebeeb Pass.app" to Applications.
Install on Windows: run the setup. It installs for your user only and needs no administrator rights.

- Universal build: runs on Apple Silicon and Intel Macs.
- macOS: signed with Developer ID (Devidee B.V.) and notarized by Apple.
- Windows: signed with Authenticode (Initlabs B.V.).

No automatic updates yet: to update, download the new version from beebeeb.io and install it over the old one.

SHA-256: the .sha256 file attached to each download holds the expected value.
- macOS: `shasum -a 256 beebeeb-pass-macos-universal-0.2.0.dmg`
- Windows (PowerShell): `Get-FileHash .\beebeeb-pass-setup-windows-0.2.0.exe -Algorithm SHA256`
The result must equal the value in the .sha256 file.
