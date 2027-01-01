import { expect, test } from 'bun:test'
import { CLIP_ALARM, CLIP_MS, createClipClear, createOffscreenOps } from '../src/clip-clear.ts'
// offscreen.ts registers a chrome.runtime listener when loaded. Another test file may already have set a chrome mock
// without runtime.onMessage (bun shares globalThis across files), so add the missing part instead of assuming none.
const g = globalThis as unknown as { chrome?: { runtime?: { onMessage?: unknown } } }
g.chrome ??= {}
g.chrome.runtime ??= {}
g.chrome.runtime.onMessage ??= { addListener() {} }
const { write: offscreenWrite } = await import('../src/offscreen.ts')

function setup(clipText: string | Error, canRead = true) {
  const mem: Record<string, unknown> = {}
  const alarms: Record<string, number> = {}
  let t = 1000
  const written: string[] = []
  const c = createClipClear({
    store: { get: async (k) => (k in mem ? { [k]: mem[k] } : {}), set: async (o) => void Object.assign(mem, o), remove: async (k) => void delete mem[k] },
    alarms: { create: (n, o) => void (alarms[n] = o.when), clear: (n) => void delete alarms[n] },
    clip: { readText: canRead ? async () => { if (clipText instanceof Error) throw clipText; return clipText } : undefined, writeText: async (s) => void written.push(s) },
    now: () => t,
  })
  return { c, mem, alarms, written, at: (n: number) => void (t = n) }
}

test('schedule stores the deadline and a hash, never the text, and arms the alarm', async () => {
  const s = setup('123456')
  await s.c.schedule('123456')
  expect(s.alarms[CLIP_ALARM]).toBe(1000 + CLIP_MS)
  expect(JSON.stringify(s.mem)).not.toContain('123456')
})
test('a non-secret copy arms nothing and drops the pending clear of an earlier secret', async () => {
  const s = setup('guus@beebeeb.io')
  await s.c.schedule('hunter2')
  await s.c.schedule('guus@beebeeb.io', false)
  expect(s.alarms[CLIP_ALARM]).toBeUndefined(); expect(s.mem.clip_clear).toBeUndefined()
  s.at(1000 + CLIP_MS); await s.c.run()
  expect(s.written).toEqual([])
  await s.c.schedule('482913', false); expect(s.mem.clip_clear).toBeUndefined()
})
test('the alarm past the deadline clears the clipboard when it is still ours', async () => {
  const s = setup('123456')
  await s.c.schedule('123456'); s.at(1000 + CLIP_MS); await s.c.run()
  expect(s.written).toEqual([''])
  expect(s.mem.clip_clear).toBeUndefined()
})
test('a wake past the deadline with no alarm clears too; unreadable clipboard clears', async () => {
  const s = setup(new Error('denied'))
  await s.c.schedule('x'); s.at(99999); await s.c.run()
  expect(s.written).toEqual([''])
})
test('someone else owns the clipboard: left alone; early wake re-arms; nothing stored: no-op', async () => {
  const s = setup('other')
  await s.c.schedule('123456'); s.at(1500); await s.c.run()
  expect(s.written).toEqual([]); expect(s.alarms[CLIP_ALARM]).toBe(1000 + CLIP_MS)
  s.at(1000 + CLIP_MS); await s.c.run()
  expect(s.written).toEqual([])
  await s.c.run(); expect(s.written).toEqual([])
})
test('a user copy after our write drops the clear (Firefox, cannot read): nothing written, alarm gone', async () => {
  const s = setup('x', false)
  await s.c.schedule('123456'); await s.c.userCopied(1005)
  expect(s.alarms[CLIP_ALARM]).toBeUndefined()
  s.at(1000 + CLIP_MS); await s.c.run()
  expect(s.written).toEqual([])
})
test('Firefox fill alone: cannot read, clears at the deadline', async () => {
  const s = setup('x', false)
  await s.c.schedule('123456'); s.at(1000 + CLIP_MS); await s.c.run()
  expect(s.written).toEqual([''])
})
test('a copy event from before our write does not cancel the clear', async () => {
  const s = setup('123456')
  await s.c.schedule('123456'); await s.c.userCopied(500)
  expect(s.alarms[CLIP_ALARM]).toBe(1000 + CLIP_MS)
})
test('Chrome path schedules an alarm (stored deadline), not a content timer', async () => {
  const src = await Bun.file(new URL('../src/content.ts', import.meta.url)).text()
  expect(src).not.toContain('30_000')
  expect(src).toContain("'copy'")
  const s = setup('123456'); await s.c.schedule('123456')
  expect(s.alarms[CLIP_ALARM]).toBe(1000 + CLIP_MS)
})

test('the empty clear goes through setData(\'\') on a one-shot copy listener over a selected space', () => {
  const calls: string[] = []
  let listener: ((e: unknown) => void) | undefined
  const box = { value: '', select: () => calls.push('select:' + box.value), remove: () => calls.push('remove') }
  const doc = {
    createElement: () => box, body: { append: () => undefined },
    addEventListener: (_t: string, f: (e: unknown) => void, o: { once?: boolean }) => { expect(o.once).toBe(true); listener = f },
    removeEventListener: () => { listener = undefined },
    execCommand: () => { listener?.({ clipboardData: { setData: (t: string, v: string) => calls.push(`set:${t}:${v}`) }, preventDefault: () => calls.push('prevent') }); return true },
  }
  expect(offscreenWrite('', doc as never)).toBe(true)
  expect(calls).toEqual(['select: ', 'set:text/plain:', 'prevent', 'remove'])
})
test('overlapping offscreen operations run one at a time and each closes the document', async () => {
  const log: string[] = []
  let open = false
  const ops = createOffscreenOps({
    has: async () => open, create: async () => { await Promise.resolve(); log.push('create'); open = true },
    close: async () => { log.push('close'); open = false },
    send: async (op, text) => { log.push('send:' + op + ':' + (text ?? '')); return { ok: true, text: 'r' } },
  })
  await Promise.all([ops('write', 'a'), ops('read'), ops('write', '')])
  expect(log).toEqual(['create', 'send:write:a', 'close', 'create', 'send:read:', 'close', 'create', 'send:write:', 'close'])
})
test('a failed offscreen operation does not block the next', async () => {
  let n = 0
  const ops = createOffscreenOps({ has: async () => true, create: async () => undefined, close: async () => undefined, send: async () => (n++ === 0 ? { ok: false } : { ok: true, text: 'x' }) })
  await expect(ops('read')).rejects.toThrow()
  expect(await ops('read')).toBe('x')
})
test('the Chrome manifest has offscreen and minimum_chrome_version but no clipboardRead', async () => {
  const src = await Bun.file(new URL('../build.ts', import.meta.url)).text()
  expect(src).not.toContain("'clipboardRead'")
  expect(src).toContain("manifest.permissions.push('offscreen')")
  expect(src).toContain("minimum_chrome_version = '116'")
})
test('credsInForm ignores hidden and invisible inputs', async () => {
  const src = await Bun.file(new URL('../src/content.ts', import.meta.url)).text()
  expect(src).toMatch(/if \(i === el \|\| i\.type === 'hidden' \|\| !visible\(i\)\) return false/)
})
