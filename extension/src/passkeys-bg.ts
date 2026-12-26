// Passkey provider, service-worker side. The content script talks to it over one short-lived port per request
// (`bb-passkey`); the page never talks to it. The origin comes from the browser's tab URL, never from the page.
// Flow: create → "save this passkey?" prompt → key from the crate; get → "choose a passkey" prompt → signature from the crate.
import type { Pass } from '../../ui/src/pass.ts'
import type { Item, PasskeyRecord } from '../../ui/src/pass/types.ts'
import { ownFirst } from '../../ui/src/pass/items.ts'
import { live } from './detect.ts'
import { PasskeyDecline, b64u, createPasskey, getPasskey, precheckCreate, uvPlan } from './passkeys.ts'
import type { CreateRequest, CredentialJSON, GetRequest, PasskeyMatch, PasskeyProvider, PasskeyStore } from './passkeys.ts'
import { passkeysOff } from './passkeys-page.ts'
import { workerQueue } from './broker.ts'
import { canSave } from './plan.ts'

export const PASSKEY_PORT = 'bb-passkey'

/** content → worker, first message on the port */
export type PkStart = { op: 'create'; req: CreateRequest } | { op: 'get'; req: GetRequest }
/** worker → content */
export type PkOut =
  | { t: 'confirm'; rp: string; user: string; vault: string }
  | { t: 'verify'; rp: string }
  | { t: 'choose'; rp: string; options: { id: string; user: string; title: string }[] }
  | { t: 'cred'; cred: CredentialJSON }
  | { t: 'decline'; why: string }
/** content → worker, the user's answer. No message on this port carries a secret: the page can watch the keys typed into
 *  anything a content script draws, so the password is only ever typed in the extension's own verify window. */
export type PkIn = { t: 'ok' } | { t: 'pick'; id: string } | { t: 'cancel' }

/** The crate's provider exports (wasm). Names fixed by the epic. */
export interface WasmPasskey {
  passkeyProviderCreate?: (requestJson: string, origin: string, nowMs: number, userVerified: boolean, backedUp: boolean) => { record: PasskeyRecord; credential: CredentialJSON }
  passkeyProviderGet?: (record: PasskeyRecord, requestJson: string, origin: string, userVerified: boolean, backedUp: boolean) => CredentialJSON
  passkeyRpIdAllowed?: (rpId: string, origin: string) => boolean
}
/** Adapter wasm → PasskeyProvider. A missing export declines (the page falls back to the platform) instead of crashing. */
export function wasmPasskeyProvider(w: () => Promise<WasmPasskey>): PasskeyProvider {
  const need = async <K extends keyof WasmPasskey>(k: K): Promise<NonNullable<WasmPasskey[K]>> => {
    const f = (await w())[k]
    if (!f) throw new PasskeyDecline(`passkey provider missing from the wasm build (${k})`)
    return f as NonNullable<WasmPasskey[K]>
  }
  return {
    // Detected at runtime: all three exports must exist, else the provider stays silent.
    ready: async () => { try { const m = await w(); return !!(m.passkeyProviderCreate && m.passkeyProviderGet && m.passkeyRpIdAllowed) } catch { return false } },
    create: async (r, o, n, uv) => (await need('passkeyProviderCreate'))(r, o, n, uv, true),
    get: async (rec, r, o, uv) => (await need('passkeyProviderGet'))(rec, r, o, uv, true),
    rpIdAllowed: async (rp, o) => (await need('passkeyRpIdAllowed'))(rp, o),
  }
}

/** Passkeys are items of type `passkey` carrying their records; trashed and archived ones are not offered. */
export function passStore(pass: Pass): PasskeyStore {
  const q = workerQueue(pass) // the same wasm session the broker serialises
  return {
    async find(rpId) {
      const out: PasskeyMatch[] = []
      for (const v of await q(() => pass.vaults())) for (const r of await q(() => pass.items(v.id))) {
        if (r.item.type === 'passkey' && live(r.item)) out.push(...(r.item.passkeys ?? []).filter((p) => p.rp_id === rpId).map((rec) => ({ rec, title: r.item.title })))
      }
      return out
    },
    async writable() {
      const v = ownFirst((await q(() => pass.vaults())).filter((x) => x.role !== 'viewer'))[0]
      return v && { id: v.id, name: v.name }
    },
    async save(vaultId, rec, title) {
      const now = Date.now()
      const item: Item = { v: 2, type: 'passkey', title, urls: [`https://${rec.rp_id}`], notes: '', created: now, updated: now, tags: [], favorite: false,
        sections: [], fields: [{ id: 'user', name: 'Username', kind: 'text', value: rec.user_name }], passkeys: [rec] }
      await q(() => pass.createItem(vaultId, item))
    },
  }
}

