// Full-tab vault page entry. The only place that touches the host: it builds the PassApi proxy and mounts the app.
// Opened as vault.html#verify=<nonce> (the worker's verify window) it shows only the account-password check.
import { mountApp } from '../../ui/src/app/app.ts'
import { leaveSignal, remotePass } from './remote.ts'
import { lockOnLeave } from './immediate-lock.ts'
import { mountVerify, verifyNonce } from './verify-page.ts'
import { againStep, mountWizard } from './wizard/index.ts'
import { linkScreen } from '../../ui/src/app/link.ts'
import { recoverScreen } from '../../ui/src/app/recover.ts'
import { typing } from '../../ui/src/app/editor.ts'
import { emitVaultChanged } from '../../ui/src/pass/live.ts'
import { VAULT_CHANGED } from './live-bg.ts'
import { typingInTab } from './typing.ts'

const root = document.getElementById('app')!
/** "Lock immediately" on the sign-in and recovery pages, which end with a reload into the vault: that reload is not leaving. */
let staying = false
const lockWhenLeft = () => lockOnLeave(() => (staying ? undefined : leaveSignal()))
/** Setup opened at a step of its own. The address becomes the plain one, so a reload resumes where the person is by then. */
const setupAt = (step: number) => { mountWizard(root, remotePass(), step); history.replaceState(null, '', '#welcome') }
const nonce = verifyNonce(location.hash)
if (nonce) mountVerify(root, nonce)
else if (location.hash === '#welcome') mountWizard(root, remotePass())
else if (location.hash === '#welcome-account') setupAt(2) // the popup's "Create an account": step 2, sign-up side
else if (location.hash === '#welcome-desktop') setupAt(3) // the popup's Touch ID / Windows Hello offer: pairing the desktop app
else if (location.hash === '#welcome-again') void againStep().then(setupAt) // Settings, "Run setup again"
else if (location.hash === '#signin-device') {
  // The popup's "Sign in with another device": the QR page. Approved = signed in and unlocked; then the normal vault page.
  const pass = remotePass()
  lockWhenLeft()
  const open = async () => { staying = true; location.hash = ''; location.reload() }
  linkScreen(root, pass, { host: 'extension', accountUrl: 'https://app.beebeeb.io' }, open, true)
} else if (location.hash === '#forgot') {
  // The popup's "Forgot password?". Back and the end both land on the normal vault page: the lock screen, the sign-in or the open vault.
  const pass = remotePass()
  const plain = () => history.replaceState(null, '', location.pathname)
  lockWhenLeft()
  const open = async () => { staying = true; plain(); location.reload() }
  void (async () => {
    // An old tab opened again: an open vault has nothing to recover.
    if ((await pass.state().catch(() => '')) === 'unlocked') return open()
    recoverScreen(root, pass, { host: 'extension', accountUrl: 'https://app.beebeeb.io' }, open, { email: await pass.email().catch(() => ''), changed: plain })
  })()
} else {
  const pass = remotePass()
  lockOnLeave(leaveSignal)
  chrome.runtime.onMessage?.addListener((m, sender, send) => {
    if (sender.id !== chrome.runtime.id) return false
    // Another device changed a vault: the worker's socket hears it, this page's list and vault names follow.
    if (m?.t === VAULT_CHANGED && typeof m.vaultId === 'string') emitVaultChanged(m.vaultId)
    // The popup or another vault tab asks before a sign-out. Only a page that is typing answers: another open page must not be faster with "no".
    if (m?.t === 'bb-typing' && sender.url?.startsWith(chrome.runtime.getURL('')) && typing()) send(true)
    return false
  })
  mountApp(root, pass, { host: 'extension', accountUrl: 'https://app.beebeeb.io', typingElsewhere: typingInTab })
}
