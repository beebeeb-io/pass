// IndexedDB KV: db `bb-pass`, store `kv`. Holds email, the wasm-sealed key and settings. Never a token or a bare key.
import type { KV } from '../../ui/src/pass.ts'

const DB = 'bb-pass'
const STORE = 'kv'

export const SETTINGS = ['autoLockMin', 'theme', 'lang', 'clipSecs', 'neverOffer', 'autofill', 'extOffer', 'siteIcons', 'lockOnSleep'] as const
const KEYS = new Set<string>(['email', 'device_id', 'sealed', 'session', 'pin', 'passkey', 'snapshot', 'plan', 'revoke', 'peers', 'ended', 'offer_snooze', 'send_items', 'inviteEmails', 'emergencyEmails', 'trash_watch', ...SETTINGS])

/** Only the epic's keys may touch IndexedDB, so a bare token or key cannot be stored by mistake. */
export function allowed(k: string): boolean {
  return KEYS.has(k)
}
/** Old plaintext `recent:<vault>` id lists: never written now, but sign-out still removes them (keep for one release). */
const legacy = (k: string) => k.startsWith('recent:') && k.length > 7
function checkKeys(ks: string[], removing = false): void {
  for (const k of ks) if (!allowed(k) && !(removing && legacy(k))) throw new Error(`store: key not allowed: ${k}`)
}

/** Reads several stored values with one connection and one transaction; only keys that hold something come back. */
export async function check(keys: string[]): Promise<Record<string, any>> {
  checkKeys(keys)
  const db = await open()
  try {
    return await new Promise<Record<string, any>>((res, rej) => {
      const out: Record<string, any> = {}
      const tx = db.transaction(STORE, 'readonly')
      const s = tx.objectStore(STORE)
      for (const k of keys) {
        const req = s.get(k)
        req.onsuccess = () => { if (req.result !== undefined) out[k] = req.result }
      }
      tx.oncomplete = () => res(out)
      tx.onerror = () => rej(tx.error)
      tx.onabort = () => rej(tx.error)
    })
  } finally {
    db.close()
  }
}

function open(): Promise<IDBDatabase> {
  return new Promise((res, rej) => {
    const r = indexedDB.open(DB, 1)
    r.onupgradeneeded = () => r.result.createObjectStore(STORE)
    r.onsuccess = () => res(r.result)
    r.onerror = () => rej(r.error)
  })
}

async function run<T>(mode: IDBTransactionMode, f: (s: IDBObjectStore) => IDBRequest<T> | void): Promise<T | undefined> {
  const db = await open()
  try {
    return await new Promise<T | undefined>((res, rej) => {
      const tx = db.transaction(STORE, mode)
      const req = f(tx.objectStore(STORE))
      tx.oncomplete = () => res(req ? req.result : undefined)
      tx.onerror = () => rej(tx.error)
      tx.onabort = () => rej(tx.error)
    })
  } finally {
    db.close()
  }
}

export function idbKV(): KV {
  return {
    async get(keys) {
      return await check(keys)
    },
    async set(items) {
      checkKeys(Object.keys(items))
      await run('readwrite', (s) => { for (const [k, v] of Object.entries(items)) s.put(v, k) })
    },
    async remove(keys) {
      checkKeys(keys, true)
      await run('readwrite', (s) => { for (const k of keys) s.delete(k) })
    },
    async keys() {
      return ((await run('readonly', (s) => s.getAllKeys())) ?? []).map(String)
    },
  }
}

/** Deletes the whole database. */
export function wipe(): Promise<void> {
  return new Promise((res, rej) => {
    const r = indexedDB.deleteDatabase(DB)
    r.onsuccess = () => res()
    r.onerror = () => rej(r.error)
    r.onblocked = () => res() // other connections close right after use; the delete completes when they do
  })
}

/** Removes every key except the settings. */
export async function wipeKeys(): Promise<void> {
  const keep = new Set<string>(SETTINGS)
  await run('readwrite', (s) => {
    const r = s.openKeyCursor()
    r.onsuccess = () => {
      const c = r.result
      if (!c) return
      if (!keep.has(String(c.key))) s.delete(c.key)
      c.continue()
    }
  })
}
