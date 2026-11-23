import { expect, test } from 'bun:test'
import { leaveGuard } from '../src/app/shell.ts'

test('navigation runs at once when no editor is open', () => {
  const seen: string[] = []
  leaveGuard((x: string) => void seen.push(x), () => false, async () => { throw new Error('asked') })('a')
  expect(seen).toEqual(['a'])
})
test('with an editor open, navigation waits for the leave check: stay drops it, leave runs it', async () => {
  const seen: string[] = []
  let answer = false
  const go = leaveGuard((x: string) => void seen.push(x), () => true, async () => answer)
  go('stay'); await Promise.resolve(); await Promise.resolve()
  expect(seen).toEqual([])
  answer = true
  go('leave'); await Promise.resolve(); await Promise.resolve()
  expect(seen).toEqual(['leave'])
})
