// Service worker: auto-lock only. The popup owns the wasm session; the master key sits in
// chrome.storage.session, so locking = removing it.
chrome.alarms.onAlarm.addListener((a) => {
  if (a.name === 'bb-pass-autolock') void chrome.storage.session.remove(['mk'])
})
chrome.runtime.onInstalled.addListener(() => void chrome.storage.session.remove(['mk']))
