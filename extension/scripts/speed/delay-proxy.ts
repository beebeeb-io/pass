// Delay proxy for the speed measurement: :3101 -> :3001 with 50 ms each way (so a round trip costs 100 ms). Localhost only.
// HTTP: the request is held 50 ms before it goes upstream and the response 50 ms before it goes back. WebSocket upgrades are piped
// with the same delay per chunk (order kept). Counts HTTP requests and upgrades; GET http://127.0.0.1:3102/count answers
// {"requests":n,"upgrades":n} (the counter measure.mjs reads, never delayed).
//   bun run extension/scripts/speed/delay-proxy.ts            env: PROXY_PORT=3101 TARGET_PORT=3001 DELAY_MS=50
import http from 'node:http'
import net from 'node:net'

const PORT = Number(process.env.PROXY_PORT ?? 3101)
const TARGET = Number(process.env.TARGET_PORT ?? 3001)
const DELAY = Number(process.env.DELAY_MS ?? 50)
const wait = (fn: () => void) => void setTimeout(fn, DELAY)
const stats = { requests: 0, upgrades: 0 }

const server = http.createServer((req, res) => {
  stats.requests++
  const chunks: Buffer[] = []
  req.on('data', (c) => chunks.push(c))
  req.on('end', () => wait(() => {
    const up = http.request({ host: '127.0.0.1', port: TARGET, method: req.method, path: req.url, headers: req.headers }, (ur) => {
      const out: Buffer[] = []
      ur.on('data', (c) => out.push(c))
      ur.on('end', () => wait(() => { res.writeHead(ur.statusCode ?? 502, ur.headers); res.end(Buffer.concat(out)) }))
    })
    up.on('error', () => { res.writeHead(502); res.end() })
    up.end(Buffer.concat(chunks))
  }))
})
server.on('upgrade', (req, sock: net.Socket, head) => {
  stats.upgrades++
  const up = net.connect(TARGET, '127.0.0.1', () => {
    const lines = [`${req.method} ${req.url} HTTP/1.1`, ...Object.entries(req.headers).map(([k, v]) => `${k}: ${v}`), '', '']
    wait(() => { up.write(lines.join('\r\n')); if (head.length) up.write(head) })
  })
  const pipe = (from: net.Socket, to: net.Socket) => {
    from.on('data', (c) => wait(() => { if (!to.destroyed) to.write(c) }))
    from.on('close', () => wait(() => to.destroy()))
    from.on('error', () => to.destroy())
  }
  pipe(sock, up); pipe(up, sock)
})
server.listen(PORT, '127.0.0.1', () => console.log(`delay-proxy :${PORT} -> :${TARGET}, ${DELAY} ms each way, counter on :${PORT + 1}`))
http.createServer((_, res) => { res.setHeader('content-type', 'application/json'); res.end(JSON.stringify(stats)) }).listen(PORT + 1, '127.0.0.1')
