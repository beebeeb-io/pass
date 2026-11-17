// Full-tab vault page entry. The only place that touches the host: it builds the PassApi proxy and mounts the app.
import { mountApp } from '../../ui/src/app/app.ts'
import { remotePass } from './remote.ts'

mountApp(document.getElementById('app')!, remotePass(), { host: 'extension', accountUrl: 'https://app.beebeeb.io' })
