import { expect, test } from 'bun:test'
import { cardLabel, fmtExpiry, isExpired, maskDots, isSecret, ringOffset, safeHref } from '../src/app/item.ts'

test('only http(s) websites become links', () => {
  for (const bad of ['javascript:alert(1)', 'JaVaScRiPt:alert(1)', ' javascript:alert(1)', 'java\nscript:alert(1)', 'data:text/html,<b>x</b>', 'vbscript:x',
    'file:///etc/passwd', 'ftp://example.com', 'mailto:a@b.c', 'ssh://host', 'blob:https://x/1', 'chrome://settings', 'about:blank', '', '   ', 'https://', 'http://a b.c', '//evil.com/x"onclick=1']) {
    expect(safeHref(bad)).toBeUndefined()
  }
})

test('http, https and bare hosts link, always to http(s)', () => {
  expect(safeHref('https://example.com/a?b=1')).toBe('https://example.com/a?b=1')
  expect(safeHref('HTTP://Example.com')).toBe('http://example.com/')
  expect(safeHref('crm.northwind.studio')).toBe('https://crm.northwind.studio/')
  expect(safeHref('localhost:3000/x')).toBe('https://localhost:3000/x')
  for (const ok of ['https://a.b', 'a.b/c', 'a.b:8080']) expect(safeHref(ok)!.startsWith('http')).toBe(true)
})

test('totp ring empties as the period runs out', () => {
  const c = 100
  expect(ringOffset(30, 30, c)).toBe(0)
  expect(ringOffset(15, 30, c)).toBe(50)
  expect(ringOffset(0, 30, c)).toBe(100)
  expect(ringOffset(99, 30, c)).toBe(0)
  expect(ringOffset(-3, 30, c)).toBe(100)
})

test('secret kinds and expiry', () => {
  expect(isSecret({ kind: 'hidden' })).toBe(true)
  expect(isSecret({ kind: 'ssh_private' })).toBe(true)
  expect(isSecret({ kind: 'pin' })).toBe(true)
  expect(isSecret({ kind: 'text' })).toBe(false)
  expect(isExpired('2020-01-01', Date.parse('2026-01-01'))).toBe(true)
  expect(isExpired('2030-01-01', Date.parse('2026-01-01'))).toBe(false)
  expect(isExpired(undefined)).toBe(false)
})

test('card masks and expiry', () => {
  expect(maskDots('abc')).toBe('•••')
  expect(maskDots('x'.repeat(40)).length).toBe(16)
  expect(fmtExpiry('2028-09')).toBe('09/28')
  expect(cardLabel('CVC')).toBe('Security code')
})
