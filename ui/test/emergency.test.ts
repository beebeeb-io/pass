import { expect, test } from 'bun:test'
import { confirmWithSafety } from '../src/app/emergency.ts'
import { emergencyConfirm } from '../src/pass/emergency.ts'

const spy = () => { const calls: string[] = []; return { calls, pass: { emergencyConfirm: async (id: string) => { calls.push(id) } } } }

test('UI confirm is refused until the safety number was shown and marked as matching', async () => {
  for (const [seen, ok] of [[false, false], [false, true], [true, false]] as const) {
    const s = spy()
    await expect(confirmWithSafety(s.pass, 'g1', seen, ok)).rejects.toThrow()
    expect(s.calls).toEqual([])
  }
  const s = spy()
  await confirmWithSafety(s.pass, 'g1', true, true)
  expect(s.calls).toEqual(['g1'])
})

test('the pass layer refuses emergencyConfirm without the explicit match', async () => {
  const sent: string[] = []
  const core = { s: () => ({ emergencyConfirm: async (id: string) => { sent.push(id) } }) } as never
  await expect(emergencyConfirm(core, 'g1', false)).rejects.toThrow()
  await expect(emergencyConfirm(core, 'g1', undefined as never)).rejects.toThrow()
  expect(sent).toEqual([])
  await emergencyConfirm(core, 'g1', true)
  expect(sent).toEqual(['g1'])
})