/** When the user last proved themselves to this session: a successful password, PIN or passkey unlock, or the verify
 *  window. In memory only. Every lock forgets it (the Pass lock event, so also a lock sent by the desktop app, the
 *  auto-lock and a sign-out); the desktop-app handoff unlock is not counted and never sets it. */
export interface UvClock { at(): number | undefined; mark(now?: number): void
  /** Counts the locks seen. A check started before a lock must not stamp the session after it. */
  epoch(): number }
const UNLOCKS = ['unlock', 'unlockWithPhrase', 'verifySecondFactor', 'unlockWithPin', 'passkeyUnlockFinish', 'unlockWithPasskey', 'signIn'] as const
export function trackUnlocks(pass: Pass): UvClock {
  let at: number | undefined, epoch = 0
  const p = pass as unknown as Record<string, (...a: unknown[]) => Promise<unknown>>
  for (const k of UNLOCKS) {
    const f = p[k]; if (typeof f !== 'function') continue
    p[k] = async (...a) => { const r = await f.apply(pass, a); if (r !== 'second_factor') at = Date.now(); return r }
  }
  pass.onLock(() => { at = undefined; epoch++ })
  return { at: () => at, mark: (n = Date.now()) => { at = n }, epoch: () => epoch }
}

// ---- the verify window: an extension-owned popup window (vault.html#verify=<nonce>) where the master password is typed ----
export const VERIFY_PORT = 'bb-verify'
export const VERIFY_TRIES = 3
/** verify page → worker */
export type VfIn = { t: 'hello'; nonce: string } | { t: 'secret'; password: string }
/** worker → verify page */
export type VfOut = { t: 'ready'; rp: string } | { t: 'wrong'; left: number } | { t: 'ok' }
export interface VerifyPort { name: string; sender?: chrome.runtime.MessageSender
  onMessage: { addListener(f: (m: VfIn) => void): void }; onDisconnect: { addListener(f: () => void): void }; postMessage(m: VfOut): void; disconnect(): void }
export interface WindowsLike {
  create(o: { url: string; type: 'popup'; width: number; height: number; focused: boolean }): Promise<{ id?: number } | undefined>
  remove(id: number): Promise<void>
  onRemoved: { addListener(f: (id: number) => void): void }
}
/** One pending verification. `done` is true only after the server accepted the master password in this same unlocked session. */
export interface Verification { done: Promise<boolean>; close(): void }
export interface Verifier { ask(rp: string): Verification; onConnect(port: VerifyPort): void }

/** Opens the verify window, takes the password from it over its own port (never the page's port) and has the server check
 *  it (`pass.stepUp`). Closing the window, three wrong tries, a lock or a dropped port all end it as "not verified". */
