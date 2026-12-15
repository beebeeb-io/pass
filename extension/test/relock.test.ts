import { beforeEach, expect, test } from 'bun:test'
import { KEEPALIVE_ALARM, LOCK_ALARM, chromeEnv } from '../src/chrome-env.ts'

let alarms: Record<string, any>
beforeEach(() => {
  alarms = {}
  ;(globalThis as any).chrome = {
    alarms: {
      create: (n: string, i: any) => { alarms[n] = i },
      clear: (n: string) => { delete alarms[n] },
    },
    storage: { local: {} },
  }
})

test('scheduleLock(0) leaves no lock alarm but a keep-alive', () => {
  const env = chromeEnv()
  env.scheduleLock(15)
  expect(alarms[LOCK_ALARM]).toBeDefined()
  env.scheduleLock(0)
  expect(alarms[LOCK_ALARM]).toBeUndefined()
  expect(alarms[KEEPALIVE_ALARM]).toBeDefined()
})

test('scheduleLock(m>0) arms both; Chrome keep-alive is 0.5 min', () => {
  chromeEnv().scheduleLock(15)
  expect(alarms[LOCK_ALARM].delayInMinutes).toBe(15)
  expect(alarms[KEEPALIVE_ALARM].periodInMinutes).toBe(0.5)
})

test('Firefox keep-alive is 0.25 min', () => {
  ;(globalThis as any).location = { protocol: 'moz-extension:' }
  try {
    chromeEnv().scheduleLock(0)
    expect(alarms[KEEPALIVE_ALARM].periodInMinutes).toBe(0.25)
  } finally { delete (globalThis as any).location }
})

test('cancelLock (lock) clears both alarms', () => {
  const env = chromeEnv()
  env.scheduleLock(0)
  env.cancelLock()
  expect(alarms[LOCK_ALARM]).toBeUndefined()
  expect(alarms[KEEPALIVE_ALARM]).toBeUndefined()
})
