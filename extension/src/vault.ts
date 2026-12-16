// Full-tab vault page entry. The only place that touches the host: it builds the PassApi proxy and mounts the app.
// Opened as vault.html#verify=<nonce> (the worker's verify window) it shows only the master-password check.
import { mountApp } from '../../ui/src/app/app.ts'
import { leaveSignal, remotePass } from './remote.ts'
import { lockOnLeave } from './immediate-lock.ts'
import { mountVerify, verifyNonce } from './verify-page.ts'
import { mountWizard } from './wizard/index.ts'

const root = document.getElementById('app')!
const nonce = verifyNonce(location.hash)
if (nonce) mountVerify(root, nonce)
else if (location.hash === '#welcome') mountWizard(root, remotePass())
else if (location.hash === '#welcome-account') mountWizard(root, remotePass(), 2) // the popup's "Create an account": step 2, sign-up side
else {
  const pass = remotePass()
  lockOnLeave(leaveSignal)
  mountApp(root, pass, { host: 'extension', accountUrl: 'https://app.beebeeb.io' })
}
