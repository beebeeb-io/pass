# Fidelity capture

Screenshots of every screen and state of the Pass web app, to compare against the design frames
(`board/briefs/pass-board/INDEX.md`). Headless Chromium against the local stack; no Rust build.

| File | What it is |
| --- | --- |
| `screens.ts` | The inventory: one entry per state, with id, screen, group, PM frame (where known) and the Playwright steps that reach it. |
| `capture.ts` | Walks the inventory and writes the PNGs and `manifest.json`. |
| `lib.ts` | Types, viewports, themes, seed loader (`--base`), session opener, small selectors. |
| `serve.ts` | Builds this worktree's web into `dist-<port>` and serves it (localhost, ports 5180-5189). |
| `assert.ts` | Reaches one state and evaluates JS checks in the page. |
| `env.ts` | Points the e2e helpers at the local Mailpit. Must stay the first import of `capture.ts`. |

## Run

The local stack must be up (web on :5175, API on :3001, Mailpit on :8026) and seeded; the harness reads
the accounts from `~/.local/state/pass-local/seed.json` (`PASS_LOCAL_DIR` overrides the folder) and refuses
any base URL that is not localhost.

```sh
cd web
bun run fidelity/capture.ts                      # full run, about 12 minutes; wipes out/current first
bun run fidelity/capture.ts --list               # the inventory, no browser
bun run fidelity/capture.ts --only '^travel-'    # re-capture some states; the rest of out/current is kept
bun run fidelity/capture.ts --out /tmp/shots     # another folder
bun run fidelity/capture.ts --headed             # watch it
bun run fidelity/capture.ts --base http://localhost:5180   # another web origin than seed.json's (localhost only)
```

## Builder loop (own worktree)

```sh
bash web/scripts/worktree-setup.sh                                   # once: wasm pkg link + node_modules
cd web && bun run fidelity/serve.ts --port auto                      # prints P=<port>, keeps running; builds into dist-<port>; rerun after a change
bun run fidelity/capture.ts --base http://localhost:$P --out fidelity/out/t --only '^<state id>$'
bun run fidelity/assert.ts --base http://localhost:$P --state <id> [--width 390] [--theme dark] --check 'getComputedStyle(document.body).fontSize==="14px"'
```
`assert.ts` prints `ok` or `FAIL: <value>` per `--check` (a JS expression that must be `true`), exit 1 on any fail. Ports 5180-5189 are
allowed by the API (`PASS_ORIGINS`); the API needs one restart after that list or `REDIS_URL` changed: `web/scripts/pass-local.sh restart-api`.
Remove `web/dist-<port>/` when done (not git-ignored).

## Output

`out/current/<id>-<theme>-<width>.png`, theme `light` or `dark`, width `1440` (1440x900) or `390` (390x844).
A state is reached once and shot four times (two viewports, two themes); a few states are mobile only.
`out/` is git-ignored.

`out/current/manifest.json`:

- `counts`: screens, states, PNGs written, states ok and unreachable.
- `states[]`: `id`, `group`, `screen`, `state`, `session`, `frame`, `status` (`ok` or `unreachable`), `reason`
  when unreachable, and `shots[]` (`theme`, `width`, `viewport`, `file`).

A state that cannot be reached is recorded as `unreachable` with the reason, and the page as it was at that
moment is saved as `_failed-<id>.png`. The run goes on.

## Sessions

- `anon`: a fresh browser per state (welcome, sign-in and its errors, two-factor, recovery).
- `signup`: one new throwaway account walked through sign-up step by step, then its empty vault.
- `a`: signed in as seed account A (three vaults, every item type, trash, history, attachment, shares).
  Between states the harness goes back online, drops stub routes, unlocks and closes dialogs.
- `c-stub`: seed account C with `**/api/v1/pass/**` answered 403, for the not-enabled screen.

Errors the local server cannot produce on demand (rate limit, locked or deleted account, two-factor, breached
password) are answered by a route stub; the state text in `screens.ts` says so.

## Adding a state

Add one `add({...})` (or `a({...})` for account A) in `screens.ts`. Use `t('key')` from the app's own i18n
catalog for selectors so a copy change does not break the step. `chain: true` continues from the previous
state without a reset. States must leave the seed data of account A as they found it: no item is saved, deleted or imported.
What a run does change: it sets a PIN and enrols a virtual passkey in its own browser profile (gone when
the run ends), and it turns travel mode on and off again on the account (`travel-on` to `travel-restore`).
A run that dies between those two leaves account A in travel mode; `--only '^travel-'` puts it right.

## Known limits

