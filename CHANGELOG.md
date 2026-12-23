# Changelog

All notable changes to this project will be documented in this file, one entry per released client version.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).
Each client is versioned on its own: the desktop app and the extension share the workspace number, the iOS app and the web vault have their own.

## iOS 1.0.1 - 2026-12-23, App Store

### Added
- Backup of an offline vault to your own iCloud, off until you say yes. It is encrypted first and opens only with your 12 words.
- Open a backup on the iPhone, from iCloud or from a file.
- A forgotten account password: your 12 words get you back in to set a new one.
- With an account, AutoFill fills your logins without a connection too.

### Changed
- Plans and storage come from your Beebeeb account, so what you bought shows up on every device.
- New sign-in and sign-up screens.
- Importing again keeps what you added in Pass, and deleted items can be restored from Trash.

### Fixed
- With an offline vault, a login saved by AutoFill could be overwritten by the app.
- Saving a new login with AutoFill confirms it and shows it under Recently used.
- Saving a passkey in an offline vault.

## iOS 1.0.0 - 2026-12-21, App Store

### Added
- First release of the iOS app: vault, AutoFill, attachments, find duplicates, sign-up and sign-in with a two-step code, Dynamic Type.

## Extension 0.1.2 - 2026-12-17

### Changed
- New icons, matching the iOS app icon.
- Every in-page card now lives in an extension-owned frame, and the extension asks for no permission while idle.
- One search ranking in the vault: title, host and username first, then URL path, then notes.

## Desktop 0.1.3 - 2026-12-21

### Changed
- Public downloads: macOS and Windows builds are published in [beebeeb-io/releases](https://github.com/beebeeb-io/releases/releases) and at beebeeb.io/download/pass-macos and /download/pass-windows.

## Desktop 0.1.2 - 2026-12-10

### Added
- Release channels tooling; signed Windows setup and a notarized macOS app.

### Fixed
- Live sync: the socket of the web vault and the extension never connected, and a refresh on connect broke the first load.

## Extension 0.1.1 - 2026-12-10

### Fixed
- Live sync connection (same fix as desktop 0.1.2).

## Desktop 0.1.0 - 2026-12-06

### Added
- First macOS (Apple silicon) and Windows app: sign-in, unlock, vault list and item view, browser link for the extension.

## Web vault 0.1.0

### Added
- The web vault at pass.beebeeb.io, sharing its screens with the extension.

## Extension 0.1.0 - 2026-11

### Added
- First Chrome extension: sign-in, unlock, vault list, item view and copy.

## Before the public repository

The work from November 2026 up to these releases (the Rust client library, wasm and UniFFI bindings, the security model,
sharing, passkeys, import, and the first versions of each client) is summarised by the entries above, not listed per commit.
