// Types shared by the UI, the extension proxy and the Pass adapter. No runtime code except constants and errors.
import type { Tier } from '../site.ts'

/** Production API root (includes `/api`). A dev build overrides it at build time: `BB_API_URL=http://localhost:3001/api bun run build`. */
declare const BB_API_URL: string | undefined
export const API_URL: string = typeof BB_API_URL === 'string' && BB_API_URL ? BB_API_URL : 'https://api.beebeeb.io/api'
/** "Immediately": locks after 3 s without use (the extension alarm floors this to 1 minute). */
export const IMMEDIATE_LOCK_MIN = 0.05
/** 30 days: unlocked until the user locks (Guus 12-15). */
export const DEFAULT_AUTOLOCK_MIN = 43200

export type ItemType = 'login' | 'note' | 'card' | 'identity' | 'password' | 'custom' | 'wifi' | 'ssh' | 'passport'
  | 'driver_licence' | 'api_credential' | 'document' | 'passkey'
  /** The "Beebeeb Pass" entry. Its words and password are blank here; `revealKeyEntry` gives them. Stored as a login, so only the wasm session says `account`. */
  | 'account'
export type FieldKind = 'text' | 'hidden' | 'url' | 'email' | 'phone' | 'date' | 'month' | 'pin' | 'multiline' | 'ssh_private' | 'ssh_public' | (string & {})
export interface Field { id: string; name: string; kind: FieldKind; value: string; requestable?: boolean }
export interface Section { id: string; name: string; fields: Field[] }
export interface PasskeyRecord { id: string; rp_id: string; user_name: string; user_handle: string; credential_id: string; key: string; alg: number; created: number }
export interface Attachment { id: string; name: string; mime: string; size: number; chunks: number; key: string }
/** Item v2 (crate model.rs). The v2 additions are optional here: a v1 item reads as v2 with defaults, and old callers build items without them. */
export interface Item {
  v?: 2
  type: ItemType; title: string; fields: Field[]; urls: string[]; totp?: string
  notes: string; created: number; updated: number
  sections?: Section[]; tags?: string[]; favorite?: boolean; pinned?: boolean
  archived?: number; trashed?: number; expires?: string
  passkeys?: PasskeyRecord[]; attachments?: Attachment[]
  /** Marks the "Beebeeb Pass" entry (see `isKeyEntry`). */
  bb_account?: boolean
  /** The names of the entry's fields whose value the wasm session took out. */
  bb_withheld?: string[]
  /** The entry also keeps 12 words that this session can't open: they belong to another account. */
  bb_locked?: boolean
}
/** `words` is empty when the entry holds none. `earlier`: the words of an earlier account or vault it also keeps, in order. */
export interface KeyEntrySecrets { words: string; password?: string; earlier: string[] }
/** What `sealKeyEntries` wrote, and how many own entries it could not do now. */
export interface SealedEntries { sealed: { vault_id: string; item_id: string; revision: number }[]; left: number }
export interface Vault { id: string; role: string; revision: number; name: string; icon: string; color?: string; travel_safe?: boolean }
export interface ErasedItem { vaultId: string; itemId: string }
export interface ItemRow { id: string; revision: number; item: Item }
export interface ListFilter { type?: ItemType; vaultId?: string; tag?: string; favorites?: true; archived?: true; trash?: true; q?: string }

/** The slice of the wasm PassSession the adapter uses (lets tests run without wasm). Entries after `free` are the wave-3 exports (task 29). */
/** The wasm `DesktopPair` class shape (sans-IO driver of the pairing and session wire). */
export interface DesktopPairLike {
  begin(): string
  receive(json: string): string
  confirm(): string
  record(): Uint8Array | undefined
  send(kind: 'lock' | 'signed_out' | 'request_unlock' | 'unpair'): string
  free?(): void
}
/** What the extension shows about the desktop app. */
export interface DesktopStatus {
  host: boolean
  app: 'closed' | 'locked' | 'open' | 'signed_out'
  paired: boolean
  browser?: string
}

/** One file going up or down, on a client of its own (wasm). Free it when it is over. */
export interface AttachJob {
  upload(name: string, mime: string, bytes: Uint8Array, onProgress: (done: number, total: number) => void): Promise<Attachment>
  download(attachmentId: string): Promise<Uint8Array>
  free?(): void
}
/** One health check on items already read (wasm): `local` makes no request, `finish` adds the breaches. Free it when it is over. */
export interface HealthRun { local(): unknown; finish(again: boolean): Promise<unknown>; free?(): void }

export interface SessionLike {
  signIn(email: string, password: string): Promise<string>
  verifySecondFactor(code: string): Promise<void>
  lock(): void
  /** Keys and cache go, the token and sign-in stay (not-enabled account). Optional: hosts without it fall back to lock(). */
  dropKeys?(): void
  signOut(): void
  isSignedIn(): boolean
  isUnlocked(): boolean
  unlockWithRecoveryPhrase(phrase: string): void | Promise<void>
  unlockSealed(sealed: Uint8Array, password: string): void
  listVaults(): Promise<any>
  pullItems(vaultId: string, since: number): Promise<any>
  /** Cached pull (like pullItems, but the session cache keeps what it reads); optional: older sessions fall back to pullItems. */
  pullRows?(vaultId: string, since: number): Promise<any>
  /** Cached incremental pull; rows shaped like pullItems. Do not run beside an upload (borrow guard). */
  pullChanged?(vaultId: string): Promise<{ revision: number; items: Array<{ id: string; revision: number; deleted: boolean; item?: any }> }>
  saveItem(vaultId: string, itemId: string, item: unknown, baseRevision: number): Promise<number>
  saveItemFrom?(vaultId: string, itemId: string, item: unknown, base: unknown, baseRevision: number): Promise<number>
  rebaseItem?(draft: unknown, base: unknown, latest: unknown): unknown
  deleteItem(vaultId: string, itemId: string, baseRevision: number): Promise<number>
  importCommit?(vaultId: string, format: string, data: Uint8Array): Promise<any>
  importContinue?(job: string): Promise<any>
  importCancel?(job: string): Promise<any>
  createVault(name: string, icon: string): Promise<{ id: string; revision: number }>
  updateVaultMeta(vaultId: string, name: string, icon: string, baseRevision: number): Promise<number>
  signOutRemote(): Promise<void>
  /** `["drive"]` or `["drive","pass"]` (`GET /auth/me`). */
  products?(): Promise<string[]>
  /** The signed-in account's email, lowercase (`GET /auth/me`). */
  accountEmail?(): Promise<string>
  free?(): void