- Unreachable on the web app today: `signup-password-weak` (no strength rule at that step locally),
  `settings-desktop` (desktop app only), `list-skeleton` (the list loads from local state faster than a shot).
- Not pixel-stable between runs: one-time codes and their countdown, generated passwords and passphrases,
  the sign-up account's email and phrase, relative dates.
- A state is reached at 1440 and then resized. A menu or dialog that closes on resize is missing from the 390
  shot, which then shows the screen under it (seen on `item-move` and `item-trash-confirm`).
- `ok` means the reach step did not throw. `md5sum out/current/*.png | sort | uniq -w32 -D` lists shots that
  are identical, which is how a step that changed nothing shows up.
- Animations, transitions and the caret are switched off by injected CSS.

## Frame map and compare pages (00c)

| File | What it is |
| --- | --- |
| `frames.ts` | State id -> macOS frame ids (`PM-*` in `board/briefs/pass-board/`). A state without a frame carries the nearest frame and a reason. |
| `compare.ts` | Reads `out/current/manifest.json` plus `frames.ts`; writes `out/compare/<id>.html` per state, `out/compare/index.html` and `UNDRAWN.md`. |
| `UNDRAWN.md` | Generated list of states with no frame, each with the nearest one. |

```sh
cd web
bun run fidelity/compare.ts                 # needs out/current from capture.ts; exits 1 if a state has no map entry or a frame PNG is missing
bun run fidelity/compare.ts --frames DIR    # another folder of frame PNGs (default: the workspace board/briefs/pass-board)
open fidelity/out/compare/index.html
```

Each page shows current 1440x900 next to the PM frame (light and dark, both columns scaled to the same width), then
the 390x844 shot next to the iOS twin (`PI-*`, same suffix) when one exists, and a notes box (kept in the browser).
Currently 167 states: 96 mapped, 71 undrawn. Add a state to `screens.ts` and it fails the run until `frames.ts` has an entry.

## Extension capture (`fidelity/ext/`)

The same idea for the browser extension: the unpacked dev build of `extension/` (built against the local API, `BB_E2E=1`) in
Chromium with a persistent profile, signed in as seed account A, light and dark.

```sh
cd web
bun run fidelity/ext/capture.ts                  # full run, about 7 minutes: builds extension/dist, wipes out/ext first
bun run fidelity/ext/capture.ts --list           # the inventory, no browser
bun run fidelity/ext/capture.ts --only '^popup-locked'   # some states; the rest of out/ext and its manifest are kept
bun run fidelity/ext/capture.ts --no-build       # reuse extension/dist
bun run fidelity/ext/compare.ts                  # out/ext-compare/<id>.html + index.html, and ext/UNDRAWN.md
```
Output: `out/ext/<state>-<theme>.png` and `out/ext/manifest.json` (`counts`, `states[]` with `status`, `reason`, `stubbed`, `shots[]`).
Fixture login pages are served on the first free port of 5181-5189; a route also answers `mail.example.com` (matches a seed login) and
`fresh.example.com` (matches nothing) so the extension sees real hosts. Nothing is saved: the prompts are shot, never accepted.

| Surface | Size | States |
| --- | --- | --- |
| Popup (`popup-*`) | 360x560 | sign-in (empty, typed, wrong), two-step, not enabled, recovery phrase, list (all, for this site, small vault, search, no result, type chip, empty, no vault, load error, health badge), item (hidden, revealed, one-time code, copy toast), generator (password, passphrase), new item, edit, new login, locked (password, wrong, PIN, wrong PIN, passkey, session ended) |
| Inline menu (`inline-*`) | 960x600 on the fixture | closed, open with matches, search with no result, no match, sign-up generate, locked |
| Prompts (`prompt-*`) | 960x600 | save (new login on a new site), update (known login, new password) |
| Verify window (`verify-*`) | 480x600 | waiting, password form, wrong password |
| Vault tab (`vault-*`) | 1280x800 | welcome, sign-in, linked card, list, item, settings (auto-lock, autofill), lock screen |

`frames.ts` maps each state to the nearest board frame. The board draws no extension frame (only the `.kit-p-ext` size rules), so every
popup, inline, prompt and verify state is "undrawn" with the nearest macOS frame; the vault tab maps like the web app. `popup-settings`
is recorded `unreachable`: the popup has no settings screen.

Stubs: a state marked `stubbed` in the manifest has a page answer one message to the service worker itself (never a server call):
the PIN states (the worker has no PIN tools, so a PIN cannot be set in the extension today), not-enabled, second factor, wrong password,
empty and error lists, session ended, the health badge, the verify window's port, and the active tab of "For this site". Every popup
answers the health report itself (the real one asks the breach service, which rate limits repeated runs).
