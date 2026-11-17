// Serves dist/ on :5175 (run `bun run build` first).
import { join } from 'node:path'
Bun.serve({
  port: 5175,
  async fetch(req) {
    const p = new URL(req.url).pathname
    const f = Bun.file(join('dist', p === '/' ? 'index.html' : p))
    return (await f.exists()) ? new Response(f) : new Response('not found', { status: 404 })
  },
})
console.log('http://localhost:5175')
