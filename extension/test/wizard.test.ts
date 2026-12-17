import { expect, test } from 'bun:test'
import { readFileSync } from 'node:fs'
import { LAST, STEPS, clampStep, loadStep, resumeNote, setStepStore } from '../src/wizard/index.ts'
import { foundState, platformName, spaced } from '../src/wizard/desktop.ts'
import { signInError } from '../src/wizard/account.ts'

// Task 30: the rail, the resume note and the stored step. A wrong stored value must never strand the tab.
test('the rail has eight steps, 3 and 7 optional', () => {
  expect(STEPS.map((s) => s.name)).toEqual(['Welcome', 'Your account', 'Desktop app', 'Unlock', 'Toolbar', 'AutoFill', 'Import', 'Done'])
  expect(STEPS.filter((s) => s.optional).map((s) => s.n)).toEqual([3, 7])
})

test('the resume note names the step; a bad stored step falls back to 1', () => {
  expect(resumeNote(3)).toBe('Close this tab and come back any time. Setup resumes at step 3.')
  expect(clampStep(undefined)).toBe(1); expect(clampStep('4')).toBe(1); expect(clampStep(2.5)).toBe(1)
  expect(clampStep(0)).toBe(1); expect(clampStep(99)).toBe(LAST); expect(clampStep(6)).toBe(6)
})

test('closing the tab and reopening resumes at the stored step', async () => {
  setStepStore({ get: async () => 3, set: async () => {} })
  expect(await loadStep()).toBe(3)
  setStepStore({ get: async () => { throw new Error('no storage') }, set: async () => {} })
  expect(await loadStep()).toBe(1)
  setStepStore(undefined)
})

test('the pairing code is shown digit by digit; desktop found needs the host and a running app', () => {
  expect(spaced('4729')).toEqual(['4', '7', '2', '9']); expect(spaced('47 29')).toEqual(['4', '7', '2', '9'])
  expect(foundState(undefined)).toBe('not-found')
  expect(foundState({ host: false, app: 'open', paired: false })).toBe('not-found')
  expect(foundState({ host: true, app: 'closed', paired: false })).toBe('not-found')
  expect(foundState({ host: true, app: 'locked', paired: false })).toBe('found')
  expect(platformName('Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15)')).toBe('Mac'); expect(platformName('Windows NT 10.0')).toBe('Windows'); expect(platformName('X11; Linux')).toBe('Linux')
})

test('sign-in failures are said in plain words', () => {
  expect(signInError(new Error('invalid credentials'))).toBe('That email or password is not right.')
  expect(signInError(new Error('Failed to fetch'))).toMatch(/Cannot reach Beebeeb/)
  expect(signInError(new Error('not_enabled'))).toMatch(/not on this account/)
})

test('steps 4-8 are stubs that export step(w); vault.ts mounts #welcome; wizard.css has the 264px rail', () => {
  for (const f of ['unlock', 'toolbar', 'autofill', 'import', 'done']) expect(readFileSync(new URL('../src/wizard/' + f + '.ts', import.meta.url), 'utf8')).toMatch(/export function step\(w: WizardCtx\): HTMLElement/)
  expect(readFileSync(new URL('../src/vault.ts', import.meta.url), 'utf8')).toMatch(/location\.hash === '#welcome'\) mountWizard/)
  expect(readFileSync(new URL('../../ui/styles/wizard.css', import.meta.url), 'utf8')).toMatch(/\.wz-rail \{ width: 264px/)
})
