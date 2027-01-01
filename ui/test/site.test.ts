import { expect, test } from 'bun:test'
import { siteOf, isPublicSuffix, tier, savedHost } from '../src/site.ts'

test('siteOf: one owner, longest rule wins, exceptions and wildcards', () => {
  expect(siteOf('accounts.google.co.uk')).toBe('google.co.uk')
  expect(siteOf('github.com')).toBe('github.com')
  expect(siteOf('a.github.io')).toBe('a.github.io')
  expect(siteOf('github.io')).toBe(null)
  expect(siteOf('co.uk')).toBe(null)
  expect(siteOf('localhost')).toBe(null)
  expect(siteOf('127.0.0.1')).toBe(null)
  expect(siteOf('::1')).toBe(null)
  expect(siteOf('www.city.kobe.jp')).toBe('city.kobe.jp')
  expect(siteOf('www.city.kawasaki.jp')).toBe('city.kawasaki.jp')
  expect(siteOf('www.müller.de')).toBe('xn--mller-kva.de')
  expect(siteOf('xn--mller-kva.de')).toBe('xn--mller-kva.de')
})

test('isPublicSuffix', () => {
  expect(isPublicSuffix('co.uk')).toBe(true)
  expect(isPublicSuffix('github.io')).toBe(true)
  expect(isPublicSuffix('com')).toBe(false)
  expect(isPublicSuffix('localhost')).toBe(false)
  expect(isPublicSuffix('github.com')).toBe(false)
  expect(isPublicSuffix('127.0.0.1')).toBe(false)
})

test('savedHost strips www and wildcard', () => {
  expect(savedHost('https://www.github.com/login')).toBe('github.com')
  expect(savedHost('*.example.com')).toBe('example.com')
  expect(savedHost('example.com')).toBe('example.com')
  expect(savedHost('WWW.Example.COM.')).toBe('example.com')
})

test('tier: what fits and what does not', () => {
  expect(tier('github.com', 'https://www.github.com/login')).toBe('page')
  expect(tier('https://github.com/login', 'https://login.github.com/')).toBe('site')
  expect(tier('github.com', 'https://gist.github.com/')).toBe('site')
  expect(tier('github.com', 'https://github.io/')).toBe(null)
  expect(tier('a.github.io', 'https://b.github.io/')).toBe(null)
  expect(tier('bank.co.at', 'https://evil.co.at/')).toBe(null)
  expect(tier('amazon.de', 'https://amazon.com/')).toBe(null)
  expect(tier('github.com', 'https://github.com.evil.com/')).toBe(null)
  expect(tier('https://example.com', 'https://example.com.evil.io/')).toBe(null)
  expect(tier('github.com', 'https://notgithub.com/')).toBe(null)
  // A suffix saved as a site fits only itself; www.<suffix> is a different owner's page.
  expect(tier('github.io', 'https://github.io/')).toBe('page')
  expect(tier('github.io', 'https://b.github.io/')).toBe(null)
  expect(tier('www.github.io', 'https://github.io/')).toBe(null)
  expect(tier('github.io', 'https://www.github.io/')).toBe(null)
  expect(tier('www.github.io', 'https://www.github.io/')).toBe('page')
  expect(savedHost('https://www.github.io/x')).toBe('www.github.io')
})

test('tier: same host on another scheme or port, path steps', () => {
  expect(tier('github.com', 'http://github.com/')).toBe(null)
  expect(tier('http://localhost:3000', 'http://localhost:3000/')).toBe('page')
  expect(tier('http://localhost:3000', 'http://localhost:3001/')).toBe('host')
  expect(tier('localhost', 'http://localhost:3000/')).toBe('host')
  expect(tier('https://example.com/login', 'https://example.com/login/step')).toBe('page')
  expect(tier('https://example.com/login', 'https://example.com/login2')).toBe('host')
  expect(tier('https://example.com/login', 'https://example.com/')).toBe('host')
  // Plain http is never filled except on localhost.
  expect(tier('example.com', 'http://accounts.example.com/')).toBe(null)
  // androidapp://, android:// and iosapp:// name an app, not a website.
  expect(tier('androidapp://com.kraken.invest.app', 'https://invest.app/')).toBe(null)
  expect(tier('android://x==@com.binance.dev/', 'https://binance.dev/')).toBe(null)
})

test('tier: IPs, localhost and non-fillable pages', () => {
  expect(tier('https://192.168.1.1', 'https://192.168.1.1/login')).toBe('page')
  expect(tier('https://192.168.1.1', 'https://192.168.1.2/')).toBe(null)
  expect(tier('localhost', 'chrome://settings')).toBe(null)
  expect(tier('example.com', 'file:///tmp/page.html')).toBe(null)
})

test('tier: unicode and its xn-- form', () => {
  const xn = new URL('https://müller.de').hostname
  expect(xn).toBe('xn--mller-kva.de')
  expect(tier('müller.de', 'https://www.' + xn + '/')).toBe('page')
  expect(tier(xn, 'https://login.müller.de/')).toBe('site')
  expect(tier('müller.de', 'https://xn--mller-xyz.de/')).toBe(null)
})
