# Pass security model

What Pass keeps, where, and what each party can read. Crypto is done by Beebeeb core and the Pass crates (Rust,
compiled to wasm for the browser). Clients never implement their own.

## Keys at rest in the browser
Everything is in IndexedDB on the pass origin (db `bb-pass`, store `kv`, a fixed list of allowed keys). No
localStorage, sessionStorage or cookie. The API token is sent as a bearer header; the pass origin never sends or
receives the API cookie.

| Entry | Holds | Protected by |
|---|---|---|
| `sealed` | the master key | AES-256-GCM under a key from the account password (Argon2id, 256 MiB, t=4, p=2, random salt) |
| `session` | the session token | AES-256-GCM under a key derived from the master key, bound to the per-browser device id |
| `pin` | the master key, PIN-wrapped | key from the PIN (Argon2id) combined with a 32-byte share only the server holds |
| `passkey` | the master key, authenticator-wrapped (unlock) | WebAuthn PRF output |
| `revoke` | a random secret | lets a locked browser revoke its own session at sign-out; the server keeps only its hash |
| `snapshot` | vault list and item envelopes | ciphertext only (they are already encrypted) |

Keys and the token live in wasm memory only while unlocked. Reload, a new tab or a browser restart start locked.

### What an attacker with a copy of the browser storage gets
| Attacker has | Gets |
|---|---|
| IndexedDB copy, nothing else | ciphertext; no usable session token (it opens only with the master key) |
| plus time and hardware | an offline Argon2id search against the account password through `sealed` (256 MiB per guess) |
| the PIN record | nothing offline: the PIN key needs the server's share, released only for a correct verifier; 3 wrong tries delete the PIN server-side and revoke the session |
| the passkey record | nothing without the authenticator (the PRF output opens it; `crates/beebeeb-pass/src/passkey.rs`) |
| the PIN record plus a server database copy | the master key after at most 10^6 offline Argon2id guesses |
| a server database copy | the PIN share and a hash of the verifier, but not the local salt or blob |
| the unlocked page (XSS, malicious extension) | everything the open vault shows; this is why the CSP forbids inline script, `unsafe-eval` and untrusted DOM sinks (Trusted Types) |

## Password copy on the server
- **What is stored.** At most one row per account; an account can be without one: the master key sealed with AES-256-GCM under a key from the account
  password (Argon2id 256 MiB, t=4, p=2, random 32-byte salt, then HKDF), bound to the account id, 93 bytes
  (core `password_wrap`, `crates/beebeeb-pass/src/password_copy.rs`). The server seals the row again at rest with its
  own wrapping key. The server never sees the password or the master key.
- **Who can guess, and at what cost.** Whoever holds both a copy of the database and the server's wrapping key can
  guess the account password offline, one Argon2id run (256 MiB) per guess, and a right guess opens the vault. Before
  this copy the 12 words were also needed. A strong password is the only protection against that attacker; the
  sign-up gate (length, breach check) is the same one the password change uses.
- **When it is served.** `GET /v1/auth/password-wrap` hands out the blob only to a session from a fresh password
  sign-in (within 10 minutes); any other session learns only whether a copy exists. A stolen session alone gets
  nothing to guess against. It is written only with a password step-up (`PUT`, `X-Confirm-Token`).
- **What a client does with it.** `open_password_copy` opens it with the password just typed, then proves the key
  against the account (`prove_account_key`) before any key is installed; a copy that does not open, or opens to
  another account's key, installs nothing. `ensure_password_copy` writes one only after a step-up with that password,
  so an old local password writes nothing. `change_password` sends the new copy in the same request as the new
  password.
- **What makes it stale.** A copy is tied to the account's password counter. A reset, a recovery, or a change made
  by a client that sends no copy (the Drive apps for now) moves the counter: the server then reports `stored: false`,
  and the next new device asks for the 12 words once, until a client signed in with the password puts a new copy.