export function createVerifier(pass: Pass, clock: UvClock, extId: string, pageUrl: (path: string) => string, win: WindowsLike, now = () => Date.now()): Verifier {
  interface Pending { rp: string; window: Promise<number | undefined>; settle(ok: boolean): void; port?: VerifyPort; epoch: number }
  const pending = new Map<string, Pending>()
  const page = pageUrl('vault.html')
  win.onRemoved.addListener((id) => { for (const p of [...pending.values()]) void p.window.then((w) => { if (w === id) p.settle(false) }) })
  pass.onLock(() => { for (const p of [...pending.values()]) p.settle(false) })
  return {
    ask(rp) {
      const nonce = b64u(crypto.getRandomValues(new Uint8Array(16)))
      let fin!: (ok: boolean) => void
      const done = new Promise<boolean>((r) => { fin = r })
      const window = win.create({ url: `${page}#verify=${nonce}`, type: 'popup', width: 420, height: 520, focused: true }).then((w) => w?.id, () => undefined)
      const p: Pending = { rp, window, epoch: clock.epoch(), settle(ok) {
        if (!pending.delete(nonce)) return
        fin(ok)
        try { p.port?.disconnect() } catch { /* closed */ }
        void window.then((id) => { if (id !== undefined) return win.remove(id) }).catch(() => { /* already closed */ })
      } }
      pending.set(nonce, p)
      void window.then((id) => { if (id === undefined) p.settle(false) })
      return { done, close: () => p.settle(false) }
    },
    onConnect(port) {
      const s = port.sender
      // Only our own vault page: a content script has the same extension id, but its sender URL is the web page's.
      if (s?.id !== extId || !s.url || s.url.split('#')[0] !== page) return port.disconnect()
      let p: Pending | undefined, nonce = '', tries = 0, busy = false
      port.onDisconnect.addListener(() => { if (p?.port === port) p.settle(false) })
      port.onMessage.addListener((m) => void (async () => {
        if (!p) {
          const want = m?.t === 'hello' && typeof m.nonce === 'string' ? pending.get(m.nonce) : undefined
          // The nonce is one-time (one port per verification) and the page must sit in the window opened for it.
          if (!want || s.tab?.windowId === undefined || s.tab.windowId !== (await want.window) || want.port || p) return port.disconnect()
          p = want; p.port = port; nonce = (m as { nonce: string }).nonce
          return port.postMessage({ t: 'ready', rp: p.rp })
        }
        if (m?.t !== 'secret' || typeof m.password !== 'string' || busy || pending.get(nonce) !== p) return // settled: nothing more is checked
        busy = true
        const ok = await pass.stepUp(m.password).then(() => true, () => false)
        busy = false
        if (ok) {
          // A lock while the server was checking: the proof belongs to a session that is gone.
          const same = clock.epoch() === p.epoch && (await pass.state()) === 'unlocked'
          if (same) { clock.mark(now()); try { port.postMessage({ t: 'ok' }) } catch { /* closed */ } }
          return p.settle(same)
        }
        if (++tries >= VERIFY_TRIES) return p.settle(false)
        try { port.postMessage({ t: 'wrong', left: VERIFY_TRIES - tries }) } catch { /* closed */ }
      })())
    },
  }
}

interface PortLike { name: string; sender?: chrome.runtime.MessageSender
  onMessage: { addListener(f: (m: PkIn | PkStart) => void): void }; onDisconnect: { addListener(f: () => void): void }; postMessage(m: PkOut): void; disconnect(): void }

/** The frame's origin as the browser reports it for the port (sender.origin, else sender.url); never tab.url (the top
 *  frame's URL, which is not this frame's) and never anything the page says. */
export function senderOrigin(s: Pick<chrome.runtime.MessageSender, 'origin' | 'url'>): string | undefined {
  try {
    const o = s.origin && s.origin !== 'null' ? s.origin : s.url ? new URL(s.url).origin : undefined
    return o && o !== 'null' ? o : undefined
  } catch { return undefined }
}

