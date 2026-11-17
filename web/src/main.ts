import { mountApp } from '../../ui/src/app/app.ts'
import { Pass } from '../../ui/src/pass.ts'
import { webEnv } from './env.ts'

// The session lives in page memory only. An idle or cross-tab lock drops it through Pass.lock().
const pass: Pass = new Pass(webEnv(() => { void pass.lock() }))
mountApp(document.getElementById('app')!, pass, { host: 'web', accountUrl: 'https://app.beebeeb.io' })
