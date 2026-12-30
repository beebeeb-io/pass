import { expect, test } from 'bun:test'
import { readdirSync, readFileSync } from 'node:fs'
import { ago, capCount, dayLabel, recentTag, siteOf, JUST_ADDED_MS } from '../src/popup/format.ts'

// Task 21: popup.ts is the entry only; every screen has its own file with screen(root, v); the list's words are pure functions.
const dir = new URL('../src/popup/', import.meta.url)

test('popup.ts is the entry only and every screen file exports screen(root, v)', () => {
  expect(readFileSync(new URL('../src/popup.ts', import.meta.url), 'utf8').split('\n').length).toBeLessThan(20)
  const files = readdirSync(dir)
  for (const f of ['router.ts', 'home.ts', 'menu.ts', 'vaults.ts', 'item.ts', 'edit.ts', 'generator.ts', 'lock.ts', 'auth.ts']) expect(files).toContain(f)
  for (const f of ['home.ts', 'menu.ts', 'vaults.ts', 'item.ts', 'edit.ts', 'generator.ts', 'lock.ts', 'auth.ts']) {
    expect(readFileSync(new URL(f, dir), 'utf8')).toMatch(/export async function screen\(\w+: HTMLElement, \w+: PopupView\): Promise<void>/)
  }
  expect(readFileSync(new URL('router.ts', dir), 'utf8')).toMatch(/export async function go\(v: PopupView\): Promise<void>/)
})

test('the health count is capped at 99+', () => {
  expect(capCount(0)).toBe('0'); expect(capCount(99)).toBe('99'); expect(capCount(100)).toBe('99+'); expect(capCount(1243)).toBe('99+')
})

test('Recent says Added just now for a new, unused item; the Recent tab says how long ago it was used', () => {
  const now = 10_000_000_000
  expect(recentTag(now - 1000, 0, false, now)).toBe('Added just now')
  expect(recentTag(now - JUST_ADDED_MS - 1, 0, false, now)).toBeUndefined()
  expect(recentTag(now - 1000, now - 1000, false, now)).toBe('Added just now') // used at the moment of creation (a save-and-fill)
  expect(recentTag(now - 5 * JUST_ADDED_MS, now - 12 * 60_000, true, now)).toBe('Used 12 min ago')
  expect(recentTag(now - 5 * JUST_ADDED_MS, now - 12 * 60_000, false, now)).toBeUndefined()
  expect(ago(now - 2 * 3600_000, now)).toBe('2 h ago')
  expect(ago(now - 10_000, now)).toBe('just now')
})

test('day sections and the site of a tab', () => {
  const now = new Date(2026, 11, 15, 14, 0).getTime()
  expect(dayLabel(new Date(2026, 11, 15, 9, 0).getTime(), now)).toBe('Today')
  expect(dayLabel(new Date(2026, 11, 14, 23, 0).getTime(), now)).toBe('Yesterday')
  expect(dayLabel(new Date(2026, 11, 10).getTime(), now)).toBe('Earlier')
  expect(siteOf('https://www.tidewell.dev/login')).toBe('tidewell.dev')
  expect(siteOf('chrome://extensions')).toBe('')
  expect(siteOf('')).toBe('')
})

test('without a vault the plan is asked first, then the invites', () => {
  const home = readFileSync(new URL('home.ts', dir), 'utf8')
  const page = home.slice(home.indexOf('if (!vr.v.length) {'))
  const at = (s: string) => { const i = page.indexOf(s); expect(i).toBeGreaterThan(-1); return i }
  expect(at('await freshPlan()')).toBeLessThan(at('canAdd()'))
  expect(at('canAdd()')).toBeLessThan(at('pass.invites(true)'))
})
