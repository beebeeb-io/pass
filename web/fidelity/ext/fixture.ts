// Fixture login and sign-up pages for the extension capture. Served on a localhost port 5181-5189 (5180 is the RP fixture),
// and also answered by the capture for a few https hosts through a route, so the extension sees a site that matches (or not) the seed items.
export const FIXTURE_HOSTS = { match: 'mail.example.com', fresh: 'fresh.example.com' } as const

const CSS = `body{font:15px system-ui,sans-serif;margin:0;background:#f4f3ef;color:#1d1c19}main{max-width:380px;margin:72px auto;background:#fff;border:1px solid #ddd9cf;border-radius:14px;padding:28px}
h1{font-size:20px;margin:0 0 4px}p{color:#6b675d;margin:0 0 18px}label{display:block;font-size:13px;margin:12px 0 4px}input{box-sizing:border-box;width:100%;padding:9px 10px;border:1px solid #cfcabd;border-radius:8px;font:inherit}
button{margin-top:18px;width:100%;padding:10px;border:0;border-radius:8px;background:#2b2a26;color:#fff;font:inherit;cursor:pointer}`

export function fixturePage(kind: 'login' | 'signup' | 'otp', host: string): string {
  if (kind === 'otp') return `<!doctype html><meta charset="utf-8"><title>Two-step check - ${host}</title><style>${CSS}</style>
<main><h1>Two-step check</h1><p>Enter the 6-digit code from your authenticator app.</p>
<form onsubmit="event.preventDefault()"><label for="otp">Code</label><input id="otp" name="otp" inputmode="numeric" autocomplete="one-time-code" maxlength="6">
<button type="submit">Verify</button></form></main>`
  const signup = kind === 'signup'
  return `<!doctype html><meta charset="utf-8"><title>${signup ? 'Create account' : 'Sign in'} - ${host}</title><style>${CSS}</style>
<main><h1>${signup ? 'Create your account' : 'Welcome back'}</h1><p>${host}</p>
<form onsubmit="event.preventDefault()" autocomplete="on">
<label for="username">Email or username</label><input id="username" name="username" autocomplete="username">
<label for="password">Password</label><input id="password" name="password" type="password" autocomplete="${signup ? 'new-password' : 'current-password'}">
<button type="submit">${signup ? 'Create account' : 'Sign in'}</button></form></main>`
}

/** Bun.serve on the first free port of 5181-5189. */
export function startFixture(): { url: string; stop: () => void } {
  for (let port = 5181; port <= 5189; port++) {
    try {
      const s = Bun.serve({ port, hostname: '127.0.0.1', fetch: (r) => new Response(fixturePage(new URL(r.url).pathname.includes('signup') ? 'signup' : 'login', 'localhost'), { headers: { 'content-type': 'text/html' } }) })
      return { url: `http://localhost:${port}`, stop: () => void s.stop(true) }
    } catch { /* port taken: try the next */ }
  }
  throw new Error('no free fixture port in 5181-5189')
}
