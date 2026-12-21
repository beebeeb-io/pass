# Building from source

Each client builds on its own. The Rust crates are shared; the server is not public, so builds here produce clients you
can run but not sign in with unless you point them at a beebeeb server you run yourself.

All commands run from the repository root unless a `cd` says otherwise. Use `--locked` so the lock file is respected.

## Rust crates

```sh
cargo build --locked --release
cargo test --workspace --locked
```

The tests that need a server (`beebeeb-pass-e2e`) are `#[ignore]`d and refuse any host but localhost.

## Wasm package (web vault and extension)

```sh
wasm-pack build crates/beebeeb-pass-wasm --target web
```

This writes the gitignored `crates/beebeeb-pass-wasm/pkg/`. Round-trip check, no server needed:

```sh
wasm-pack build crates/beebeeb-pass-wasm --target nodejs --out-dir pkg-node && node crates/beebeeb-pass-wasm/tests/roundtrip.mjs
```

## Web vault

```sh
cd web && bun install
bun run build      # BB_API_URL=<api url> to point at your own server
bun run dev        # local dev server
bun run typecheck
```

See [web/README.md](../web/README.md) for the local setup.

## Browser extension

```sh
cd extension && bun install
bun run build           # Chromium (Chrome, Edge)
bun run build:firefox   # Firefox
bun run typecheck
bun test
```

Store packages are `bun run package:store`, `package:edge` and `package:firefox`; see [RELEASING.md](RELEASING.md).

## iOS

On a Mac with Xcode and `xcodegen`:

```sh
scripts/build-apple.sh        # XCFramework and Swift bindings into target/apple/
cd ios && xcodegen            # writes BeebeebPass.xcodeproj from project.yml
```

Then open the project in Xcode. Day-to-day simulator scripts are `scripts/ios-*.sh`; see [ios/README.md](../ios/README.md).

## macOS

```sh
scripts/macos/bundle-app.sh        # builds and signs "Beebeeb Pass.app" into target/macos/
```

Without a signing identity the app is ad-hoc signed, for local use only. `scripts/mac-run.sh` builds and runs it.

## Windows

In PowerShell on Windows:

```powershell
cargo build --locked --release -p beebeeb-pass-desktop
desktop/scripts/package.ps1      # per-user setup into target\package\
```

Release packaging with signing is in [RELEASING.md](RELEASING.md).
