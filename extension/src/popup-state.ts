// Where the popup was, so a reopen (a browser closes it on every tab or window switch) lands on the same screen.
// chrome.storage.session: in memory, gone with the browser. Ids, the chip and the search text only, never a field value.
// Kept across a lock, gone with a sign-out (background.ts). Restored only for the same account, so another account never sees it.
export type PopupView = { account: string; screen: 'list' | 'item' | 'new' | 'edit' | 'generator'; vaultId?: string; itemId?: string; type?: string; q?: string; scroll?: number; at: number }

export const VIEW_KEY = 'popup:view'
const store = (): chrome.storage.StorageArea | undefined => { try { return (globalThis as { chrome?: { storage?: { session?: chrome.storage.StorageArea } } }).chrome?.storage?.session } catch { return undefined } }
const SCREENS = ['list', 'item', 'new', 'edit', 'generator']

export async function saveView(v: PopupView): Promise<void> {
  try { await store()?.set({ [VIEW_KEY]: v }) } catch { /* no session storage: the popup just forgets */ }
}

/** The saved view, only for this account and only if it looks like one. */
export async function loadView(account: string): Promise<PopupView | undefined> {
  try {
    const v = (await store()?.get(VIEW_KEY))?.[VIEW_KEY] as PopupView | undefined
    if (!v || typeof v !== 'object' || !account || v.account !== account || !SCREENS.includes(v.screen)) return undefined
    return v
  } catch { return undefined }
}

export async function clearView(): Promise<void> {
  try { await store()?.remove(VIEW_KEY) } catch { /* nothing stored */ }
}
