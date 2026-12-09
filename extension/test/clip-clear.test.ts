import { expect, test } from 'bun:test'
import { CLIP_ALARM, CLIP_MS, createClipClear } from '../src/clip-clear.ts'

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
