// Passkey provider, service-worker side. The content script talks to it over one short-lived port per request
// (`bb-passkey`); the page never talks to it. The origin comes from the browser's tab URL, never from the page.
// Flow: create → "save this passkey?" prompt → key from the crate; get → "choose a passkey" prompt → signature from the crate.
import type { Pass } from '../../ui/src/pass.ts'
import type { Item, PasskeyRecord } from '../../ui/src/pass/types.ts'
import { live } from './detect.ts'
import { PasskeyDecline, b64u, createPasskey, getPasskey, rpIdAllowed } from './passkeys.ts'
import type { CreateRequest, CredentialJSON, GetRequest, PasskeyCrypto, PasskeyStore } from './passkeys.ts'

export const PASSKEY_PORT = 'bb-passkey'

/** content → worker, first message on the port */
export type PkStart = { op: 'create'; req: CreateRequest } | { op: 'get'; req: GetRequest }
/** worker → content */
export type PkOut =
  | { t: 'confirm'; rp: string; user: string }
  | { t: 'choose'; rp: string; options: { id: string; user: string }[] }
  | { t: 'cred'; cred: CredentialJSON }
  | { t: 'decline'; why: string }
/** content → worker, the user's answer */
export type PkIn = { t: 'ok' } | { t: 'pick'; id: string } | { t: 'cancel' }

/** The crate's passkey exports. Keygen, ES256 signing and SHA-256 all live in Rust; this is what we expect of the wasm. */
export interface WasmPasskey {
  passkeyGenerate?: () => { pkcs8: string; x: Uint8Array; y: Uint8Array }
  passkeySign?: (pkcs8: string, data: Uint8Array) => Uint8Array
  passkeySha256?: (data: Uint8Array) => Uint8Array
}
/** Adapter wasm → PasskeyCrypto. A missing export declines (the page falls back to the platform) instead of crashing. */
export function wasmPasskeyCrypto(w: () => Promise<WasmPasskey>): PasskeyCrypto {
  const need = async <K extends keyof WasmPasskey>(k: K): Promise<NonNullable<WasmPasskey[K]>> => {
    const f = (await w())[k]
    if (!f) throw new PasskeyDecline(`passkey crypto missing from the wasm build (${k})`)
    return f as NonNullable<WasmPasskey[K]>
  }
  return {
    // Detected at runtime: every export the flow needs must exist, else the provider stays silent.
    ready: async () => { try { const m = await w(); return !!(m.passkeyGenerate && m.passkeySign && m.passkeySha256) } catch { return false } },
    generate: async () => (await need('passkeyGenerate'))(),
    sign: async (k, d) => (await need('passkeySign'))(k, d),
    sha256: async (d) => (await need('passkeySha256'))(d),
    random: (n) => crypto.getRandomValues(new Uint8Array(n)), // ids only; no key material
  }
}

/** Passkeys are items of type `passkey` carrying their records; trashed and archived ones are not offered. */
export function passStore(pass: Pass): PasskeyStore {
  return {
    async find(rpId) {
      const out: PasskeyRecord[] = []
      for (const v of await pass.vaults()) for (const r of await pass.items(v.id)) {
        if (r.item.type === 'passkey' && live(r.item)) out.push(...(r.item.passkeys ?? []).filter((p) => p.rp_id === rpId))
      }
      return out
    },
    async save(rec, title) {
      const v = (await pass.vaults())[0]
      if (!v) throw new Error('no vault to save into')
      const now = Date.now()
      const item: Item = { v: 2, type: 'passkey', title, urls: [`https://${rec.rp_id}`], notes: '', created: now, updated: now, tags: [], favorite: false,
        sections: [], fields: [{ id: 'user', name: 'Username', kind: 'text', value: rec.user_name }], passkeys: [rec] }
      await pass.createItem(v.id, item)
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
export async function runPasskey(pass: Pass, c: PasskeyCrypto, extId: string, port: PortLike): Promise<void> {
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
  async function go() {
    if (!origin || !start || (start.op !== 'create' && start.op !== 'get')) throw new PasskeyDecline('not a web page')
    // The wasm has no passkey exports yet: do nothing at all (no prompt), so the page's own flow runs.
    if (c.ready && !(await c.ready())) throw new PasskeyDecline('passkey crypto not available')
    if ((await pass.state()) !== 'unlocked') throw new PasskeyDecline('locked')
    const store = passStore(pass)
    if (start.op === 'create') {
      const rp = start.req.rp.id ?? new URL(origin).hostname
      if (!rpIdAllowed(rp, origin)) throw new PasskeyDecline('rp id does not match this site')
      port.postMessage({ t: 'confirm', rp, user: String(start.req.user?.name ?? '') })
      if ((await next()).t !== 'ok') throw new PasskeyDecline('declined')
      return end({ t: 'cred', cred: await createPasskey(start.req, origin, c, store) })
    }
    const req = start.req
    const cred = await getPasskey(req, origin, c, store, async (matches) => {
      port.postMessage({ t: 'choose', rp: req.rpId ?? new URL(origin).hostname, options: matches.map((r) => ({ id: r.id, user: r.user_name })) })
      const a = await next()
      return a.t === 'pick' ? matches.find((r) => r.id === a.id) : undefined
    })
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
  const crypto = wasmPasskeyCrypto(wasmPk)
  chrome.runtime.onConnect.addListener((p) => { if (p.name === PASSKEY_PORT) void runPasskey(pass, crypto, chrome.runtime.id, p as unknown as PortLike) })
}
