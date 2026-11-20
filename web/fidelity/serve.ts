// Builds this worktree's web into dist-<port> and serves it on that port, so a builder sees its own change.
// Localhost only. Prints `P=<port>` and keeps running (stop it by its PID).
//   bun run fidelity/serve.ts --port <n>|auto      auto = first free port in 5180-5189 (the API's PASS_ORIGINS allows those)
import { join } from 'node:path'
import { isLocal } from './lib.ts'

const arg = (n: string) => { const i = process.argv.indexOf(n); return i < 0 ? undefined : process.argv[i + 1] }
const web = join(import.meta.dir, '..')
const want = arg('--port') ?? 'auto'
const apiBase = (() => {
  const a = process.env.PASS_API_URL ?? `http://localhost:${process.env.PASS_PORT_API ?? 3001}`
  if (!isLocal(a)) throw new Error(`${a} is not a localhost API URL; refusing`)
  return a.replace(/\/$/, '')
})()

const free = async (p: number) => { try { const s = Bun.listen({ hostname: '127.0.0.1', port: p, socket: { data() {} } }); s.stop(true); return true } catch { return false } }
let port = 0
if (want === 'auto') { for (let p = 5180; p <= 5189 && !port; p++) if (await free(p)) port = p; if (!port) throw new Error('no free port in 5180-5189') }
else { port = Number(want); if (!Number.isInteger(port) || port < 1024 || port > 65535) throw new Error(`bad --port ${want}`); if (!(await free(port))) throw new Error(`port ${port} is busy`) }

const dist = `dist-${port}`
const env = { ...process.env, BB_DEV: '1', BB_API_URL: `${apiBase}/api`, PASS_WEB_DIST: dist, PASS_WEB_PORT: String(port) }
const b = Bun.spawnSync(['bun', 'run', 'build.ts'], { cwd: web, env, stdout: 'inherit', stderr: 'inherit' })
if (b.exitCode !== 0) { console.error('build failed'); process.exit(1) }
const srv = Bun.spawn(['bun', 'run', 'dev.ts'], { cwd: web, env, stdout: 'inherit', stderr: 'inherit' })
process.on('SIGTERM', () => { srv.kill(); process.exit(0) })
process.on('SIGINT', () => { srv.kill(); process.exit(0) })
for (let i = 0; i < 50; i++) { try { if ((await fetch(`http://localhost:${port}/`)).ok) break } catch {} await Bun.sleep(100) }
console.log(`P=${port}`)
await srv.exited
