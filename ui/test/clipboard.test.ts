import { expect, test } from 'bun:test'
import { createClipboard } from '../src/app/clipboard.ts'
import type { PassApi } from '../src/pass.ts'

function rig(secs = 90) {
  let now = 0
  let seq = 0
  const timers = new Map<number, { at: number; fn: () => void }>()
  const s = { secs, focus: true, clip: '', toasts: [] as string[], touched: 0 }
  const c = createClipboard({
    write: async (t) => { s.clip = t },
    hasFocus: () => s.focus,
    secs: () => s.secs,
    toast: (m) => s.toasts.push(m),
    setTimer: (fn, ms) => { timers.set(++seq, { at: now + ms, fn }); return seq },
    clearTimer: (t) => { timers.delete(t as number) },
  })
  const advance = async (sec: number) => {
    now += sec * 1000
    for (const [id, t] of [...timers]) if (t.at <= now) { timers.delete(id); t.fn() }
    await Promise.resolve(); await Promise.resolve()
  }
  const pass = { touch: () => { s.touched++ } } as unknown as PassApi
  return { c, s, advance, pass }
}

test('a non-secret copy is never cleared and stops the pending clear of an earlier secret', async () => {
  const { c, s, advance, pass } = rig(30)
  await c.copy(pass, 'hunter2', 'password')
  await advance(10)
  await c.copy(pass, 'guus@beebeeb.io', 'username', false)
  expect(s.toasts.at(-1)).toBe('Copied username')
  await advance(100); expect(s.clip).toBe('guus@beebeeb.io')
  await c.clearNow(); expect(s.clip).toBe('guus@beebeeb.io')
})

test('the default is 30 s and a copy is a secret unless said otherwise', async () => {
  const { DEFAULT_CLIP_SECS } = await import('../src/app/clipboard.ts')
  const { DEFAULT_CLIP_SECS: pass } = await import('../src/pass/settings.ts')
  expect(DEFAULT_CLIP_SECS).toBe(30); expect(pass).toBe(30)
  const r = rig(30)
  await r.c.copy(r.pass, 'x', 'y')
  await r.advance(30); expect(r.s.clip).toBe('')
})

test('clears after N seconds, toast says so, session touched', async () => {
  const { c, s, advance, pass } = rig(30)
  await c.copy(pass, 'hunter2', 'password')
  expect(s.toasts).toEqual(['Copied password, clears in 30 s'])
  expect(s.touched).toBe(1)
  await advance(29); expect(s.clip).toBe('hunter2')
  await advance(1); expect(s.clip).toBe('')
})

test('a newer copy restarts the timer', async () => {
  const { c, s, advance, pass } = rig(30)
  await c.copy(pass, 'a', 'x')
  await advance(20)
  await c.copy(pass, 'b', 'x')
  await advance(20); expect(s.clip).toBe('b')
  await advance(10); expect(s.clip).toBe('')
})

test('0 never clears', async () => {
  const { c, s, advance, pass } = rig(0)
  await c.copy(pass, 'a', 'x')
  expect(s.toasts).toEqual(['Copied x'])
  await advance(100000); expect(s.clip).toBe('a')
})

test('no clear without focus, also not on lock', async () => {
  const { c, s, advance, pass } = rig(30)
  await c.copy(pass, 'a', 'x')
  s.focus = false
  await advance(30); expect(s.clip).toBe('a')
  await c.clearNow(); expect(s.clip).toBe('a')
  s.focus = true
  await c.clearNow(); expect(s.clip).toBe('')
})

test('clearNow does nothing if this page never wrote', async () => {
  const { c, s } = rig()
  s.clip = 'foreign'
  await c.clearNow(); expect(s.clip).toBe('foreign')
})