  // auth/session
  resumeSealed?(sealedSession: Uint8Array, deviceId: string): Promise<void>
  sealSession?(deviceId: string): Uint8Array
  isOnline?(): boolean
  // lock
  lockState?(): 'signed_out' | 'open' | 'screen_locked' | 'vault_closed'
  unlockPassword?(sealed: Uint8Array, password: string, sealedSession: Uint8Array, deviceId: string): Promise<void>
  attemptState?(): { failures: number; waitUntilMs: number }
  // pin
  pinSet?(pin: string, deviceId: string): Promise<{ v: number; salt: string; blob: string }>
  pinUnlock?(pinRecord: unknown, pin: string, deviceId: string, sealedSession: Uint8Array): Promise<void>
  /** Session resume (44): seal the unlocked session under the host's 32-byte secret; `withShare` also parks a share on the server. */
  exportResume?(r: Uint8Array, deviceId: string, withShare: boolean, minutes: number): Promise<Uint8Array>
  resume?(blob: Uint8Array, r: Uint8Array, sealedSession: Uint8Array, deviceId: string): Promise<void>
  resumeRemove?(deviceId: string): Promise<void>
  /** The secret the on-disk resume record keeps instead of `r` (one-way from `r`; opens nothing without the server share). */
  resumeLocalPart?(r: Uint8Array): Uint8Array
  pinRemove?(deviceId: string): Promise<void>
  // passkey
  passkeySignIn?(email: string, assertionJson: string): Promise<string>
  passkeyEnrollOptions?(): Promise<string>
  passkeyUnlockOptions?(credentialId: string): string
  passkeySeal?(prfOutput: Uint8Array, credentialId: string): unknown
  passkeyUnlock?(record: unknown, prfOutput: Uint8Array, sealedSession: Uint8Array, deviceId: string): Promise<void>
  // desktop link (Pass desktop <-> extension): takes the handoff held inside wasm; rejects no_handoff, other_account, session_ended
  resumeFromDesktop?(pair: DesktopPairLike, sealedSession: Uint8Array | undefined, deviceId: string, email: string): Promise<void>
  // device link
  linkStart?(deviceName: string): Promise<LinkStart>
  linkPoll?(linkId: string): Promise<LinkPoll>
  linkFinish?(linkId: string, password: string): Promise<Uint8Array>
  linkPending?(): Promise<LinkRequest[]>
  linkApproveTyped?(linkId: string, code: string): Promise<void>
  linkDeny?(linkId: string): Promise<void>
  linkCancel?(linkId: string): void
  // device link, no account session on the new device: QR + pairing code, approved by a signed-in device
  linkStartAnon?(deviceName: string): Promise<LinkStart>
  linkShortCode?(linkId: string): string | undefined
  linkFinishDevice?(linkId: string, deviceSecret: Uint8Array): Promise<Uint8Array>
  linkClaimBySession?(scanned: string, code: string): Promise<LinkClaim>
  linkClaimByCode?(pairing: string, code: string): Promise<LinkClaim>
  linkAnonReview?(linkId: string, code: string): Promise<{ deviceName: string; shortCode: string } | null>
  // account
  stepUp?(password: string): Promise<string>
  /** Password copy (50): opens the server's copy after a password sign-in (false: none usable); `ensurePasswordCopy` puts one there
   *  when missing; `changePassword` resolves this device's new sealed blob (and whether the other sessions ended, absent when the
   *  server does not say); `sealUnlocked` seals the open key under the password. */
  openPasswordCopy?(password: string): Promise<boolean>
  ensurePasswordCopy?(password: string): Promise<void>
  changePassword?(current: string, next: string, signOutOthers: boolean): Promise<{ sealed: Uint8Array; othersEnded?: boolean }>
  sealUnlocked?(password: string): Uint8Array
  deleteAccount?(confirmToken: string, code?: string, storeRenewalKnown?: boolean): Promise<void>
  // devices
  sessions?(): Promise<SessionInfo[]>
  revokeSession?(id: string): Promise<void>
  revokeOthers?(): Promise<void>
  devices?(): Promise<DeviceInfo[]>
  activity?(cursor?: string): Promise<ActivityPage>
  registerDevice?(deviceId: string): Promise<Uint8Array>
  // vaults / items
  deleteVault?(vaultId: string, baseRevision: number): Promise<void>
  moveItem?(from: string, to: string, itemId: string): Promise<void>
  /** The shared 30-day rule for Trash. `watch`: the bytes of the last call, or undefined; save the new ones every time. */
  emptyOldTrash?(watch: Uint8Array | undefined, deviceMs: number, serverMs: number | undefined, keep: string[]): Promise<{ watch: Uint8Array; erased: ErasedItem[] }>
  // history
  itemHistory?(vaultId: string, itemId: string): Promise<ItemRevision[]>
  restoreRevision?(vaultId: string, itemId: string, revision: number): Promise<number>
  // synced last use
  recordUse?(vaultId: string, itemId: string, key: string, atMs: number): Promise<void>
  lastUsed?(vaultId: string): Promise<UsedMap>
  // attachments
  attachJob?(vaultId: string, itemId: string): AttachJob
  attachDelete?(vaultId: string, itemId: string, attachmentId: string): Promise<void>
  usage?(): Promise<{ used: number; limit: number }>
  // share
  members?(vaultId: string, quiet?: boolean): Promise<Member[]>
  invite?(vaultId: string, email: string, role: Role): Promise<void>
  invites?(quiet?: boolean): Promise<Invite[]>
  acceptInvite?(id: string): Promise<void>
  declineInvite?(id: string): Promise<void>
  ownUserId?(): Promise<string>
  lookupEmail?(email: string): string | null | undefined
  approveInvite?(vaultId: string, inviteId: string, email?: string, cmp?: Compare): Promise<void>
  fingerprint?(userId: string): Promise<Safety>
  setRole?(vaultId: string, userId: string, role: Role): Promise<void>
  removeMember?(vaultId: string, userId: string): Promise<OutgoingShare[]>
  transferOwnership?(vaultId: string, userId: string): Promise<void>
  leaveVault?(vaultId: string): Promise<void>
  shareItem?(vaultId: string, itemId: string, email: string, role: Role, cmp?: Compare): Promise<void>
  sharedItems?(): Promise<SharedItem[]>
  // send
  sendCreate?(vaultId: string, itemId: string, expiresSecs: number, maxViews: number, password?: string): Promise<SendLink>
  sendList?(): Promise<SendInfo[]>
  sendRevoke?(id: string): Promise<void>
  // health
  healthStart?(vaultIds: string[]): Promise<HealthRun>
  breachCheck?(password: string): Promise<number>
  // export
  exportEncrypted?(vaultIds: string[], filePassword: string, accountPassword?: string, sealed?: Uint8Array): Promise<Uint8Array>
  // the "Beebeeb Pass" entry
  revealKeyEntry?(vaultId: string, itemId: string, password: string, sealed?: Uint8Array): Promise<KeyEntrySecrets>
  /** Puts the hidden fields of the own entries this session has read in their own envelope. No request when there is nothing to do. */
  sealKeyEntries?(): Promise<SealedEntries>
  exportCsv?(vaultIds: string[], confirmToken: string): Promise<Uint8Array>
  // emergency / travel
  emergencyList?(): Promise<EmergencyGrant[]>
  emergencyInvite?(email: string, waitDays: number): Promise<void>
  /** false: confirmed, but without one-time codes. */
  emergencyConfirm?(id: string, compared: boolean, keyFp: string, repinEmail?: string): Promise<boolean>
  emergencyCodes?(id: string, allow: boolean): Promise<void>
  emergencyFingerprint?(id: string): Promise<string>
  emergencySafety?(id: string): Promise<Safety>
  emergencyRequest?(id: string): Promise<void>
  emergencyDecide?(id: string, approve: boolean): Promise<void>
  /** Either side: ends the grant (remove a contact, decline, stop being one). */
  emergencyRemove?(id: string): Promise<void>
  emergencyOpen?(id: string): Promise<Vault[]>
  travelState?(): Promise<boolean>
  travelSet?(on: boolean, confirmToken?: string): Promise<void>
  vaultTravelSafe?(vaultId: string, safe: boolean): Promise<void>
  // plan (P25): the plan state the server reports, and what the crate does with it
  passAccess?(): Promise<{ state: string; sync_ends_at?: string | null } | null>
  setPassState?(state?: string): void
  passState?(): string | undefined
  vaultRowsLive?(): boolean
  openExport?(confirmToken: string): Promise<string>
  exportEncryptedReport?(vaultIds: string[], filePassword: string, accountPassword?: string, sealed?: Uint8Array): Promise<{ file: Uint8Array; missing: MissingFile[] }>
  // snapshot
  snapshotExport?(): Uint8Array
  snapshotLoad?(bytes: Uint8Array): void
  lastSynced?(): number
}
/** The wasm calls this as (method, path, body, token); we add the base URL and the bearer token. */
/** wasm `parseLiveEvent`: a Pass socket frame, or null for anything else. */
export type LiveEventInfo = { vaultId: string; kind: 'vault'; revision: number } | { vaultId: string; kind: 'usage'; version: number }
export type ParseLiveEvent = (text: string) => LiveEventInfo | null
/** wasm `liveBackoffMs`: reconnect delay in ms (1 s doubling to 30 s, +-20 % jitter). */
export type LiveBackoffMs = (attempt: number) => number
/** wasm `liveUrl`: socket URL for an API base; the caller adds the token. */
export type LiveUrl = (apiBase: string) => string
export type FetchDriver = (method: string, path: string, body?: string, token?: string, contentType?: unknown, headers?: Record<string, string>) => Promise<{ status: number; body: string }>
export type SessionFactory = (driver: FetchDriver) => Promise<SessionLike>

