# Pass web vault (pass.beebeeb.io)

The browser host for the shared vault app in `../ui/`. All crypto and sync live in the Rust crates, compiled to wasm
(`../crates/beebeeb-pass-wasm`); `web/` only provides the page, the IndexedDB store (`src/store.ts`), the lock and
cross-tab logic (`src/lock.ts`), the build and the security headers (`nginx.conf`). Design and threat model:
[../docs/security-model.md](../docs/security-model.md).

## Local development
Everything runs on localhost. Never point it at production. No secret goes in a file or a commit.

1. **Build the wasm package** (once, and after any crate change; `~/.cargo/bin` first on `PATH`):
   `wasm-pack build crates/beebeeb-pass-wasm --target web` from the repo root. It writes the gitignored
   `crates/beebeeb-pass-wasm/pkg/`, which `web/src/wasm.ts` imports.
2. **Local API.** Run the Beebeeb server from its `pass-web/integ` branch (the root [README](../README.md#local-e2e)
   covers building it and the throwaway OPAQUE setup). Besides the variables listed there, a web-vault run needs:
   - `PASS_ORIGINS=http://localhost:5175`: the pass origin gets CORS and passes CSRF on the Pass, sign-in and device
     paths only.
   - `BB_DEVICE_LINK=1`: sign in on a new browser with a QR or code from a signed-in device.
   - `BB_SIGNUP_IN_APPS=1`, `BB_REQUIRE_PILOT_KEY=0`, `BB_RATE_LIMIT_DISABLED=1`: sign-up from a non-Drive client,
     no pilot key, no rate limits on a local box.
   - `BB_PASS_FOR_ALL=1`: every local account has Pass. Without it the Pass routes answer 403 `pass_not_enabled` and the
     e2e stops at the not-enabled screen (`e2e/entitlement.e2e.ts` stubs that 403 on purpose).
   - `BEEBEEB_PWNED_CORPUS_PATH=<small test corpus>`: the breached-password range endpoint answers from a local
     corpus file; use the small one from the server's test data, not a full download.
3. **Build and serve the vault:**
   ```
   cd web && bun install
   BB_API_URL=http://localhost:3001/api bun run build
   bun run dev        # http://localhost:5175
   ```
   `BB_API_URL` defaults to `https://api.beebeeb.io/api` and is read only in `src/env.ts`. The dev server and
   `csp-check` put the origin of `BB_API_URL` into `connect-src` in place of the production API.

## Checks
From `web/` (the repo-wide wave check also runs `ui/` and `extension/`):
- `bunx tsc --noEmit` and `bun test`: typecheck and unit tests.
- `bun run build`: bundle into `dist/` (`index.html` with no inline script or style, hashed `assets/`, fonts).
- `bun run csp-check`: builds, then checks the page and bundle against the CSP in `nginx.conf` (no inline script or
  style, no unsafe-eval, Trusted Types only through the `bb-pass-icons` policy).
- Repo root, no browser storage or chrome APIs in app code:
  `! (grep -rnE 'crypto\.subtle|localStorage|sessionStorage|document\.cookie|chrome\.' ui/src web/src | grep -vE ':[0-9]+:\s*(//|/?\*)')`

## End-to-end (Playwright)
Needs the local API from step 2 and the built vault. From `web/`: `bunx playwright test`. Specs live in `e2e/`
(config: `playwright.config.ts`). They talk to localhost only; install the browser once with
`bunx playwright install chromium`.

## Deploy
Production is not deployed from this repo. Build, image and rollout follow the workspace runbook
`docs/runbook/pass-web.md` (in the Beebeeb workspace, outside this repository) and happen only on Guus's go.
