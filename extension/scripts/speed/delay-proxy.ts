// Delay proxy for the speed measurement: :3101 -> :3001 with 50 ms each way (so a round trip costs 100 ms). Localhost only.
// HTTP: the request is held 50 ms before it goes upstream and the response 50 ms before it goes back. WebSocket upgrades are piped
// with the same delay per chunk (order kept). Counts HTTP requests and upgrades; GET http://127.0.0.1:3102/count answers
// {"requests":n,"upgrades":n,"log":[{t,req}]} (the counter measure.mjs reads, never delayed).
//   bun run extension/scripts/speed/delay-proxy.ts            env: PROXY_PORT=3101 TARGET_PORT=3001 DELAY_MS=50
import http from 'node:http'
import net from 'node:net'

const PORT = Number(process.env.PROXY_PORT ?? 3101)
const TARGET = Number(process.env.TARGET_PORT ?? 3001)
const DELAY = Number(process.env.DELAY_MS ?? 50)
const wait = (fn: () => void) => void setTimeout(fn, DELAY)
// The local API's CORS list holds the Chrome extension's pinned origin only; a Firefox build runs from moz-extension://<uuid> and its host
// permission is not always granted to a temporary add-on, so the proxy gives that one origin the CORS answers (preflight included). Nothing else changes.
const cors = (req: http.IncomingMessage): Record<string, string> => {
  const o = req.headers.origin
  if (typeof o !== 'string' || !o.startsWith('moz-extension://')) return {}
  return { 'access-control-allow-origin': o, 'access-control-allow-methods': 'GET,POST,PUT,PATCH,DELETE,OPTIONS', 'access-control-allow-headers': String(req.headers['access-control-request-headers'] ?? '*'),
    'access-control-allow-credentials': 'true', 'access-control-max-age': '3600', 'access-control-expose-headers': '*', vary: 'origin' }
}
// The API's origin check (403) only knows the pinned Chrome origin: a Firefox request goes upstream wearing it (the browser still sees its own origin in the CORS answer).
const CHROME_ORIGIN = process.env.UPSTREAM_ORIGIN ?? 'chrome-extension://jakpgmdokgefemkokciimljinncamiej'
const upstreamHeaders = (h: http.IncomingHttpHeaders): http.IncomingHttpHeaders => (typeof h.origin === 'string' && h.origin.startsWith('moz-extension://') ? { ...h, origin: CHROME_ORIGIN } : h)
const stats = { requests: 0, upgrades: 0 }
const log: { t: number; req: string }[] = [] // arrival time (epoch ms) of the last 300 requests

const server = http.createServer((req, res) => {
  stats.requests++
  log.push({ t: Date.now(), req: `${req.method} ${req.url}` }); if (log.length > 300) log.shift()
  if (process.env.PROXY_LOG) console.log(req.method, req.url, req.headers.origin ?? '')
  const chunks: Buffer[] = []
  req.on('data', (c) => chunks.push(c))
  req.on('end', () => wait(() => {
    if (req.method === 'OPTIONS' && cors(req)['access-control-allow-origin']) return wait(() => { res.writeHead(204, cors(req)); res.end() })
    const up = http.request({ host: '127.0.0.1', port: TARGET, method: req.method, path: req.url, headers: upstreamHeaders(req.headers) }, (ur) => {
      const out: Buffer[] = []
      ur.on('data', (c) => out.push(c))
      ur.on('end', () => wait(() => {
        if (process.env.PROXY_LOG) console.log('  ->', ur.statusCode, ur.headers['content-type'] ?? '', Buffer.concat(out).length, 'bytes')
        const body = Buffer.concat(out)
        const h: http.OutgoingHttpHeaders = { ...ur.headers, ...cors(req), 'content-length': body.length }
        for (const k of ['transfer-encoding', 'connection', 'keep-alive']) delete h[k] // the body is buffered: one length, no chunking
        res.writeHead(ur.statusCode ?? 502, h); res.end(body)
      }))
    })
    up.on('error', (e) => { if (process.env.PROXY_LOG) console.log('  upstream error', String(e)); res.writeHead(502); res.end() })
    up.end(Buffer.concat(chunks))
  }))
})
server.on('upgrade', (req, sock: net.Socket, head) => {
  stats.upgrades++
  const up = net.connect(TARGET, '127.0.0.1', () => {
    const lines = [`${req.method} ${req.url} HTTP/1.1`, ...Object.entries(upstreamHeaders(req.headers)).map(([k, v]) => `${k}: ${v}`), '', '']
    wait(() => { up.write(lines.join('\r\n')); if (head.length) up.write(head) })
  })
  const pipe = (from: net.Socket, to: net.Socket) => {
    from.on('data', (c) => wait(() => { if (!to.destroyed) to.write(c) }))
    from.on('close', () => wait(() => to.destroy()))
    from.on('error', () => to.destroy())
  }
  pipe(sock, up); pipe(up, sock)
})
server.keepAliveTimeout = 65_000 // a browser reuses idle connections; Node's 5 s default closes one just as a request goes out on it
server.headersTimeout = 66_000
server.listen(PORT, '127.0.0.1', () => console.log(`delay-proxy :${PORT} -> :${TARGET}, ${DELAY} ms each way, counter on :${PORT + 1}`))
http.createServer((_, res) => { res.setHeader('content-type', 'application/json'); res.end(JSON.stringify({ ...stats, log })) }).listen(PORT + 1, '127.0.0.1')
