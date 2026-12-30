<p align="center">
  <a href="https://beebeeb.io"><img src="https://beebeeb.io/assets/beebeeb-icon.png" alt="beebeeb" width="72" height="72" /></a>
</p>
<h1 align="center">beebeeb pass</h1>
<p align="center">The password and secrets manager for beebeeb. Logins, notes, cards, SSH keys and server secrets, end-to-end encrypted.</p>
<p align="center"><strong>We can't read your vault. Not even if we wanted to.</strong> That's the point.</p>
<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0-555.svg" alt="License" /></a> &nbsp;
  <a href="SECURITY.md"><img src="https://img.shields.io/badge/security-policy-555.svg" alt="Security" /></a>
</p>
<p align="center"><a href="https://beebeeb.io">Website</a> &nbsp;·&nbsp; <a href="docs/security-model.md">Security model</a> &nbsp;·&nbsp; <a href="SECURITY.md">Report a vulnerability</a></p>
<p align="center"><sub>End-to-end encrypted, built in Europe. Operated by Initlabs B.V., Wijchen, Netherlands.</sub></p>

---

Beebeeb Pass keeps logins, notes, cards, SSH keys and server secrets, and shares them with the people who need them.
Encryption happens on your device, through [beebeeb core](https://github.com/beebeeb-io/core). Keys stay on your devices, and beebeeb can't read what you store.

This repository holds every Pass client, so they are built to match each other. The server and the shared crypto live
elsewhere: the API server is **not public**, and shared logic and crypto are in [beebeeb-io/core](https://github.com/beebeeb-io/core).

## What ships today

| Client | Version | Where |
|---|---|---|
| iOS app (`ios/`) | 1.1.2 | [App Store](https://apps.apple.com/app/id6840894007) |
| macOS and Windows app (`desktop/`) | 0.2.1 | [GitHub releases](https://github.com/beebeeb-io/releases/releases), [macOS](https://beebeeb.io/download/pass-macos), [Windows](https://beebeeb.io/download/pass-windows) |
| Browser extension (`extension/`) | 0.2.1 | [Firefox Add-ons](https://addons.mozilla.org/en-US/firefox/addon/beebeeb-pass/), [Edge Add-ons](https://microsoftedge.microsoft.com/addons/detail/hkcbdgjbhpicekpkhdagjpbjbjmneobo); Chrome is not listed yet |
| Web vault (`web/`) | 0.2.1 | [pass.beebeeb.io](https://pass.beebeeb.io) |

Downloads: [beebeeb-io/releases](https://github.com/beebeeb-io/releases/releases), Firefox Add-ons, and
[pass.beebeeb.io](https://pass.beebeeb.io).

## Layout

| Path | What it is |
|---|---|
| `crates/` | Rust: the client library (`beebeeb-pass`), wasm bindings, UniFFI bindings for Apple, import, the browser link host (`-nm`), the Windows setup, and the e2e crate |
| `desktop/` | macOS and Windows app (Rust, on the Rune UI stack) |
| `ios/` | iOS app and AutoFill extension (SwiftUI; the Xcode project is generated from `ios/project.yml`) |
| `ui/` | the vault app shared by `web/` and `extension/`: screens, styles, i18n, and the TypeScript `Pass` API over the wasm crate |
| `web/` | the web vault host: bundle, dev server, headers, e2e. See [web/README.md](web/README.md) |
| `extension/` | Chrome, Edge and Firefox extension: fill, save and generate on every site, passkeys |
| `store/` | store listings and screenshots |
| `scripts/` | build and release scripts |
| `docs/` | [security model](docs/security-model.md), [building](docs/building.md), [releasing](docs/RELEASING.md) |

```mermaid
flowchart LR
    ios["ios/"]
    desktop["desktop/"]
    web["web/ · pass.beebeeb.io"]
    extension["extension/"]
    core["beebeeb-io/core<br/>crypto, sync, shared logic"]
    server["beebeeb server<br/>API (not public)"]
    ios --> core
    desktop --> core
    web --> core
    extension --> core
    core --> server
```

## Build from source

Full commands are in [docs/building.md](docs/building.md). In short:

- **Rust crates and desktop:** `cargo build --locked --release`
- **iOS:** `scripts/build-apple.sh` on a Mac with Xcode, then `xcodegen` in `ios/`
- **Web vault:** `wasm-pack build crates/beebeeb-pass-wasm --target web`, then `bun run build` in `web/`
- **Extension:** same wasm build, then `bun run build` in `extension/`

## Tests

The unit tests of the crates, the `ui/` and `extension/` tests, and the wasm round trip run from a plain checkout.
The server is not public, so the e2e crate (`beebeeb-pass-e2e`), the web e2e and the device tests need a beebeeb
server you run yourself; they cannot be run from outside beebeeb.

## Security

How Pass protects your data, what an attacker gets and what the server sees: [docs/security-model.md](docs/security-model.md).
To report a vulnerability, read [SECURITY.md](SECURITY.md); do not open a public issue.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) and [CHANGELOG.md](CHANGELOG.md).

## License

[AGPL-3.0-or-later](LICENSE). Copyright (C) 2025-2026 Initlabs B.V.