/** One request: validate sender, run the flow, answer, close. */
export async function runPasskey(pass: Pass, c: PasskeyProvider, extId: string, port: PortLike, clock: Pick<UvClock, 'at'> = { at: () => undefined }, now = () => Date.now(),
  /** Opens the verify window. Without one, a required and stale user verification declines. */ verify?: (rp: string) => Verification): Promise<void> {
  const s = port.sender
  const origin = s?.id === extId && s.frameId === 0 ? senderOrigin(s) : undefined
  const end = (m: PkOut) => { try { port.postMessage(m); port.disconnect() } catch { /* closed */ } }
  let closed = false
  const inbox: ((m: PkIn) => void)[] = []
  const answers: PkIn[] = []
  const next = () => new Promise<PkIn>((res, rej) => {
    const a = answers.shift()
    if (a) return res(a)
    inbox.push(res)
    if (closed) rej(new PasskeyDecline('closed'))
  })
  let start: PkStart | undefined
  let asking: Verification | undefined
  port.onDisconnect.addListener(() => { closed = true; asking?.close(); inbox.splice(0).forEach((f) => f({ t: 'cancel' })) })
  port.onMessage.addListener((m) => {
    if (!start) { start = m as PkStart; go().catch((e) => end({ t: 'decline', why: (e as Error).message })); return }
    const f = inbox.shift()
    if (f) f(m as PkIn); else answers.push(m as PkIn)
  })
  /** The honest user_verified flag. Recently unlocked: true. Stale and the site requires UV: the card offers "Verify in
   *  Beebeeb Pass", which opens the extension's own window; the password is typed there and checked by the server. Not
   *  verified (window closed, wrong three times, locked): decline, so the browser's own flow runs. Otherwise false. */
  async function verified(rp: string, uv: string | undefined): Promise<boolean> {
    const plan = uvPlan(uv, clock.at(), now())
    if (plan !== 'ask') return plan === 'verified'
    if (!verify) throw new PasskeyDecline('not verified')
    port.postMessage({ t: 'verify', rp })
    if ((await next()).t !== 'ok' || closed) throw new PasskeyDecline('declined')
    asking = verify(rp)
    const ok = await asking.done
    asking = undefined
    if (!ok) throw new PasskeyDecline('not verified')
    return true
  }
  async function go() {
    if (!origin || !start || (start.op !== 'create' && start.op !== 'get')) throw new PasskeyDecline('not a web page')
    // The wasm lacks the provider exports: do nothing at all (no prompt), so the page's own flow runs.
    if (!(await c.ready())) throw new PasskeyDecline('passkey provider not available')
    if ((await pass.state()) !== 'unlocked') throw new PasskeyDecline('locked')
    const store = passStore(pass)
    if (start.op === 'create') {
      if (!(await canSave(pass))) throw new PasskeyDecline('read only')
      const rp = start.req.rp.id ?? new URL(origin).hostname
      const { vault } = await precheckCreate(start.req, origin, c, store)
      port.postMessage({ t: 'confirm', rp, user: String(start.req.user?.name ?? ''), vault: vault.name })
      if ((await next()).t !== 'ok') throw new PasskeyDecline('declined')
      const uv = await verified(rp, start.req.userVerification)
      return end({ t: 'cred', cred: await createPasskey(start.req, origin, c, store, now(), uv, vault.id) })
    }
    const req = start.req
    const rpGet = req.rpId ?? new URL(origin).hostname
    const cred = await getPasskey(req, origin, c, store, async (matches) => {
      port.postMessage({ t: 'choose', rp: req.rpId ?? new URL(origin).hostname, options: matches.map((m) => ({ id: m.rec.id, user: m.rec.user_name, title: m.title })) })
      const a = await next()
      const rec = a.t === 'pick' ? matches.find((m) => m.rec.id === a.id)?.rec : undefined
      return rec
    }, () => verified(rpGet, req.userVerification))
    end({ t: 'cred', cred })
  }
}

let wasmReady: Promise<WasmPasskey> | undefined
const wasmPk = () => (wasmReady ??= (async () => {
  const mod = await import('../../crates/beebeeb-pass-wasm/pkg/beebeeb_pass_wasm.js')
  await mod.default({ module_or_path: chrome.runtime.getURL('beebeeb_pass_wasm_bg.wasm') })
  return mod as unknown as WasmPasskey
})())

/** Called once from background.ts. */
export function listenPasskeys(pass: Pass, off = passkeysOff()): void {
  if (off) return // Firefox: passkeys are off, no port listener and no verify window
  const clock = trackUnlocks(pass)
  const provider = wasmPasskeyProvider(wasmPk)
  const verifier = createVerifier(pass, clock, chrome.runtime.id, (p) => chrome.runtime.getURL(p), {
    create: (o) => chrome.windows.create(o), remove: (id) => chrome.windows.remove(id), onRemoved: chrome.windows.onRemoved,
  })
  chrome.runtime.onConnect.addListener((p) => {
    if (p.name === PASSKEY_PORT) void runPasskey(pass, provider, chrome.runtime.id, p as unknown as PortLike, clock, undefined, (rp) => verifier.ask(rp))
    else if (p.name === VERIFY_PORT) verifier.onConnect(p as unknown as VerifyPort)
  })
}
