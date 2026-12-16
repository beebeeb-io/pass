// Serves web/dist with the headers from nginx.conf, opens it in headless Chromium, clicks through the sign-in
// screen and reports every CSP / Trusted Types violation and console error. Exit 1 on any.
// Usage: bun run csp-check   (build first; BB_API_URL puts its origin into connect-src, like the dev server)
import '../fidelity/guard.ts'
import { chromium } from '@playwright/test'
import { existsSync } from 'node:fs'
import { join, normalize } from 'node:path'

const root = join(import.meta.dir, '..')
const dist = join(root, 'dist')
if (!existsSync(join(dist, 'index.html'))) {
  console.error('web/dist is missing: run `bun run build` first')
  process.exit(2)
}

// Server-level add_header lines of nginx.conf (the production header set).
const conf = await Bun.file(join(root, 'nginx.conf')).text()
const headers: Record<string, string> = {}
for (const m of conf.matchAll(/^\s*add_header\s+(\S+)\s+"([^"]*)"\s+always;/gm)) headers[m[1]!] = m[2]!
if (!headers['Content-Security-Policy']) {
  console.error('no Content-Security-Policy add_header found in nginx.conf')
  process.exit(2)
}
const apiUrl = process.env.BB_API_URL
if (apiUrl) {
  const origin = new URL(apiUrl).origin
  headers['Content-Security-Policy'] = headers['Content-Security-Policy'].replace(/connect-src [^;]*/, `connect-src 'self' ${origin} ${origin.replace(/^http/, 'ws')}`)
}

const server = Bun.serve({
  port: 0,
  async fetch(req) {
    const p = decodeURIComponent(new URL(req.url).pathname)
    const rel = normalize(p).replace(/^(\.\.[/\\])+/, '')
    let file = Bun.file(join(dist, rel))
    let immutable = /^\/(assets|fonts)\//.test(p)
    if (p === '/' || !(await file.exists())) {
      if (/^\/(assets|fonts)\//.test(p)) return new Response('not found', { status: 404 })
      file = Bun.file(join(dist, 'index.html'))
      immutable = false
    }
    const h = new Headers(headers)
    h.set('Cache-Control', immutable ? 'public, max-age=31536000, immutable' : 'no-store')
    h.set('Content-Type', file.name?.endsWith('.wasm') ? 'application/wasm' : file.type)
    return new Response(file, { headers: h })
  },
})

const problems: string[] = []
const browser = await chromium.launch()
try {
  const page = await browser.newPage()
  await page.addInitScript(() => {
    document.addEventListener('securitypolicyviolation', (e) => {
      console.error(`CSPVIOLATION ${e.violatedDirective} blocked=${e.blockedURI} src=${e.sourceFile}:${e.lineNumber} sample=${e.sample}`)
    })
  })
  page.on('console', (m) => {
    if (m.type() === 'error' && !/status of (401|404)/.test(m.text())) problems.push(`console: ${m.text()}`)
  })
  page.on('pageerror', (e) => problems.push(`pageerror: ${e.message}`))
  page.on('requestfailed', (r) => problems.push(`request failed: ${r.url()} ${r.failure()?.errorText ?? ''}`))

  // The API is not under test here: answer it ourselves (with CORS) so only CSP / script errors count.
  if (apiUrl) {
    await page.route(`${new URL(apiUrl).origin}/**`, (route) =>
      route.fulfill({ status: 401, contentType: 'application/json', headers: { 'access-control-allow-origin': '*', 'access-control-allow-headers': '*' }, body: '{"error":"csp-check"}' }),
    )
  }
  await page.goto(`http://localhost:${server.port}/`, { waitUntil: 'load' })
  await page.waitForTimeout(1500)
  // Click through the sign-in screen: type something, press the primary button.
  const email = page.locator('input[type=email], input[autocomplete=username], input[name=email]').first()
  if (await email.count()) await email.fill('csp-check@example.com')
  const pw = page.locator('input[type=password]').first()
  if (await pw.count()) await pw.fill('csp-check-not-a-real-password')
  const btn = page.locator('button[type=submit], button.primary, button:has-text("Sign in"), button:has-text("Continue")').first()
  if (await btn.count()) await btn.click().catch((e) => problems.push(`click: ${e.message}`))
  else problems.push('no sign-in button found')
  await page.waitForTimeout(2000)
} finally {
  await browser.close()
  server.stop(true)
}

// An unreachable API during the click-through is expected only when no local stack runs; it is reported as a
// request failure / console error above and counts, so run with the local stack (BB_API_URL) up.
if (problems.length) {
  console.error(`csp-check: ${problems.length} problem(s)`)
  for (const p of problems) console.error(` - ${p}`)
  process.exit(1)
}
console.log('csp-check: 0 violations')
