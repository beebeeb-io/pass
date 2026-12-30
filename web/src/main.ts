import { mountApp } from '../../ui/src/app/app.ts'
import { typing } from '../../ui/src/app/editor.ts'
import { THEME_MIRROR } from '../../ui/src/app/settings.ts'
import { sendViewer } from '../../ui/src/app/send.ts'
import { setLocale } from '../../ui/src/i18n.ts'
import { Pass } from '../../ui/src/pass.ts'
import type { PassCore } from '../../ui/src/pass/core.ts'
import { dropWithoutPersist } from '../../ui/src/pass/lock.ts'
import { clearSiteIcons } from '../../ui/src/app/icons.ts'
import { webEnv } from './env.ts'
import { extension } from './ext.ts'

const root = document.getElementById('app')!
const send = /^\/s\/([^/]+)\/?$/.exec(location.pathname)

async function applySettings(pass: Pass): Promise<void> {
  try {
    let theme = await pass.getSetting('theme')
    // the click wrote this synchronously; if the KV write was cut off by a reload, the mirror is the newer choice
    let mirror: string | null = null
    try { mirror = localStorage.getItem(THEME_MIRROR) } catch { /* no storage */ }
    if ((mirror === 'light' || mirror === 'dark' || mirror === 'system') && mirror !== theme) {
      theme = mirror
      void pass.setSetting('theme', theme).catch(() => undefined)
    }
    if (theme === 'light' || theme === 'dark') document.documentElement.dataset.theme = theme
    else delete document.documentElement.dataset.theme
    setLocale((await pass.getSetting('lang')) || 'en')
  } catch { /* settings are cosmetic; the defaults stay */ }
}

if (send) {
  // A Send link: no session, no KV. The key after # never leaves the page.
  const key = location.hash.slice(1)
  history.replaceState(null, '', location.pathname)
  const pass = new Pass(webEnv())
  void sendViewer(root, key, (id, k, pw) => pass.sendOpen(id, k, pw))
} else {
  // The session lives in page memory only; the sealed key and session in KV are what a reload resumes from
  // (mountApp shows the lock screen when both exist, else sign-in). Lock keeps them; only sign-out wipes.
  let app: { render(): Promise<void> } | undefined
  const redraw = () => { void app?.render() }
  const env = webEnv(
    () => { void rawLock().then(redraw) }, // idle timer or another tab locked
    () => { dropWithoutPersist((pass as unknown as { core: PassCore }).core); redraw() }, // another tab signed out: drop the memory session, write nothing (its KV wipe must stay)
    () => { void pass.state().then((s) => { if (s !== 'unlocked') redraw() }) }, // another tab unlocked: refresh the lock screen, never an open vault with something typed in it
    typing, // another tab asks before a sign-out
  )
  const pass: Pass = new Pass(env)
  pass.onLock(() => { void clearSiteIcons() }) // site icons are session memory: gone with every lock and sign-out (also one seen from another tab)
  const rawLock = pass.lock.bind(pass)
  // Tell the other tabs about what this tab does (the receivers call rawLock, so no echo).
  pass.lock = async () => { await rawLock(); env.tabs.lock() }
  // signOut broadcasts through env.broadcast (core's sign-out), so no wrapper here.
  const rawTravel = pass.travelSet.bind(pass)
  pass.travelSet = async (...a) => { await rawTravel(...a); if (a[0]) env.tabs.lock() } // travel on locks this tab (core); the others follow
  const rawForget = pass.forgetDevice.bind(pass)
  pass.forgetDevice = async () => { await rawForget(); env.tabs.signedOut() }
  for (const m of ['unlock', 'unlockWithPhrase', 'unlockWithPin', 'unlockWithPasskey', 'verifySecondFactor'] as const) {
    const raw = (pass[m] as (...a: unknown[]) => Promise<unknown>).bind(pass)
    ;(pass as unknown as Record<string, unknown>)[m] = async (...a: unknown[]) => {
      const r = await raw(...a)
      if (await pass.state() === 'unlocked') { env.tabs.unlocked(); void applySettings(pass) }
      return r
    }
  }
  addEventListener('pointerdown', env.activity)
  addEventListener('keydown', env.activity)
  void applySettings(pass)
  app = mountApp(root, pass, { host: 'web', accountUrl: 'https://app.beebeeb.io', extension, typingElsewhere: () => env.tabs.typing() })
}
