// Where the Pass browser extension lives in each store. Filled at build time (web/build.ts defines the four PASS_EXT_*
// values); an empty url means "not published yet": that browser gets no onboarding step and no Settings link.
declare const PASS_EXT_CHROME_ID: string | undefined
declare const PASS_EXT_CHROME_URL: string | undefined
declare const PASS_EXT_EDGE_ID: string | undefined
declare const PASS_EXT_EDGE_URL: string | undefined

/** The dev/unpacked ID pinned by the extension manifest `key`. */
export const DEV_EXTENSION_ID = 'jakpgmdokgefemkokciimljinncamiej'

export interface StoreEntry { id: string; url: string }
export interface ExtensionStore { chrome: StoreEntry; edge: StoreEntry; firefox?: StoreEntry }

export const EXTENSION_STORE: ExtensionStore = {
  chrome: { id: typeof PASS_EXT_CHROME_ID === 'string' ? PASS_EXT_CHROME_ID : '', url: typeof PASS_EXT_CHROME_URL === 'string' ? PASS_EXT_CHROME_URL : '' },
  edge: { id: typeof PASS_EXT_EDGE_ID === 'string' ? PASS_EXT_EDGE_ID : '', url: typeof PASS_EXT_EDGE_URL === 'string' ? PASS_EXT_EDGE_URL : '' },
  // Firefox has no store ID we can ask; the add-on is always at this page.
  firefox: { id: '', url: 'https://addons.mozilla.org/firefox/addon/beebeeb-pass/' },
}
