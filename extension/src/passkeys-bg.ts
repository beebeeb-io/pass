// Passkey provider, service-worker side. The content script talks to it over one short-lived port per request
// (`bb-passkey`); the page never talks to it. The origin comes from the browser's tab URL, never from the page.
// Flow: create → "save this passkey?" prompt → key from the crate; get → "choose a passkey" prompt → signature from the crate.
import type { Pass } from '../../ui/src/pass.ts'
import type { Item, PasskeyRecord } from '../../ui/src/pass/types.ts'
import { live } from './detect.ts'
import { PasskeyDecline, b64u, createPasskey, getPasskey, precheckCreate, uvPlan } from './passkeys.ts'
import type { CreateRequest, CredentialJSON, GetRequest, PasskeyMatch, PasskeyProvider, PasskeyStore } from './passkeys.ts'

export const PASSKEY_PORT = 'bb-passkey'

/** content → worker, first message on the port */
export type PkStart = { op: 'create'; req: CreateRequest } | { op: 'get'; req: GetRequest }
/** worker → content */
export type PkOut =
  | { t: 'confirm'; rp: string; user: string; vault: string }
  | { t: 'verify'; rp: string; wrong?: boolean }
  | { t: 'choose'; rp: string; options: { id: string; user: string; title: string }[] }
  | { t: 'cred'; cred: CredentialJSON }
  | { t: 'decline'; why: string }
/** content → worker, the user's answer */
export type PkIn = { t: 'ok' } | { t: 'secret'; password: string } | { t: 'pick'; id: string } | { t: 'cancel' }

/** The crate's provider exports (wasm). Names fixed by the epic. */
export interface WasmPasskey {
  passkeyProviderCreate?: (requestJson: string, origin: string, nowMs: number, userVerified: boolean) => { record: PasskeyRecord; credential: CredentialJSON }
  passkeyProviderGet?: (record: PasskeyRecord, requestJson: string, origin: string, userVerified: boolean) => CredentialJSON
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
    create: async (r, o, n, uv) => (await need('passkeyProviderCreate'))(r, o, n, uv),
    get: async (rec, r, o, uv) => (await need('passkeyProviderGet'))(rec, r, o, uv),
    rpIdAllowed: async (rp, o) => (await need('passkeyRpIdAllowed'))(rp, o),
  }
}

/** Passkeys are items of type `passkey` carrying their records; trashed and archived ones are not offered. */
export function passStore(pass: Pass): PasskeyStore {
  return {
    async find(rpId) {
      const out: PasskeyMatch[] = []
      for (const v of await pass.vaults()) for (const r of await pass.items(v.id)) {
        if (r.item.type === 'passkey' && live(r.item)) out.push(...(r.item.passkeys ?? []).filter((p) => p.rp_id === rpId).map((rec) => ({ rec, title: r.item.title })))
      }
      return out
    },
    async writable() {
      const v = (await pass.vaults()).find((x) => x.role === 'owner' || x.role === 'editor')
      return v && { id: v.id, name: v.name }
    },
    async save(vaultId, rec, title) {
      const now = Date.now()
      const item: Item = { v: 2, type: 'passkey', title, urls: [`https://${rec.rp_id}`], notes: '', created: now, updated: now, tags: [], favorite: false,
        sections: [], fields: [{ id: 'user', name: 'Username', kind: 'text', value: rec.user_name }], passkeys: [rec] }
      await pass.createItem(vaultId, item)
    },
  }
}

/** When the user last proved themselves to this session: a successful password, PIN or passkey unlock (or a verify card).
 *  In memory only; a lock or sign-out forgets it. The desktop-app handoff is not counted. */
export interface UvClock { at(): number | undefined; mark(now?: number): void }
const UNLOCKS = ['unlock', 'unlockWithPhrase', 'verifySecondFactor', 'unlockWithPin', 'passkeyUnlockFinish', 'unlockWithPasskey', 'signIn'] as const
export function trackUnlocks(pass: Pass): UvClock {
  let at: number | undefined
  const p = pass as unknown as Record<string, (...a: unknown[]) => Promise<unknown>>
  for (const k of UNLOCKS) {
    const f = p[k]; if (typeof f !== 'function') continue
    p[k] = async (...a) => { const r = await f.apply(pass, a); if (r !== 'second_factor') at = Date.now(); return r }
  }
  for (const k of ['lock', 'signOut']) {
    const f = p[k]; if (typeof f !== 'function') continue
    p[k] = async (...a) => { at = undefined; return f.apply(pass, a) }
  }
  return { at: () => at, mark: (n = Date.now()) => { at = n } }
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
export async function runPasskey(pass: Pass, c: PasskeyProvider, extId: string, port: PortLike, clock: UvClock = { at: () => undefined, mark() {} }, now = () => Date.now()): Promise<void> {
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
  port.onDisconnect.addListener(() => { closed = true; inbox.splice(0).forEach((f) => f({ t: 'cancel' })) })
  port.onMessage.addListener((m) => {
    if (!start) { start = m as PkStart; go().catch((e) => end({ t: 'decline', why: (e as Error).message })); return }
    const f = inbox.shift()
    if (f) f(m as PkIn); else answers.push(m as PkIn)
  })
  /** The honest user_verified flag. Recently unlocked: true. Stale and the site requires UV: ask for the master password
   *  (checked by the server, three tries). Otherwise false. */
  async function verified(rp: string, uv: string | undefined): Promise<boolean> {
    const plan = uvPlan(uv, clock.at(), now())
    if (plan !== 'ask') return plan === 'verified'
    for (let wrong = false, tries = 0; tries < 3; tries++, wrong = true) {
      port.postMessage({ t: 'verify', rp, wrong })
      const a = await next()
      if (a.t !== 'secret') throw new PasskeyDecline('declined')
      const ok = await pass.stepUp(a.password).then(() => true, () => false)
      if (ok) { clock.mark(now()); return true }
    }
    throw new PasskeyDecline('not verified')
  }
  async function go() {
    if (!origin || !start || (start.op !== 'create' && start.op !== 'get')) throw new PasskeyDecline('not a web page')
    // The wasm lacks the provider exports: do nothing at all (no prompt), so the page's own flow runs.
    if (!(await c.ready())) throw new PasskeyDecline('passkey provider not available')
    if ((await pass.state()) !== 'unlocked') throw new PasskeyDecline('locked')
    const store = passStore(pass)
    if (start.op === 'create') {
      const rp = start.req.rp.id ?? new URL(origin).hostname
      const { vault } = await precheckCreate(start.req, origin, c, store)
      port.postMessage({ t: 'confirm', rp, user: String(start.req.user?.name ?? ''), vault: vault.name })
      if ((await next()).t !== 'ok') throw new PasskeyDecline('declined')
      const uv = await verified(rp, start.req.userVerification)
      return end({ t: 'cred', cred: await createPasskey(start.req, origin, c, store, now(), uv) })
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
export function listenPasskeys(pass: Pass): void {
  const clock = trackUnlocks(pass)
  const provider = wasmPasskeyProvider(wasmPk)
  chrome.runtime.onConnect.addListener((p) => { if (p.name === PASSKEY_PORT) void runPasskey(pass, provider, chrome.runtime.id, p as unknown as PortLike, clock) })
}
