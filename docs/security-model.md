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
- **Server rejects the token (401):** full sign-in (password and 2FA). The sealed key stays, so no recovery phrase.
- **3 wrong PINs:** the server deletes the PIN and revokes the session; the client wipes `pin` and `session` and
  shows sign-in.
- **Sign-out** revokes the session and wipes every key above except settings. A new browser needs the recovery
  phrase once, or approval from a signed-in device (QR and code).
- **Auto-lock** is a per-device preset; "never while open" means no idle timer. Lock and sign-out propagate across
  tabs over a BroadcastChannel; an unlock does not unlock other tabs.
- Core's contract is the source of truth: neither level is encryption of the data, and the vault-closed level opens
  only through a strong install. The web host implements the screen level only.

## Passkeys
Two separate features: Pass stores passkeys for other sites, and Pass can unlock with a passkey.

### Passkey items (the extension as a passkey provider)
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
  user and syncs; signCount 0 means a relying party cannot detect a cloned key by counter.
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
- Passkey providers on desktop and iOS.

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
- **Cannot read:** item contents, titles, tags, vault names, attachments, the master key, the recovery phrase,
  passwords, the Send link key, or the local PIN salt and blob.
- **Travel mode:** vaults not marked safe vanish from the list and item routes while it is on; this is access
  control on top of encryption, not a replacement for it. Other devices drop hidden vaults only the next time they
  connect; a device that has not synced still opens them offline.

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
tampering on the channel. A sign-out on one side locks the other and drops the handoff; it never deletes the other
side's keybag. A session token revoked from the devices page stays revoked for the extension.