## Known limits
- **PIN is 6 digits** (10^6 values). With only the local PIN record it is safe offline, because its key needs the
  server's share and 3 wrong tries delete it. With both halves (the record and a copy of the server's database) an
  offline search over 10^6 PINs is possible, so it is not a substitute for the password against someone who can
  also reach the server.
- **Hostile server, first contact:** see Sharing. The compare is the only defence; a signed key directory is not
  built.
- **Item shares are automatic** and the share endpoint is an account oracle; see Sharing.
- **No rotation on removal, and rollback by the server:** see Sharing.

### Accepted, smaller points
- **Memory (N2, N5, N6):** plaintext items, keys and the token are not zeroized on lock, only dropped; the
  `Item`, `Field` and `Passkey` types derive `Debug` unredacted (nothing logs them today). The unlock back-off lives
  in client memory and resets on reload; it does not slow an offline attacker. One lock flag exists per wasm
  instance, so a second session object can delay noticing a revoked session.
- **PIN endpoint (N4):** it needs no login and is keyed by the device id, so someone who learns a device id can
  burn its 3 tries (the PIN is deleted and the session revoked), and 410 versus 401 shows whether the id exists.
- **CSRF (N8):** a request with neither `Origin` nor `Referer` passes (for the CLI). Pass uses no cookie.
- **Key binding (N9):** a legacy account with no stored public key can have one bound by a session that passed a
  fresh password step-up; a stolen session plus password on such an account binds an attacker key.
- **Key wraps and hashes (N10):** the server stores wrapped keys as opaque bytes, so a manager can approve an invite
  with a useless wrap (denial of service). Invite and emergency e-mail hashes are unsalted, so a database leak
  allows confirming a guessed address.
- **Local files (N11):** the desktop keybag, snapshot and PIN file are written through a unique temp file, synced,
  mode 0600 in a 0700 folder on unix, and erased by overwriting with zeros before removal. On Windows they stay
  in the per-user %APPDATA% folder and rely on its access rules. Not fixed: wiping is best effort on SSDs and
  copy-on-write file systems, which may keep old blocks, and a process that controls the app's environment
  variables can still point it at another folder or API (sign-in still needs the account record).
- **Native host (N12, N13):** the app and the host verify each other by path and, on release Windows, signature;
  same-user malware can replace both. Nothing forces the person to read the pairing code before clicking confirm,
  and one pairing at a time means a local process can hold the prompt open.
- **Encrypted export (N15):** the ZIP key uses the format's fixed, low PBKDF2 iteration count, so the password
  strength gate (enforced in the Pass crate, not in the format) is the only protection against offline guessing.
  Entry names and sizes are visible.
- **Dependencies (N16):** the server builds against a core revision five commits behind Pass's pin, with no
  difference in the share, OPAQUE, key proof or device link code; bump it with the next core-touching change.
- **Desktop hello (N17):** the Windows Hello secret assumes a deterministic RSA signature; it fails closed.

