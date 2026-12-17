// Serves dist/ (PASS_WEB_DIST) on :5175 (PASS_WEB_PORT) (run `bun run build` first) with the headers of nginx.conf; connect-src is the origin of
// BB_API_URL. Any path that is not a file falls back to index.html (/s/<id> Send viewer).
import { join, normalize } from 'node:path'
const conf = await Bun.file(join(import.meta.dir, 'nginx.conf')).text()
const headers: Record<string, string> = {}
for (const m of conf.matchAll(/^\s*add_header\s+(\S+)\s+"([^"]*)"\s+always;/gm)) headers[m[1]!] = m[2]!
const api = process.env.BB_API_URL ?? ''
if (!api || !/^https?:\/\/(localhost|127\.0\.0\.1|\[::1\])([:/]|$)/.test(api) && !(process.env.BB_LOCAL_HOSTS ?? '').split(',').filter(Boolean).includes(new URL(api).hostname)) throw new Error(`dev server needs a local BB_API_URL (got "${api}")`)
headers['Content-Security-Policy'] = headers['Content-Security-Policy']!.replace(/connect-src [^;]*/, `connect-src 'self' ${new URL(api).origin} ${new URL(api).origin.replace(/^http/, 'ws')}`)
delete headers['Strict-Transport-Security'] // plain http on localhost
const dist = join(import.meta.dir, process.env.PASS_WEB_DIST ?? 'dist')
const port = Number(process.env.PASS_WEB_PORT ?? 5175)

Bun.serve({
  port,
  async fetch(req) {
    const p = decodeURIComponent(new URL(req.url).pathname)
    const rel = normalize(p).replace(/^(\.\.[/\\])+/, '')
    const static_ = /^\/(assets|fonts)\//.test(p)
    let file = Bun.file(join(dist, rel))
    if (p === '/' || !(await file.exists()) || (await file.stat()).isDirectory()) {
      if (static_) return new Response('not found', { status: 404 })
      file = Bun.file(join(dist, 'index.html'))
    }
    const h = new Headers(headers)
    h.set('Cache-Control', file.name?.endsWith('index.html') || !static_ ? 'no-store' : 'public, max-age=31536000, immutable')
    h.set('Content-Type', file.name?.endsWith('.wasm') ? 'application/wasm' : file.type)
    return new Response(file, { headers: h })
  },
})
console.log(`http://localhost:${port}`)