export interface KV {
  get(keys: string[]): Promise<Record<string, any>>
  set(items: Record<string, any>): Promise<void>
  remove(keys: string[]): Promise<void>
  /** Every stored key (used to sweep recent:* on sign-out). */
  keys?(): Promise<string[]>
}
export interface Env {
  /** `pass-web` | `pass-extension`, sent as X-Beebeeb-Client. */
  clientName?: string
  /** Around every request of a session (core's hooks; a host with its own driver calls them itself, web/src/env.ts). */
  passHooks?: PassHooks
  /** Seals the master key behind the recovery phrase under the password (core, wasm). */
  sealMasterKey?(phrase: string, password: string): Promise<Uint8Array>
  local: KV // persistent: email, the never-offer list and the password-sealed master key. Never a token or a bare key.
  fetch: (url: string, init?: RequestInit) => Promise<Response>
  makeSession: SessionFactory
  /** Stops every running request of the session that was just dropped, so a lock leaves no opened keys in memory. */
  abortRequests?(): boolean | void
  /** Pairing driver factory (wasm `DesktopPair`); only the extension brings it. */
  desktopPair?: {
    create(email: string): Promise<DesktopPairLike>
    fromRecord(record: Uint8Array, email: string): Promise<DesktopPairLike>
  }
  scheduleLock(minutes: number): void
  cancelLock(): void
  writeClipboard(text: string): Promise<void>
  /** Password generator (wasm in the browser). Optional so tests need not provide it. */
  generate?(o: GenOptions): Promise<string>
  /** TOTP state via core's Totp (wasm). Optional so tests need not provide it. */
  totpState?(secret: string, unixSecs: number): Promise<TotpState>
  /** Dry-run of an import through core (wasm): counts and skips, nothing stored. */
  importPreview?(format: string, data: Uint8Array): Promise<ImportPreview>
  /** Nominal password entropy in bits (wasm). */
  entropy?(o: GenOptions): Promise<number>
  /** Free wasm tools (tools.rs, health.rs, pin.rs): no session needed. */
  tools?: Tools
  /** WebAuthn bridge: the TS side only calls navigator.credentials and hands the result to wasm. */
  webauthn?: {
    get(optionsJson: string, prfSalt?: Uint8Array): Promise<{ assertionJson: string; prf?: Uint8Array }>
    create(optionsJson: string): Promise<{ attestationJson: string; credentialId: string; prf?: Uint8Array; prfEnabled?: boolean }>
  }
  /** Opens a send link without a session (wasm free `sendOpen`). */
  sendOpen?(id: string, keyB64url: string, password?: string): Promise<Item>
}
/** The navigator bridge the passkey flows compose with (`ui/src/pass/webauthn.ts` is the browser one). */
export type Webauthn = NonNullable<Env['webauthn']>
export interface Tools {
  generatePassphrase(words: number, separator: string, capitalize: boolean, number: boolean): Promise<string>
  generatePin(len: number): Promise<string>
  sshKeygen(comment: string): Promise<SshKeypair>
  sshInspect(publicKey: string, privateKey: string): Promise<SshInspect>
  importFormats(): Promise<ImportFormatInfo[]>
  importSources(): Promise<ImportSource[]>
  guessImportFormat(fileName: string, firstBytes: Uint8Array): Promise<ImportFormat | null>
  pinValid(pin: string): Promise<boolean>
  strength(password: string): Promise<{ score: number; bits: number }>
}
export interface SshInspect { algorithm: 'ed25519' | 'rsa' | 'ecdsa'; fingerprint: string; public: string }
export interface SshKeypair { private: string; public: string; fingerprint: string }
export interface ImportFormatInfo { id: ImportFormat; label: string; extensions: string[] }
/** Where an export file comes from and how to make it (wasm `importSources`). */
export interface ImportSource { id: string; name: string; formats: ImportFormat[]; steps: string[]; computer: boolean; plainFile: boolean }
export interface GenOptions { length: number; lower: boolean; upper: boolean; digits: boolean; symbols: boolean; avoidAmbiguous: boolean }
export interface ImportPreview { total: number; counts: Partial<Record<ItemType, number>>; skipped: { label: string; reason: string; /** The item itself does come in, only a part of it stays out. */ kept?: boolean }[] }
export interface ImportResult {
  imported: number; updated?: number; here?: number; twice?: number; failed: { label: string; reason: string }[]; preview: ImportPreview
  /** The server said "too many": the seconds to wait before `importContinue(job)`. Both absent: the import is over. */
  wait?: number; job?: string
  /** The items this import updated, or found already the same (vault, item), new since the last answer: their shared copies are refreshed afterwards. */
  updated_items?: [string, string][]
}
/** Ids from the import registry (task 30). The first four are what the wave-2 UI already uses; the registry may list more (importFormats()). */
export type ImportFormat = '1pux' | '1password-csv' | 'bitwarden-json' | 'chrome-csv' | 'bitwarden-csv' | 'lastpass-csv'
  | 'dashlane-json' | 'keepass-csv' | 'proton-csv' | 'beebeeb' | (string & {})
