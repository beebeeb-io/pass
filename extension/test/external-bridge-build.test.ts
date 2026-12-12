import { expect, test } from 'bun:test'

// Content scripts are classic scripts: an export/import at top level is a SyntaxError in Firefox.
test('external-bridge.js builds as a classic script', async () => {
  const res = await Bun.build({ entrypoints: ['src/external-bridge.ts'], target: 'browser', format: 'iife', minify: false })
  expect(res.success).toBe(true)
  const code = await res.outputs[0].text()
  expect(code).not.toMatch(/^\s*(export|import)\b/m)
})
