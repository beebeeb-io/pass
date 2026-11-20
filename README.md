# Beebeeb Pass

Beebeeb Pass is the password and secrets manager: logins, notes, cards, SSH keys and server secrets, shared with the people who need them, and released to a CLI or an agent only after you approve it on your phone. It is end-to-end encrypted: keys stay on your devices, and Beebeeb can't read what you store. Made in Europe by Initlabs B.V.

This repository holds **every Pass client in one place** for now, so the clients are designed and built to match each other. The server side extends the existing Beebeeb server, and shared logic and crypto extend Beebeeb core; neither lives here.

**Status:** design stage. No client code yet. Design boards cover every screen and state on every platform, plus a feature-parity matrix.

## Layout

| Directory | Platform | What it does |
|---|---|---|
| `mobile/` | iOS and Android | the vault, AutoFill, push approval of agent requests |
| `desktop/` | macOS and Windows | the vault and approvals at the desk |
| `ui/` | shared by `web/` and `extension/` | the vault app (screens, styles, i18n) and the TypeScript `Pass` API over the wasm crates; no chrome or web-only calls |
| `web/` | pass.beebeeb.io | the web vault host: bundle, dev server, headers, e2e. See [web/README.md](web/README.md) |
| `extension/` | Chrome and other Chromium browsers | fill, save and generate on every site; saves and signs in with passkeys; unlock with a passkey in the vault tab (see [docs/security-model.md](docs/security-model.md#passkeys)) |

The directories appear as each client starts. The stack for each client is decided in its spec before any code (contract first), and reuses what the Drive clients already ship wherever it fits.

```mermaid
flowchart LR
    mobile["mobile/ · iOS and Android"]
    desktop["desktop/ · macOS and Windows"]
    web["web/ · pass.beebeeb.io"]
    extension["extension/ · Chrome and other Chromium browsers"]
    core["beebeeb-io/core<br/>crypto, sync, shared logic"]
    server["beebeeb-io/server<br/>API"]
    mobile --> core
    desktop --> core
    web --> core
    extension --> core
    core --> server
```

Security design (what is stored, what an attacker gets, what the server sees): [docs/security-model.md](docs/security-model.md).

## Local e2e

The sync client and the extension's wasm are tested against a real server on localhost. Never against production. No
Docker needed; no secret goes in a file or a commit.

1. **Server.** Build the server repo's `pass/integ` branch (`cargo build -p beebeeb-api --bin beebeeb-api`) and a
   Postgres database for it (any local Postgres; the server migrates it on boot). Generate a throwaway OPAQUE setup with
   `./target/debug/beebeeb-api --generate-opaque-setup` and export it as `OPAQUE_SERVER_SETUP`.
2. **Start it** with these set (and nothing pointing at a real blob store or mail relay):
   - `DATABASE_URL=<your local database>`, `BB_PORT=3001`, `BLOB_STORE=local`, `BLOB_STORE_PATH=<a temp dir>`
   - `BB_SIGNUP_IN_APPS=1` (the e2e sign-up helper is not the web client; without this it gets `403 signup_web_only`)
   - `BB_REQUIRE_PILOT_KEY=0` (no pilot key on a local server)
   - `BB_PASS_FOR_ALL=1` (every local account has Pass; without it the Pass routes answer 403 `pass_not_enabled` and
     every e2e stops at the "Pass isn't enabled" screen)
   - `EXTENSION_ORIGINS=chrome-extension://<id>`, the id of the built extension (the manifest `key` pins it), so the
     server's CSRF check accepts the extension's origin.
3. **Run the e2e tests** (ignored by default; localhost only, they refuse any other host):
   `cargo test -p beebeeb-pass-e2e --locked -- --ignored --test-threads=1`. Expect 3 passed.
   `BB_E2E_API` overrides `http://localhost:3001`.
4. **Wasm round trip** (no server): `wasm-pack build crates/beebeeb-pass-wasm --target nodejs --out-dir pkg-node && node crates/beebeeb-pass-wasm/tests/roundtrip.mjs`
   prints `ok`.
5. **Extension check:** `wasm-pack build crates/beebeeb-pass-wasm --target web`, then in `extension/`:
   `bun install && bunx tsc --noEmit && bun test && bun run build` (`BB_DEV=1 BB_API_URL=http://localhost:3001/api bun run build`
   for a build that talks to the local server). `~/.cargo/bin` must be first on `PATH` for `wasm-pack`.

## Rules that apply here
- Encryption happens on the device, through Beebeeb core. No client implements its own crypto.
- No US systems in the data path.
- Product copy says "Europe" or "the EU", and never names a hosting provider. A location that isn't live is never shown as live.
- Every feature exists on every platform where it can, and matches across them. The design boards' parity matrix is the checklist.

This repository is private.
