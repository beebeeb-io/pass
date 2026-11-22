// A tiny relying party for the Pass extension e2e: Register / Sign in buttons that call navigator.credentials, and a server that
// (node:http: Playwright runs specs under Node, where there is no Bun.serve) verifies every ceremony with @simplewebauthn/server (independent of our code). http://localhost:5180, local only.
import { verifyAuthenticationResponse, verifyRegistrationResponse } from '@simplewebauthn/server'
import type { WebAuthnCredential } from '@simplewebauthn/server'
import { randomBytes } from 'node:crypto'
import { createServer, type IncomingMessage, type ServerResponse } from 'node:http'

export const RP_PORT = Number(process.env.PASS_RP_PORT ?? 5180)
export const RP_ORIGIN = `http://localhost:${RP_PORT}`
export const RP_ID = 'localhost'
export const RP_NAME = 'Pass Fixture RP'
export const USER_NAME = 'ada@fixture.test'

/** What the verifier said about one ceremony. */
export type Verdict = {
  kind: 'register' | 'signin'
  verified: boolean
  fmt?: string
  be?: boolean // credentialBackedUp (BS flag)
  multiDevice?: boolean // credentialDeviceType === 'multiDevice' (BE flag)
  counter?: number
  aaguid?: string
  error?: string
}
type Stored = WebAuthnCredential

const PAGE = `<!doctype html><meta charset=utf-8><title>RP fixture</title>
<button id=register>Register</button> <button id=signin>Sign in</button> <button id=signin-other>Sign in as example.com</button>
<pre id=out></pre>
<script>
;(() => { // own scope: the extension's MAIN-world bundle leaks globals (b64u, ...) into the page
const b64u = (b) => btoa(String.fromCharCode(...new Uint8Array(b))).replace(/\\+/g, '-').replace(/\\//g, '_').replace(/=+$/, '')
const unb64u = (s) => Uint8Array.from(atob(s.replace(/-/g, '+').replace(/_/g, '/')), (c) => c.charCodeAt(0))
const show = (o) => { document.getElementById('out').textContent = JSON.stringify(o) }
const post = async (path, body) => (await fetch(path, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) })).json()
async function challenge() { return (await (await fetch('/challenge')).json()).challenge }
document.getElementById('register').onclick = async () => {
  show({ pending: 'register' })
  try {
    const ch = await challenge()
    const c = await navigator.credentials.create({ publicKey: {
      rp: { id: 'localhost', name: ${JSON.stringify(RP_NAME)} }, user: { id: new TextEncoder().encode('user-1'), name: ${JSON.stringify(USER_NAME)}, displayName: 'Ada' },
      challenge: unb64u(ch), pubKeyCredParams: [{ type: 'public-key', alg: -7 }], attestation: 'none',
      authenticatorSelection: { residentKey: 'required', userVerification: 'required' }, timeout: 20000 } })
    const r = c.response
    show(await post('/verify/register', { challenge: ch, response: { id: c.id, rawId: b64u(c.rawId), type: c.type, clientExtensionResults: {},
      authenticatorAttachment: c.authenticatorAttachment, response: { clientDataJSON: b64u(r.clientDataJSON), attestationObject: b64u(r.attestationObject), transports: r.getTransports?.() ?? [] } } }))
  } catch (e) { show({ kind: 'register', verified: false, error: e.name + ': ' + e.message }) }
}
async function signin(rpId) {
  show({ pending: 'signin' })
  try {
    const ch = await challenge()
    const c = await navigator.credentials.get({ publicKey: { challenge: unb64u(ch), ...(rpId ? { rpId } : {}), userVerification: 'required', timeout: 20000 } })
    const r = c.response
    show(await post('/verify/signin', { challenge: ch, response: { id: c.id, rawId: b64u(c.rawId), type: c.type, clientExtensionResults: {},
      authenticatorAttachment: c.authenticatorAttachment, response: { clientDataJSON: b64u(r.clientDataJSON), authenticatorData: b64u(r.authenticatorData), signature: b64u(r.signature),
        userHandle: r.userHandle ? b64u(r.userHandle) : undefined } } }))
  } catch (e) { show({ kind: 'signin', verified: false, error: e.name + ': ' + e.message }) }
}
document.getElementById('signin').onclick = () => signin()
document.getElementById('signin-other').onclick = () => signin('example.com')
})()
</script>`

export type Rp = { origin: string; verdicts: Verdict[]; close: () => Promise<void> }

export function startRp(): Rp {
  const creds = new Map<string, Stored>()
  const live = new Set<string>() // issued, unused challenges
  const verdicts: Verdict[] = []
  const send = (res: ServerResponse, type: string, body: string, status = 200) => { res.writeHead(status, { 'content-type': type }); res.end(body) }
  const json = (res: ServerResponse, o: unknown) => send(res, 'application/json', JSON.stringify(o))
  const body = async (req: IncomingMessage) => { const c: Buffer[] = []; for await (const b of req) c.push(b as Buffer); return JSON.parse(Buffer.concat(c).toString() || '{}') }

  async function post(path: string, req: IncomingMessage): Promise<Verdict> {
    const { challenge, response } = (await body(req)) as { challenge: string; response: never }
    const kind = path.endsWith('register') ? 'register' : 'signin'
    if (!live.delete(challenge)) return { kind, verified: false, error: 'unknown challenge' }
    const common = { expectedChallenge: challenge, expectedOrigin: RP_ORIGIN, expectedRPID: RP_ID, requireUserVerification: true }
    try {
      if (kind === 'register') {
        const r = await verifyRegistrationResponse({ response, ...common })
        const i = r.registrationInfo
        if (r.verified && i) creds.set(i.credential.id, i.credential)
        return { kind, verified: r.verified, fmt: i?.fmt, be: i?.credentialBackedUp, multiDevice: i?.credentialDeviceType === 'multiDevice', counter: i?.credential.counter, aaguid: i?.aaguid }
      }
      const stored = creds.get((response as { id: string }).id)
      if (!stored) throw new Error('unknown credential')
      const r = await verifyAuthenticationResponse({ response, ...common, credential: stored })
      const i = r.authenticationInfo
      stored.counter = i.newCounter
      return { kind, verified: r.verified, be: i.credentialBackedUp, multiDevice: i.credentialDeviceType === 'multiDevice', counter: i.newCounter }
    } catch (e) {
      return { kind, verified: false, error: (e as Error).message }
    }
  }

  const server = createServer((req, res) => {
    void (async () => {
      const path = new URL(req.url ?? '/', RP_ORIGIN).pathname
      if (path === '/') return send(res, 'text/html; charset=utf-8', PAGE)
      if (path === '/challenge') {
        const c = randomBytes(32).toString('base64url')
        live.add(c)
        return json(res, { challenge: c })
      }
      if (req.method !== 'POST') return send(res, 'text/plain', 'not found', 404)
      const v = await post(path, req)
      verdicts.push(v)
      json(res, v)
    })().catch((e) => send(res, 'text/plain', String(e), 500))
  })
  server.listen(RP_PORT, '127.0.0.1')
  return { origin: RP_ORIGIN, verdicts, close: () => new Promise((r) => { server.closeAllConnections(); server.close(() => r()) }) }
}
