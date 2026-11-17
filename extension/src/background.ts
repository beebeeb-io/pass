// Service worker: owns the one Pass session (wasm, in memory only), auto-lock, and the broker for the popup and
// the content script. Locking or stopping the worker drops the session; nothing secret is persisted.
import { Pass } from '../../ui/src/pass.ts'
import { chromeEnv, KEEPALIVE_ALARM, LOCK_ALARM } from './chrome-env.ts'
import { createBroker } from './broker.ts'
import type { Host } from './broker.ts'

const pass = new Pass(chromeEnv())

chrome.alarms.onAlarm.addListener((a) => {
  if (a.name === LOCK_ALARM) void pass.lock()
  else if (a.name === KEEPALIVE_ALARM) void pass.state() // the wake-up itself keeps the worker alive
})
chrome.runtime.onInstalled.addListener(() => void pass.lock())

const host: Host = {
  extId: chrome.runtime.id,
  pageUrl: (p) => chrome.runtime.getURL(p),
  store: chrome.storage.session as unknown as Host['store'],
  async activeWebTab() {
    const [t] = await chrome.tabs.query({ active: true, currentWindow: true })
    return t?.id !== undefined && t.url ? { tab: t.id, url: t.url } : undefined
  },
  async sendToTab(tab, msg) {
    try { return await chrome.tabs.sendMessage(tab, msg, { frameId: 0 }) } catch { return undefined }
  },
}
const broker = createBroker(pass, host)
chrome.runtime.onMessage.addListener((m, sender, send) => broker.onMessage(m, sender, send))
chrome.tabs.onActivated.addListener((i) => void broker.activated(i.tabId))
chrome.tabs.onRemoved.addListener((id) => void broker.tabClosed(id))
