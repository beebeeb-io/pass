import { expect, test } from 'bun:test'
import { ICONS, iconData } from '../src/app/dom.ts'

const TAGS = ['path', 'rect', 'circle', 'line', 'polyline']

test('every icon is allow-listed [tag, attrs] data', () => {
  expect(Object.keys(ICONS).length).toBeGreaterThan(60)
  for (const [name, shapes] of Object.entries(ICONS)) {
    expect(Array.isArray(shapes) && shapes.length > 0).toBe(true)
    for (const [tag, attrs] of shapes) {
      expect(TAGS).toContain(tag)
      for (const v of Object.values(attrs)) {
        expect(typeof v).toBe('string')
        expect(/[<"]|javascript:/i.test(v)).toBe(false)
      }
    }
    expect(name.length).toBeGreaterThan(0)
  }
})

test('iconData only reads own keys', () => {
  for (const n of ['__proto__', 'constructor', 'toString', 'nope']) expect(iconData(n)).toBe(ICONS.dot!)
  expect(iconData('key')).toBe(ICONS.key!)
})

test('hl-* aliases resolve and no app file writes into ICONS', async () => {
  for (const n of ['hl-alert', 'hl-shield', 'hl-heart']) expect(iconData(n)).not.toBe(ICONS.dot!)
  const { readdirSync, readFileSync } = await import('node:fs')
  const dir = new URL('../src/app/', import.meta.url)
  for (const f of readdirSync(dir).filter((x) => x.endsWith('.ts') && x !== 'dom.ts'))
    expect(/Object\.assign\(\s*ICONS|ICONS\[[^\]]+\]\s*=[^=]/.test(readFileSync(new URL(f, dir), 'utf8'))).toBe(false)
})
