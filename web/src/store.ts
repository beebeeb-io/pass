// IndexedDB KV: db `bb-pass`, store `kv`. Holds email, the wasm-sealed key and settings. Never a token or a bare key.
import type { KV } from '../../extension/src/pass.ts'

const DB = 'bb-pass'
const STORE = 'kv'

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
      const out: Record<string, any> = {}
      for (const k of keys) {
        const v = await run('readonly', (s) => s.get(k))
        if (v !== undefined) out[k] = v
      }
      return out
    },
    async set(items) {
      await run('readwrite', (s) => { for (const [k, v] of Object.entries(items)) s.put(v, k) })
    },
    async remove(keys) {
      await run('readwrite', (s) => { for (const k of keys) s.delete(k) })
    },
    async keys() {
      return ((await run('readonly', (s) => s.getAllKeys())) ?? []).map(String)
    },
  }
}

export async function wipe(): Promise<void> {
  await run('readwrite', (s) => s.clear())
}
