import { expect, test } from 'bun:test'
import { lockOnLeave } from '../src/immediate-lock.ts'

test('pagehide and a hidden tab send one leave signal each; blur does not', () => {
  const seen: Record<string, () => void> = {}
  const docL: Record<string, () => void> = {}
  ;(globalThis as any).document = { visibilityState: 'visible', addEventListener: (t: string, f: () => void) => { docL[t] = f } }
  let n = 0
  lockOnLeave(() => { n++ }, { addEventListener: (t, f) => { seen[t] = f } })
  expect(Object.keys(seen)).toEqual(['pagehide'])
  seen.pagehide(); expect(n).toBe(1)
  docL.visibilitychange(); expect(n).toBe(1) // still visible
  ;(globalThis as any).document.visibilityState = 'hidden'
  docL.visibilitychange(); expect(n).toBe(2)
  delete (globalThis as any).document
})