## Lock and sign-out
Lock is not sign-out. It maps to the Screen level of core's two-level lock (`flows::lock`, I/O-free) with a stricter
host: the master key, vault keys and token are dropped from memory, not just hidden.
- **Unlock** by password (opens `sealed`; wrong tries back off through core's attempt state), 6-digit PIN or
  passkey. PIN and passkey count as a platform check: they open the screen level only. PIN and passkey need the
  network; password unlock works offline and read-only from `snapshot`.
- **Server rejects the token (401):** full sign-in (password and 2FA). The sealed key stays, so the 12 words are not asked for.
- **3 wrong PINs:** the server deletes the PIN and revokes the session; the client wipes `pin` and `session` and
  shows sign-in.
- **Sign-out** revokes the session and wipes every key above except settings. A new browser needs the master key
  once, or approval from a signed-in device (QR and code).
- **Auto-lock** is a per-device preset; "never while open" means no idle timer. Lock and sign-out propagate across
  tabs over a BroadcastChannel; an unlock does not unlock other tabs.
- Core's contract is the source of truth: neither level is encryption of the data, and the vault-closed level opens
  only through a strong install. The web host implements the screen level only.

## Passkeys
Two separate features: Pass stores passkeys for other sites, and Pass can unlock with a passkey.

### Passkey items (the extension and the iPhone app as a passkey provider)
On iPhone (`ios/AutoFill/Passkeys.swift`) the passkey goes into an existing login for the site or a new one, in a vault the person
owns unless they choose a shared one. iOS checks which site may ask, and Face ID or the passcode comes before every use. The
lines below are about the extension; the record, the encryption and the Rust code are the same for both.
- **Where the key lives.** A saved passkey is a `passkey` item (`model::Passkey` in `crates/beebeeb-pass/src/model.rs`,
  `Item.passkeys`). The P-256 private key is in the record as PKCS#8 (base64), inside the item, so the vault encrypts
  it like any other item field (envelopes below). It is never written anywhere else.
  The extension saves it with `createItem` in the first vault where the user is owner or editor
  (`extension/src/passkeys-bg.ts`, `passStore`). Trashed and archived items are not offered.
- **Where the crypto runs.** Key generation, ES256, authenticatorData and the attestation are Rust
  (`crates/beebeeb-pass/src/passkey_provider.rs`, P-256 and the COSE key from core `webauthn_cred`), reached through
  `crates/beebeeb-pass-wasm/src/passkey_provider.rs`. The TypeScript (`extension/src/passkeys.ts`) only moves JSON.
- **What it signs.** ES256 (alg -7) over `authenticatorData || SHA-256(clientDataJSON)`, DER signature
  (`passkey_provider::get`). A create request that lists no ES256 gets `passkey_alg_unsupported`; the extension then
  declines and the browser's own passkeys take over.
- **Flags, counter, attestation.** UP, BE and BS are always set, AT on create; UV is set unless the page did not
  require it and the stored state is stale (`extension/src/passkeys.ts`); signCount is always 0; attestation
  is `"none"` with a fixed Beebeeb Pass AAGUID (`passkey_provider.rs`: `AAGUID`, `create`, `attestation_object`).
  The flags claim a backup-eligible, backed-up credential because the vault is unlocked by the
  user and syncs (an offline vault on iPhone does not sync; see "Passkeys" under "Local vaults"); signCount 0 means a relying party cannot detect a cloned key by counter.
- **rpId and origin.** `rp_id_allowed` (`passkey_provider.rs`): https, or http on `localhost` / `127.0.0.1`; the
  rpId is the page's host or a parent of it; never a public suffix (the `psl` crate), never an IP or an IP parent.
  `get` also refuses a record whose rpId differs from the request's (`passkey_rp_mismatch`). The origin comes from
  the browser's report for the message port (`sender.origin`, else `sender.url`), never from the page and never
  from the tab URL (`extension/src/passkeys-bg.ts`, `senderOrigin`). clientDataJSON is built by the crate from that
  origin, with `crossOrigin` false.
- **Top frame only.** The page hook is injected with `all_frames: false` (`extension/manifest.json`) and the worker
  accepts only `frameId === 0` from this extension (`extension/src/passkeys-bg.ts`). A cross-origin iframe gets the
  browser's own passkeys.
- **When it steps aside.** The page hook (`extension/src/passkeys-page.ts`) wraps `navigator.credentials.create` and
  `get` for `publicKey` requests only. A locked vault, no matching passkey, a declined prompt, an rpId mismatch or a
  missing wasm export all decline and the original browser call runs. **Conditional (autofill) mediation is not
  handled:** `mediation: "conditional"` and `"silent"` pass straight to the browser.
- **Prompts.** The worker asks the page for a `confirm` (save) or `choose` (sign in) answer before it creates or
  signs (`extension/src/passkeys-bg.ts`, `extension/src/passkeys.ts`).

### Unlock with a passkey
- **What it is.** The WebAuthn PRF output (input: core's `prf_eval_input`) seals the master key on
  this device with core `passkey_seal` (`seal_master_key` / `open_master_key`;
  `crates/beebeeb-pass/src/passkey.rs`, `seal_master`, `open_master`). The record (credential id and the 61-byte
  sealed key) is the `passkey` entry in the table above. The seal's AAD binds the credential id.
- **No server part.** The credential is local to Pass: there is no server registration and no server change. Unlike
  the PIN, there is no server share. A PIN is guessable (10^6 values), so its key needs a server-held share and a
  3-try limit. The PRF output is a 32-byte secret that exists only inside the authenticator and is released after
  user verification, so there is nothing to brute-force offline and nothing for the server to hold. The cost:
  the server cannot revoke or rate-limit a passkey unlock; removing the passkey (or sign-out) deletes the record.
- **Unlock.** `passkey_unlock` opens the record with the PRF output, opens the sealed session with the master key and
  resumes it as a platform check (screen level only, like the PIN; `lock::resume` with `Proof::Platform`). A 401 from the server ends the
  session (full sign-in); offline it resumes.
- **Enrolment and the no-PRF fallback.** The web flow is `ui/src/pass/passkey-flow.ts`: `create()` with the PRF
  extension; if the result has no PRF output and the authenticator did not say PRF is enabled, or a following `get()`
  still has none, it fails with `passkey_no_prf`. Nothing is stored, and the screens (`ui/src/app/lockscreen.ts`,
  `offerView`; `ui/src/app/settings.ts`) show no passkey offer, only the PIN suggestion. PIN and password
  stay. The enrolment options ask for user verification, a non-discoverable credential, ES256 and RS256 and set no
  `rp.id` (`passkey.rs`, `enroll_options_json`).
- **Extension.** Enrolment and unlock run in the vault tab, not the popup: a WebAuthn prompt cannot be answered from
  the popup, which shows "Open Pass" instead (`extension/src/popup.ts`). The vault tab runs the same flow
  (`extension/src/remote.ts`: `enrollPasskeyFlow`, `unlockPasskeyFlow`) and sends the PRF output to the worker as
  base64 over extension messaging, to `passkeyEnrollFinish` / `passkeyUnlockFinish` (`extension/src/broker.ts`).
- **Windows desktop** keeps Windows Hello for this.

### Not included
- **Passkey sign-in to a Beebeeb account.** The wasm `passkeySignIn` is a stub (`not_implemented`) and the button is
  hidden. Unlock needs a password sign-in on the device first.
- **Firefox extension unlock** with a passkey.
- Passkey providers on desktop. (iOS saves and fills passkeys through AutoFill since 1.0.)

## Envelopes
- **Item:** a random item key per item, wrapped by the vault key; the item JSON is AEAD-encrypted with the item key,
  with vault id and item id bound as associated data, so a ciphertext cannot be moved to another item or vault. The
  key survives edits; history revisions open with it. Older envelopes still open; the next save upgrades them.
  Unknown fields are kept and written back.
- **Vault metadata** (name, icon, colour) is encrypted too.
- **Attachments:** 4 MiB chunks encrypted with a per-attachment key stored in the item.
- Titles, tags, favourites, trash and archive state are inside the encrypted item.

## Sharing
Sharing a vault or one item wraps the vault key (or item key) to the recipient's public key with core's member-key
seal. The recipient opens it once and re-wraps it under their own root. Roles are owner, manager, editor, viewer.
Both sides see a safety number of the two public keys to compare out of band.

- **Compare is required at first contact.** Approving a vault invite, the first item share to a person, and
  confirming an emergency grantee each need the safety-number compare. The key is then pinned (trust on first
  use), keyed by the e-mail the user typed, so a swapped account id is caught too. Only a key change asks again.
  Without the compare, a server that lies once about a public key or account id could receive what you share;
  this is the zero-knowledge promise's limit against a hostile server, not against one that only stores data.
- **Item shares are automatic.** After first contact an item share to a pinned person needs no accept step from
  them. The receiver sees the sender and an "Unverified" mark until they compare. This is a known limitation.
- **Account oracle (known).** The item-share endpoint returns a recipient id only for an existing account, so it
  can be used to learn whether an address has an account. Vault invites are blind; item shares are not. Accepted
  until item shares get an accept step. The endpoint mails the address on each call, capped per user per day.
- **Revoking is not rotation.** Revoking removes the member's access to new data. A key the member already held
  cannot be un-seen, and the item key and vault key are not rotated on removal; rotate secrets you shared. On an
  item share the viewer role is enforced by the server only (the copy uses the same item key as the vault item).
- **The server can roll back.** The associated data holds ids, not a revision, so the server can serve an older
  ciphertext of an item. Edits are not protected against rollback.

## Send links
A random 32-byte link key encrypts a snapshot of the item (no attachments). The link is
`https://pass.beebeeb.io/s/<id>#<key>`: the key sits after `#` and never reaches the server. Links expire (1 hour to
30 days), can limit opens, and can need a password (checked server-side with Argon2 and lockout). The viewer is the
same bundle and needs no sign-in. Revoking deletes the ciphertext. Expired links are purged only when a new link is created, so expired ciphertext
can stay in the database for a long time. The Send password reaches the server in plaintext on create and on open and is
hashed there; do not reuse a password for a link. The viewer renders text only.

Delivery limit: the web bundle is served on every load, so whoever controls the Pass web host can ship code that
reads keys. The strict CSP narrows this to the host itself; it does not remove it.

## Export
- **Encrypted file:** a ZIP with AES-256 entries (readable by 7-Zip), password chosen by the user, containing all
  chosen vaults and attachments. Pass can re-import it.
- **CSV:** unencrypted, one row per item, after a password step-up. It is plaintext on disk; the user is warned.
  The step-up is a speed bump for the person at the keyboard, not a barrier: the unlocked session already holds
  every item in plaintext, the token is only checked for non-empty on this device, and the encrypted export takes a
  file password with no step-up.

## Emergency access
The grantee receives the account's Pass root wrapped to their public key. The server releases it only after the
wait period passes without the grantor declining, or when the grantor approves.

- The grantor confirms the grantee with the safety-number compare (required; there is no second contact before the
  root is sealed).
- The wait starts when the request mail to the grantor is accepted for delivery, not when it is read.
  Reminder mails go out halfway through the wait, and 1 day before release only for waits of 3 days or more.
- A deny after release does not take back what the grantee read, and the Pass root cannot be rotated without
  changing the master key.

## What the server sees
- **Sees:** account email, device and session metadata (client name, times, IP as in the activity log), vault and
  item ids, ciphertext sizes and timing, sharing relations and roles, attachment sizes (counted in quota), Send
  link expiry and open counts, and the first five hex characters of a password hash when you check a password for
  breaches (k-anonymity against our own range endpoint, never a third party).
- **Cannot read:** item contents, titles, tags, vault names, attachments, the master key (the 12 words),
  passwords, the Send link key, or the local PIN salt and blob.
- **Travel mode:** vaults not marked safe vanish from the list and item routes while it is on; this is access
  control on top of encryption, not a replacement for it. Other devices drop hidden vaults only the next time they
  connect; a device that has not synced still opens them offline. The computer and the iPhone show the copy kept on
  the device first at an unlock, also with a line, and drop the hidden vaults as soon as the server has answered.
  While it is on, or when that cannot be learned, no app makes or writes the Beebeeb Pass entry in an account
  (`travel::refuse_travelling`): the account's own entry may be in a hidden vault, and a second one would show the words. "Turn on
  sync" of a vault that holds an entry stops before anything is written (`travel_mode_on`); an import leaves the entry out.

## Desktop and browser pairing
The Pass desktop app and the browser extension (Chrome, Edge, Windows) can unlock, lock and sign out together
over a local channel: extension <-> native-messaging host <-> app (named pipe). The host only relays frames. All
crypto is `beebeeb_pass::pair`; the TypeScript code only moves bytes.

**Pairing** needs the app unlocked and the extension signed in to the same account (an account tag,
`SHA-256(domain || lowercase(email))`, is compared; another account is refused). Both sides make an X25519 key.
The extension first sends a commitment `SHA-256(ext_pub || salt)`, the app answers with its key, and only then
does the extension reveal; the commitment stops a man in the middle from grinding 6-digit codes. The code, the
pair key and the confirmation MACs come from HKDF over ext_pub, app_pub, salt, pair id and account tag. The user
confirms the same 6 digits on both screens; each side then verifies the peer's MAC, and a pair record exists only
after that. Two minute timeout.

**What crosses.** Pairing messages (public keys, salt, commitment, MACs) in the clear: none of them is secret.
After pairing, every connection derives two keys, one per direction, from the pair key and fresh nonces from both
ends, and sends AES-256-GCM frames with `pair id || seq` as associated data; `seq` starts at 1 and must be exactly
the last plus one, otherwise the connection closes. A replayed, reordered, truncated, tampered or reflected frame
fails. On unlock the app sends the master key and the session token inside such a frame; the extension resumes
with them. The password never crosses. Lock and sign-out are authenticated events; a received one is applied and
never echoed back.

**Stored where.** App: the pair record (`pair_id`, account tag, pair key) in `browser-pairs.json`, key DPAPI
(user scope) protected. Extension: the record in `chrome.storage.local` (`desktop_pair`), unsealed, because there
is nothing to seal it under while locked. Sign-out on either side drops the record on both. Uninstall deletes
`browser-pairs.json` and keeps the sealed keybag. A debug print of a record, handoff or unlock message is redacted.

**Threat model.** Malware running as the same OS user is out of scope (as for other password managers' browser
links): it can read the extension's storage and talk to the app's pipe. In scope: other local users (pipe DACL is
the current user only), another program impersonating the host or the app (path and, in release, Authenticode
publisher check), a man in the middle during pairing (commit/reveal and the on-screen code), and replay or
tampering on the channel. A sign-out on one side signs the other side out too when both are
running and connected: that side drops the pair record and the handoff and erases its own sealed keybag, PIN and offline
copy. When the other side is closed only the pairing ends, and it stays signed in. A session token revoked
from the devices page stays revoked for the extension.

### macOS: Touch ID unlock over the release link
The macOS release build turns the `unix-link` feature on (`scripts/macos/release-macos.sh`; debug builds always have it,
the Linux build keeps it off until its peer check exists). The app and the `beebeeb-pass-nm` host, both in
`Beebeeb Pass.app` and signed with the same Team ID, meet on a unix socket in the app group container
(`~/Library/Group Containers/<TEAM_ID>.io.beebeeb.pass/pass.sock`, folder 0700). The extension asks the desktop to
unlock; the desktop shows the Touch ID sheet (or the Mac password) and, when it passes, sends the master key and session
over the paired, encrypted channel. The extension stores nothing biometric.

Costs, stated plainly:
- The extension is as safe as the pairing: whoever can drive the paired channel while the desktop is unlocked gets the
  vault. The pair key is sealed in the Keychain; the host is checked by Team ID.
- "Or the Mac password": anyone who knows the Mac login password can unlock the vault on that Mac, and the Keychain item
  survives a fingerprint change. Weaker than Touch ID only, the same as the macOS Keychain.
- Malware running as the same user is out of scope here too (it can read the extension's storage).
- The PIN (no desktop app) stays core's: 6 digits, a server share deleted at the 3rd wrong try; someone holding both the
  device storage and the server database could try all 10^6 PINs offline. No PIN, key or share in clear leaves the device.

## Local vaults

A local vault is a Pass vault with no account: the files stay on the device and the app makes no request for it.
Each claim below names the function that does it (`crates/beebeeb-pass/src` unless a path is given).

### Keys

- The hierarchy is the master key (12 words), then `pass_root`, then vault keys. `LocalRoot::create` (`local.rs`) makes
  the 12 words of the master key and the key derived from them with core's `generate_recovery_phrase`; `LocalRoot::from_master` derives
  `pass_root` with core's `derive_product_key(master, Product::Pass)`; `envelope::wrap_vault_key` wraps each
  vault key under `pass_root`, bound to the vault id. The vault key is what seals items.
- Three seals open the master key. All are in `root.json` (`LocalRootFile`):
  - Password: `LocalRoot::open_password`. The secret is core's `derive_master_key(password, salt)`
    (`password_secret`): Argon2id, 256 MiB, 4 iterations, 2 lanes, with a random 16-byte salt per password
    (`random_salt`, renewed by `set_password`). The master key is sealed with core's `seal_master_key`, bound to
    the store id and the credential name `password`.
  - Platform secret (Windows Hello, Face ID, Touch ID): `LocalRoot::add_secret` seals the same master key under a
    32-byte secret the OS gives after the person's face, finger or PIN; opened by `LocalRoot::open_secret`.
    The name `password` is reserved (`add_secret` refuses it). Desktop adds it in `desktop/src/flow/local.rs`
    (`create`, credential `platform-unlock`); the app side is `local_add_secret` / `local_open_secret` in
    `crates/beebeeb-pass-uniffi/src/local.rs`.
  - Phrase seal: `LocalRoot::open_phrase`. `create` also stores the phrase text sealed with
    `seal_raw_with_aad` under a key from `phrase_key`: `derive_file_subkey(master, "beebeeb/pass/local-phrase/v1")`,
    with the store id as AAD. The master key is rebuilt from the typed words (`auth::master_from_phrase`) and
    accepted only if it opens this seal. `LocalRoot::phrase` reads the phrase back once the vault is open, so
    the words can be shown again.
- The phrase is the account phrase. A local vault's phrase can become the account's: web "I already have a
  master key" calls core's `SignupFlow::adopt_phrase` (`beebeeb-core/src/signup_flow.rs`). Then local master,
  `pass_root` and vault keys equal the account's, which is what `UpgradePlan.same_root` reports.

### Someone with a copy of the files

- They hold `root.json`, `store.json` and `att/**` (`FsBackend`, `desktop/src/local.rs`). All of it is ciphertext
  (`store.rs`: "Only ciphertext is ever stored"); no key and no plaintext is in a file. The files are mode 0600
  on unix (`write_atomic`, `desktop/src/keybag.rs`).
- They can guess the password offline, as fast as their hardware allows. No server sits in the way, so there is
  no rate limit and no lockout: the only cost is one Argon2id run (256 MiB) per guess against `open_password`.
  They can also try guessing phrases, but 12 random words are not guessable.
- The platform secret does not help them: it is not in the files and is released only by the OS on this device.
- The strength gate is the only protection against a weak password. `LocalRoot::password_check` runs core's
  `evaluate_password` and `check_password` refuses a password below the minimum in `create` and `set_password`
  (error `PassError::Limit`); the uniffi call `local_password_check` gives the app the same answer. The gate
  is a minimum, not a guarantee: a password that passes can still be a bad one. There is no breach check offline.
- Because the phrase is stored sealed under the master key, anyone who opens the vault with the password can
  read the phrase (`LocalRoot::phrase`). The phrase is not a second secret against someone who has the password.

### Upgrade to an account

- `link::prove_key` runs first (`desktop/src/flow/upgrade.rs` `prove`): the session answers the server's key
  challenge with the key the person gives (the local master, or the account phrase's). A wrong key is refused as
  `wrong_key` (`Fail::WrongKey`) and nothing has been uploaded yet.
- `upgrade::run` re-wraps only vault keys, and only when the roots differ (`run_separate`: `wrap_vault_key`
  under the account root; with `same_root` the wrapped key is copied as is).
  - Separate: items and attachment frames are copied byte for byte (the row ciphertext and `copy_frames`);
    `upgrade::verify` compares a SHA-256 of every item ciphertext and every frame.
  - Merge: items go into one existing account vault, so `run_merge` opens each item and re-seals it under that
    vault's key (`put_resealed` for attachments, with new ids). Duplicates follow `DuplicateRule` (`dup_key`).
    `verify` compares the opened items.
  - Item history is dropped in both modes. `upgrade::plan` counts it in `PlanVault.history_dropped` so the
    screen can say so first.
- The journal is `local/upgrade.json` (`Journal`, saved through `flow::upgrade::save_journal` after each step;
  ids only, no keys or plaintext). `run` skips steps already in `journal.done`, so a stop resumes without
  duplicates and a journal of another target or rule is refused. `flow::upgrade::pending` finds an unfinished one.
- Local files are wiped only after verify. `flow::upgrade::finalize` needs `journal.verified`, writes the keybag
  (`Keybag::create`), switches the session (`switch_to_account`), saves the snapshot, and only then calls
  `erase_local`, which overwrites every file with zeros and removes it (best effort on SSDs and copy-on-write
  file systems). A failed run leaves the local files and session as they were.

### Downgrade to local

- `flow::downgrade::run` calls `LocalRoot::create`: a new phrase and a new root, not the account's. The account
  key never moves.
- `downgrade::plan` lists owned vaults and puts shared ones in `skipped_shared`; `downgrade::run` refuses a vault
  the person does not own (`Role::Owner` check) and copies only the vaults passed in `vaults`. The vault key is
  wrapped under the new `pass_root` and items and frames are copied byte for byte; nothing is written to the account.
  Every envelope and frame is read back and compared; on any mismatch `erase_local` removes the copy.
- Only then `flow::downgrade::delete_vaults` removes the chosen vaults from the account (a vault already gone is
  not an error, so a retry finishes), and `save_root` writes `root.json`. The app signs out after verify and
  `reopen` waits for the account session to end before opening the local vault.

### Backups

- `backup::backup_write` makes one ZIP (stored, not compressed): `manifest.json`, `root.json`, `store.json`,
  `att/**`. Everything in it is already ciphertext; `LocalRootFile::without_device_secrets` keeps only the password
  seal (and the phrase seal), so the platform seal is stripped. A backup opens with the password or the phrase and
  not with Face ID or Windows Hello on another device (`flow::backup::restore` opens it with a `Secret`).
- `backup::backup_restore` checks every entry name (`name_ok`) and size (`MAX_ENTRY`, `MAX_TOTAL`, `MAX_ENTRIES`) before
  it writes anything, and refuses a non-empty destination.
- A backup file is as strong as the password in it: it has the same offline-guessing exposure as the live files.

### Passkeys

- `passkey_provider` sets the flags in `flags(user_verified, backed_up)`: UP and BE (backup eligible) always,
  BS (backed up) only when `backed_up` is true, UV only when the user was verified. Creation adds AT.
- Account mode: the extension passes `backed_up = true` (`extension/src/passkeys-bg.ts`), so BE and BS are set:
  the credential syncs, and the relying party may treat it as a multi-device one.
- Local mode: the iPhone app also passes `true`. Apple requires BE and BS from every passkey provider and iOS 27 refuses
  the passkey otherwise. A site therefore cannot see that a passkey is in a vault on one iPhone only; such a vault may have no
  backup.

### No requests in local mode

- Local sessions run on `LocalTransport` (`store.rs`), not on HTTP. The test is po-26's
  `an_offline_journey_makes_no_request_and_writes_no_plaintext` (`desktop/src/app/local_tests.rs`): it creates a
  vault, imports 20 items, edits one, attaches 1 MiB, restores a revision, exports CSV, locks and unlocks (with the
  lock-time backup) and searches, with the API root set to a closed port, then scans the data folder for the
  phrase and for plaintext. Local export needs no step-up and makes no request (`flow::export`).
  The uniffi test host `NoNet` (`crates/beebeeb-pass-uniffi/src/local.rs`) panics on any call in local mode.

### Not covered

- Deleting the app, or its data folder, deletes the vault. Nothing is kept anywhere else. Only a backup the
  person made and kept elsewhere brings it back.
- A lost password and a lost phrase lose the vault. There is no server copy, no support reset and no recovery
  path besides the master key: the phrase seal and the password seal are the only ways in, and a backup does not change that.
- Malware running as the person on an unlocked device, and a key logger, are out of scope, as for account vaults.