export interface TotpState { code: string; remaining: number; period: number; digits: number }

/** "Browser closes": a deadline of one year stands in, so nothing times out; a closed browser drops the in-memory session, and the
 *  computer's sleep locks it through `lockOnSleep`. No stored record may outlive the browser (background.ts keeps the disk resume record away). */
export const BROWSER_CLOSE_MIN = 525600
/** Every stored value that stays valid (older ones included). */
export const AUTOLOCK_CHOICES = [IMMEDIATE_LOCK_MIN, 1, 5, 15, 30, 60, 240, 1440, 10080, 43200, BROWSER_CLOSE_MIN] as const
/** What "Stay unlocked for" offers (frame 37). */
export const STAY_UNLOCKED_CHOICES = [15, 60, 240, BROWSER_CLOSE_MIN] as const
/** "Never" (0, from an older version) is now 30 days. */
export const normAutoLock = (m: unknown): number => (Number(m) === 0 && m !== '' && m !== null ? DEFAULT_AUTOLOCK_MIN : (AUTOLOCK_CHOICES as readonly number[]).includes(Number(m)) && m !== '' && m !== null ? Number(m) : DEFAULT_AUTOLOCK_MIN)
export const normHost = (h: string) => h.trim().toLowerCase().replace(/^[a-z][a-z0-9+.-]*:\/\//, '').replace(/\/.*$/, '').replace(/^www\./, '')
export const bytesOf = (d: Uint8Array | string): Uint8Array => typeof d === 'string' ? Uint8Array.from(atob(d), (c) => c.charCodeAt(0)) : d
export const DEFAULT_GEN: GenOptions = { length: 20, lower: true, upper: true, digits: true, symbols: true, avoidAmbiguous: true }

export class NotSignedIn extends Error { constructor() { super('not signed in') } }
export class Locked extends Error { constructor() { super('locked') } }

/** 'not-enabled': signed in, but the account has no Pass (closed beta). */
export type PassState = 'signed-out' | 'locked' | 'unlocked' | 'not-enabled'
/** The plan state the server reports for Pass: full, read only (plan ended) or working offline (plan ended). */
export type PlanState = 'full' | 'read_only' | 'offline'
/** `syncEndsAt`: RFC 3339, or null. `null` plan: the server did not say, so full. */
export interface PlanInfo { state: PlanState; syncEndsAt: string | null }
/** A file the last encrypted export could not fetch. */
export interface MissingFile { vault: string; item: string; file: string }
/** Hooks around every request of a session: what the server would answer while offline, and what a refusal means. */
export interface PassHooks {
  before(method: string, path: string): { status: number; body: string } | undefined
  after(method: string, path: string, status: number, text: string): void
}
export interface LockInfo { pin: boolean; passkey: boolean; /** The wasm build can unlock with a passkey (probed at runtime). Offers need it. */ passkeyAvailable?: boolean; attempts: number; waitUntilMs: number; sessionEnded: boolean; /** Why the screen is locked, when known: the page started locked, or travel mode was just turned on. */ lockReason?: 'travel' | 'reload'; /** The last change was not saved: the session ended while it was on its way. */ lost?: boolean; /** The server ended the session (signed out elsewhere). */ ended?: boolean; /** A lock stopped a change that was on its way: it may not be saved. */ cut?: boolean; /** A lock stopped an export: there is no file. */ cutExport?: boolean; /** A lock stopped an import: the rest did not come in. */ cutImport?: boolean }
export type Role = 'owner' | 'manager' | 'editor' | 'viewer'

export interface LinkStart { linkId: string; qrSvgPath: string; size: number; code: string; /** Anonymous link: what the approver can type instead of scanning (XXXXX-XXXXX). */ pairingCode?: string }
export interface LinkClaim { linkId: string; deviceName: string; createdAt: number }
export type LinkPoll = 'waiting' | 'approved' | 'denied' | 'expired'
export interface LinkRequest { linkId: string; deviceName: string; createdAt: number; code?: string }
export interface SessionInfo { id: string; deviceName: string; createdAt: number; lastSeen: number; current: boolean }
export interface DeviceInfo { id: string; name: string; createdAt: number; lastSeen: number; current: boolean }
export interface ActivityEntry { id: string; kind: string; at: number; detail?: string; ip?: string }
export interface ActivityPage { entries: ActivityEntry[]; next?: string }
export interface ItemRevision { revision: number; createdAt: number; item: Item; seq?: number }
/** `self`: this is my own row. `email` comes from the pin store when the server gave none. */
export interface Member {
  userId: string; email: string; role: Role; self?: boolean
  /** The safety number was compared here. */
  compared?: boolean
}
/** The 60-digit number of a person and the fingerprint of the key it covers (what a seal call takes back). */
export interface Safety { digits: string; key_fp: string }
/** "The numbers match" for the number of `keyFp`; `repinUserId` pins that key first (after a `peer_key_changed` compare); `true` = the person the pin store holds for the address. */
export interface Compare { keyFp: string; repinUserId?: string | true }
/** Errors the key hand-over throws as `<code>:<json>`, parsed by `peerError`. */
export type PeerError =
  | { code: 'compare_required'; digits: string; keyFp: string; userId?: string }
  | { code: 'peer_key_changed'; oldDigits: string; newDigits: string; newKeyFp: string; userId?: string }
  | { code: 'invite_not_accepted' }
/** `email`: the sender's address from the pin store (the typed one on the owner's side), empty when unknown. `inviterId`/`compared`/`acceptedHere`: receiving side. */
export interface Invite { id: string; vaultId: string; vaultName?: string; email: string; role: Role; state: string; inviteeId?: string; inviterId?: string; compared?: boolean; acceptedHere?: boolean; since?: number }
/** `from`: the sender's address from the pin store (undefined when unknown); `fromId`/`compared`: for the Unverified mark and Compare numbers. */
export interface SharedItem { vaultId: string; itemId: string; role: Role; from?: string; fromId?: string; compared?: boolean; shareId?: string; item?: Item
  /** When the share was made (ms); undefined when the server sent none. */
  since?: number }
/** An item share I made (for the owner's list and Revoke). `recipientEmail` is from the pin store, empty when unknown. */
export interface OutgoingShare { shareId: string; vaultId: string; itemId: string; role: Role; status: string; recipientId: string; recipientEmail: string; recipientCompared: boolean
  /** The manager who shared this item from a vault I own (a user id); absent when I shared it. */
  sharedBy?: string }
export interface SendLink { id: string; url: string; expiresAt: number }
export interface SendInfo { id: string; itemTitle: string; expiresAt: number; maxViews: number; views: number; hasPassword: boolean }
export interface HealthReport { weak: string[]; reused: string[][]; http: string[]; missing2fa: string[]; old: string[]; breached: string[]
  /** The breach check did not finish: `breached` can miss some. */
  breachUnavailable?: boolean }
export interface EmergencyGrant { id: string; email: string; waitDays: number; state: string; direction: 'grantor' | 'grantee'; requestedAt?: number
  /** From the server (ms): when the request mail went out, when access opens, and whether the mail is still being delivered. */
  waitStartedAt?: number; releaseAt?: number; mailPending?: boolean
  /** An own contact: whether one-time codes are part of it. Undefined: not known, with `travel` because travel mode is on. */
  codes?: boolean; travel?: boolean }

/** Settings in KV (per device). */
/** KV key `autofill`; fixed shape, read by the extension (pass-clients-parity-23). `never` = hosts never offered a save/fill. */
export interface Autofill { enabled: boolean; offerSave: boolean; never: string[]
  /** Show the fill card when a login field is clicked (default true). */
  fillOnClick: boolean
  /** Suggest the one-time code on a code field (default true). */
  suggestOtp: boolean
  /** Offer to update a saved login when its password changed (default true). */
  offerUpdate: boolean }
export interface Settings { autoLockMin: number; theme: 'system' | 'light' | 'dark'; lang: string; clipSecs: number; autofill: Autofill
  /** Show site icons (the icon proxy); default true. */
  siteIcons: boolean
  /** Lock when the computer sleeps or its screen locks (chrome.idle "locked"); default true. */
  lockOnSleep: boolean
  /** `'done'` once the web "fill passwords in your browser" step was answered (never again on that device); not wiped on sign-out. */
  extOffer: '' | 'done'
  /** `'done'` once the extension's one-time "linked to <email>" card was shown. */
  extLinkedShown: '' | 'done' }
export type SettingKey = keyof Settings

/** `tier`: how the login fits the page it was looked up for (absent when there was no page). `site`: the address it is saved for,
 *  only when that is another address of the same site. */
export interface LoginMatch { vaultId: string; row: ItemRow; tier?: Tier; site?: string }
export interface FillData { username: string; password: string }
/** `savedFor`: the login to update is saved for this other address of the site. */
export type SaveDecision = { kind: 'none' } | { kind: 'new' } | { kind: 'update'; vaultId: string; itemId: string; title: string; savedFor?: string }

/** What the popup calls. `Pass` implements it in the service worker; the popup uses a message proxy.
 *  Over the message bridge, bytes travel as base64 (`Uint8Array | string` on input; the proxy decodes bytes it returns). */
/** Item id → key → last-used ms (core `last_used`). */
export type UsedMap = Record<string, Record<string, number>>

export interface PassApi {
  /** Extension pages only (not on the Pass class): the tab "Fill into this tab" would use, or null. */
  pickTarget?(): Promise<{ host: string; url: string } | null>
  /** Fill the login into that tab. `host` is what the user confirmed. */
  fillPick?(vaultId: string, itemId: string, host: string): Promise<void>
  /** `recheck`: asks the server for the plan state again (see `plan`); a plain call only reports the state. */
  state(recheck?: boolean): Promise<PassState>
  /** The plan state. `null`: nobody said, so full. Without `ask` no request is made (may be polled); with it the server is
   *  asked, and no answer keeps what was known. */
  plan(ask?: boolean): Promise<PlanInfo | null>
  /** KV holds an offline copy (`snapshot`). */
  hasCopy(): Promise<boolean>
  /** Loads the copy into the open session; false: none, or it does not open. */
  openCopy(): Promise<boolean>
  /** Before an export in offline: opens reads for an hour and gives every vault of the account. */
  openExport(confirmToken: string): Promise<Vault[]>
  /** The files the last encrypted export could not fetch; read once, then empty. */
  exportMissing(): Promise<MissingFile[]>
  /** The shared copies of a saved item could not be updated; read once, then false. Pass tries again by itself. */
  missedShares?(): Promise<boolean>
  lockInfo(): Promise<LockInfo>
  email(): Promise<string>
  /** `second_factor` → call verifySecondFactor next. */
  signIn(email: string, password: string): Promise<'signed_in' | 'second_factor'>
  verifySecondFactor(code: string): Promise<void>
  /** True when this device holds no sealed key yet: the next unlock needs the recovery phrase. */
  needsPhrase(): Promise<boolean>
  /** First unlock on this device: the recovery phrase opens the vaults; the password seals the key for later unlocks. */
  unlockWithPhrase(phrase: string, password: string): Promise<void>
  unlock(password: string): Promise<'signed_in' | 'second_factor'>
  touch(): void | Promise<void>
  lock(): Promise<void>
  signOut(): Promise<void>
  vaults(): Promise<Vault[]>
  items(vaultId: string): Promise<ItemRow[]>
  /** How many live items of the vault this version of Pass can't read (list answer `unread`; absent or old host: 0). */
  unread?(vaultId: string): Promise<number>
  /** Current code for a secret or otpauth:// URI (core, wasm). */
  totp(secret: string): Promise<TotpState>
  /** Update an item at the revision the popup read; resolves to the new revision. With `base`, the item as read then, another
   *  device's save in between is merged. A stale revision (with `base`: a field both changed) rejects with CONFLICT_MSG. */
  saveItem(vaultId: string, itemId: string, item: Item, baseRevision: number, base?: Item): Promise<number>
  /** `latest` with everything typed (`draft` against `base`) on top; `clash`: that covers a change made there. Writes nothing. */
  rebaseItem(draft: Item, base: Item, latest: Item): Promise<{ item: Item; clash: boolean }>
  /** Create an item (new id) and push it. */
  createItem(vaultId: string, item: Item): Promise<string>
  deleteItem(vaultId: string, itemId: string, baseRevision: number): Promise<void>
  /** The words and password of the "Beebeeb Pass" entry, for the account password (never a PIN), asked every time. Rejects `wrong_password` or
   *  `rate_limited:<untilMs>`. */
  revealKeyEntry?(vaultId: string, itemId: string, password: string): Promise<KeyEntrySecrets>
  generate(o?: GenOptions): Promise<string>
  entropy(o: GenOptions): Promise<number>
  /** Over the message bridge the bytes travel as base64. */
  importPreview(format: ImportFormat, data: Uint8Array | string): Promise<ImportPreview>
  importCommit(vaultId: string, format: ImportFormat, data: Uint8Array | string): Promise<ImportResult>
  /** The rest of an import whose answer had `wait`, the counts of the whole import. Rejects 'import_gone' when it is not there any more, 'locked' after a lock. */
  importContinue(job: string): Promise<ImportResult>
  /** Ends a waiting import: what did not come in is in `failed`. */
  importCancel(job: string): Promise<ImportResult>
  autoLockMinutes(): Promise<number>
  setAutoLockMinutes(m: number): Promise<number>
  neverOfferList(): Promise<string[]>
  setNeverOffer(host: string, on: boolean): Promise<string[]>
  createVault(name: string, look?: { icon: string; color?: string }): Promise<Vault>
  /** A stale revision rejects with CONFLICT_MSG. Resolves to the new revision. */
  renameVault(vaultId: string, name: string, baseRevision: number): Promise<number>
  /** Sign out remotely, then remove email, sealed key and settings from this device. */
  forgetDevice(): Promise<void>
  /** True after a server-proven sign-in found a sealed key this password cannot open (discarded; the phrase screen is next). */
  staleKey(): Promise<boolean>

  // lock, PIN, passkey
  setPin(pin: string): Promise<void>
  removePin(): Promise<void>
  unlockWithPin(pin: string): Promise<void>
  /** Worker-safe halves (no navigator): the page runs `enrollPasskeyFlow` / `unlockPasskeyFlow` between them. */
  passkeyEnrollBegin(): Promise<string>
  passkeyEnrollFinish(credentialId: string, prf: Uint8Array): Promise<void>
  /** Default: the stored credential; `passkey_not_set` without one. */
  passkeyUnlockBegin(credentialId?: string): Promise<string>
  passkeyUnlockFinish(prf: Uint8Array): Promise<void>
  enrollPasskey(): Promise<void>
  removePasskey(): Promise<void>
  unlockWithPasskey(): Promise<void>
  // Pass desktop link: implemented by the extension, not by `Pass`; the web has none.
  desktopStatus?(): Promise<DesktopStatus>
  desktopPairStart?(): Promise<{ code: string }>
  desktopPairConfirm?(): Promise<'paired' | 'refused'>
  desktopPairCancel?(): Promise<void>
  desktopUnpair?(): Promise<void>
  unlockWithDesktop?(): Promise<void>
  online(): Promise<boolean>
  lastSynced(): Promise<number>
  // new browser: link by QR + code, approve from a signed-in device
  linkStart(deviceName: string): Promise<LinkStart>
  linkPoll(linkId: string): Promise<LinkPoll>
  linkFinish(linkId: string, password: string): Promise<string | undefined>
  linkPending(): Promise<LinkRequest[]>
  linkApprove(linkId: string, code: string): Promise<void>
  linkDeny(linkId: string): Promise<void>
  /** The new device abandons a link: drops its state in wasm (an approved master key included). */
  linkCancel?(linkId: string): void
  /** New browser with no sign-in at all: QR + pairing code. Approval signs it in AND unlocks it (`linkFinishDevice`), no password. */
  linkStartAnon(deviceName: string): Promise<LinkStart>
  /** The 6 digits both screens show once the approver answered; undefined before. */
  linkShortCode(linkId: string): Promise<string | undefined>
  /** After `linkPoll` said approved on an anonymous link: adopts the minted session and opens the vault. Returns a device-registration notice. */
  linkFinishDevice(linkId: string): Promise<string | undefined>
  /** Approver: finds the new device by what its QR says (`beebeeb-link:…`) or by its pairing code, and answers with the typed code. */
  linkClaim(scannedOrPairing: string, code: string): Promise<LinkClaim>
  /** Approver: null until the new device answered, then what to compare before approving. */
  linkAnonReview(linkId: string, code: string): Promise<{ deviceName: string; shortCode: string } | null>
  // sign-up and recovery
  /** Resolves the digits in the e-mail code (core's sign-up policy). */
  signUpStart(email: string): Promise<number>
  signUpVerifyEmail(code: string): Promise<void>
  signUpAcceptTerms(): Promise<void>
  signUpSetPassword(password: string): Promise<void>
  /** Server password policy minimum (core's `minLength()`); needs a started sign-up. Optional: the extension proxy has no op for it. */
  signUpMinLength?(): number
  signUpPhrase(): Promise<string[]>
  /** The person ticked that the 12 words are saved: opens the password step; the words cannot be read again. */
  signUpAcknowledgeSaved(): Promise<void>
  signUpFinish(deviceName: string): Promise<void>
  recoverStart(email: string, phrase: string): Promise<void>
  recoverFinish(newPassword: string): Promise<string | undefined>
  // account
  stepUp(password: string): Promise<string>
  /** Resolves when the password is changed; a failure to register this device afterwards is a notice in `deviceError`, not an error. */
  changePassword?(current: string, next: string, signOutOthers: boolean): Promise<boolean | undefined>
  /** Why this device could not be registered again after the last `changePassword` (undefined = it was). Across the worker it is a promise. */
  deviceError?(): string | undefined | Promise<string | undefined>
  /** Asks the server to email the deletion link (nothing is deleted or signed out yet). `code`: the authenticator or a backup code,
   *  for an account with two-factor authentication. The token works once, also when the server refuses,
   *  except after `store_renewal_unconfirmed` (Apple bills the plan, the person may go on): the same token again with `storeRenewalKnown`. */
  deleteAccount(confirmToken: string, code?: string, storeRenewalKnown?: boolean): Promise<void>
  sessions(): Promise<SessionInfo[]>
  revokeSession(id: string): Promise<void>
  revokeOthers(): Promise<void>
  devices(): Promise<DeviceInfo[]>
  activity(cursor?: string): Promise<ActivityPage>
  // vaults, items, trash
  updateVault(vaultId: string, meta: { name: string; icon: string; color?: string }, baseRevision: number): Promise<number>
  deleteVault(vaultId: string, baseRevision: number): Promise<void>
  moveItem(fromVaultId: string, toVaultId: string, itemId: string): Promise<void>
  /** Erases what has been in Trash for 30 days; decides itself whether it is time (pass/trash.ts). `keep`: item ids that must stay.
   *  Not activity for the auto-lock. Optional: a proxy without the op empties nothing. */
  emptyOldTrash?(keep: string[]): Promise<ErasedItem[]>
  // history
  itemHistory(vaultId: string, itemId: string): Promise<ItemRevision[]>
  restoreRevision(vaultId: string, itemId: string, revision: number): Promise<number>
  /** Record a use in the synced sealed blob. Never rejects: a failed record is logged and dropped. */
  recordUse(vaultId: string, itemId: string, key: string, atMs: number): Promise<void>
  /** Item id → key → last-used ms, across devices. `{}` when unavailable. */
  lastUsed(vaultId: string): Promise<UsedMap>
  // attachments
  attachUpload(vaultId: string, itemId: string, name: string, mime: string, data: Uint8Array | string): Promise<Attachment>
  attachDownload(vaultId: string, itemId: string, attachmentId: string): Promise<Uint8Array>
  attachDelete(vaultId: string, itemId: string, attachmentId: string): Promise<void>
  usage(): Promise<{ used: number; limit: number }>
  // sharing
  /** `quiet`: a poll; does not count as activity for the auto-lock. */
  members(vaultId: string, quiet?: boolean): Promise<Member[]>
  invite(vaultId: string, email: string, role: Role): Promise<void>
  invites(quiet?: boolean): Promise<Invite[]>
  /** The open invites of one vault (owner / manager). */
  vaultInvites?(vaultId: string, quiet?: boolean): Promise<Invite[]>
  /** The item shares I made (all vaults). */
  myItemShares?(quiet?: boolean): Promise<OutgoingShare[]>
  revokeItemShare?(shareId: string): Promise<void>
  /** The person compared the number of `keyFp` with `userId`: marks that pin compared (false when no such pin). */
  markCompared?(userId: string, keyFp: string): Promise<boolean>
  acceptInvite(id: string): Promise<void>
  /** The invitee says no: the invite is removed. */
  declineInvite?(id: string): Promise<void>
  /** True when this page already knows the address (a pinned contact); the server has no address lookup. */
  knowsEmail?(email: string): Promise<boolean>
  /** `email`: the address the invite was typed for. `cmp`: the person compared the number of `keyFp` (first contact); `repinUserId`: first pin the new key after `peer_key_changed`. */
  approveInvite(vaultId: string, inviteId: string, email?: string, cmp?: Compare): Promise<void>
  /** The number to compare (12 groups of 5 digits, 60) and the key fingerprint it covers. */
  fingerprint(userId: string): Promise<Safety>
  setRole(vaultId: string, userId: string, role: Role): Promise<void>
  /** Removes the member; returns the item shares I made to them in this vault (revoke them with `revokeItemShare`). */
  removeMember(vaultId: string, userId: string): Promise<OutgoingShare[]>
  transferOwnership(vaultId: string, userId: string): Promise<void>
  leaveVault(vaultId: string): Promise<void>
  /** First contact needs `cmp` (throws `compare_required`, see `peerError`); a changed key throws `peer_key_changed`. */
  shareItem(vaultId: string, itemId: string, email: string, role: Role, cmp?: Compare): Promise<void>
  /** `quiet`: asked by the app itself, not by the person, so it does not count as use. */
  sharedItems(quiet?: boolean): Promise<SharedItem[]>
  // send
  sendCreate(vaultId: string, itemId: string, expiresSecs: number, maxViews: number, password?: string): Promise<SendLink>
  sendList(): Promise<SendInfo[]>
  sendRevoke(id: string): Promise<void>
  sendOpen(id: string, keyB64url: string, password?: string): Promise<Item>
  // health
  /** `again`: the person pressed "Check again": nothing kept is given back, and a failed lookup is tried once more. */
  healthReport(vaultIds: string[], again?: boolean): Promise<HealthReport>
  /** The same without the breaches: no lookup, so it is there at once. */
  healthLocal(vaultIds: string[]): Promise<HealthReport>
  breachCheck(password: string): Promise<number>
  strength(password: string): Promise<{ score: number; bits: number }>
  // export
  /** Rejects `confirm_required` when a vault holds the "Beebeeb Pass" entry and no account password came along. */
  exportEncrypted(vaultIds: string[], filePassword: string, accountPassword?: string): Promise<Uint8Array>
  exportCsv(vaultIds: string[], confirmToken: string): Promise<Uint8Array>
  // emergency access, travel mode
  /** `quiet`: as in `sharedItems`. */
  emergencyList(quiet?: boolean): Promise<EmergencyGrant[]>
  emergencyInvite(email: string, waitDays: number): Promise<void>
  /** The invited contact says yes. */
  emergencyAccept?(id: string): Promise<void>
  /** false: confirmed, but one-time codes could not be included; `emergencyCodes` does that later. */
  emergencyConfirm(id: string, compared: boolean, keyFp: string, repinEmail?: string): Promise<boolean>
  /** Includes the one-time codes for an own contact, or leaves them out. */
  emergencyCodes(id: string, allow: boolean): Promise<void>
  emergencyFingerprint(id: string): Promise<string>
  emergencySafety(id: string): Promise<Safety>
  emergencyRequest(id: string): Promise<void>
  emergencyDecide(id: string, approve: boolean): Promise<void>
  /** Either side: ends the grant (remove a contact, decline, stop being one). */
  emergencyRemove?(id: string): Promise<void>
  emergencyOpen(id: string): Promise<Vault[]>
  travelState(): Promise<boolean>
  travelSet(on: boolean, confirmToken?: string): Promise<void>
  vaultTravelSafe(vaultId: string, safe: boolean): Promise<void>
  // KV settings (per device)
  getSetting<K extends SettingKey>(key: K): Promise<Settings[K]>
  setSetting<K extends SettingKey>(key: K, value: Settings[K]): Promise<void>
  // free tools
  generatePassphrase(words: number, separator: string, capitalize: boolean, number: boolean): Promise<string>
  generatePin(len: number): Promise<string>
  sshKeygen(comment: string): Promise<SshKeypair>
  sshInspect(publicKey: string, privateKey: string): Promise<SshInspect>
  importFormats(): Promise<ImportFormatInfo[]>
  /** How to make an export, per manager (wasm tools importSources). */
  importSources(): Promise<ImportSource[]>
  guessImportFormat(fileName: string, firstBytes: Uint8Array | string): Promise<ImportFormat | null>
  pinValid(pin: string): Promise<boolean>
}
