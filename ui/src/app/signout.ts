// The question before a sign-out in this browser: only its button signs out, Escape closes it, focus starts on Cancel.
// With `openWords`, and a Beebeeb Pass entry that holds the 12 words, it also offers the words first; that link signs nobody out.
import { t } from '../i18n.ts'
import { isKeyEntry } from '../pass.ts'
import type { PassApi, Vault } from '../pass.ts'
import { holds } from './key-entry.ts'
import { confirmDialog } from './ui.ts'
import { planNow } from './plan.ts'

/** Where the Beebeeb Pass entry that holds the 12 words is. */
export interface WordsEntry { vaultId: string; itemId: string }

/** The Beebeeb Pass entry that holds this person's 12 words, if an open vault of their own has one. Never a value. */
export async function findWordsEntry(pass: PassApi): Promise<WordsEntry | undefined> {
  let vaults: Vault[]
  try { vaults = await pass.vaults() } catch { return undefined }
  for (const v of vaults) {
    if (v.role !== 'owner') continue // an entry there is another person's
    try {
      const row = (await pass.items(v.id)).find((r) => !r.item.trashed && isKeyEntry(r.item) && holds(r.item, 'Master key'))
      if (row) return { vaultId: v.id, itemId: row.id }
    } catch { /* a vault that cannot be read gives no line */ }
  }
  return undefined
}

let looking = false
/** `openWords`: how to open the entry with its confirm card. Without it (locked, not enabled) the question stays as today.
 *  `typing`: an item is being typed in another open Pass page; the question then says that it is not saved. */
export async function askSignOut(pass: PassApi, openWords?: (vaultId: string, itemId: string) => void | Promise<void>, typing?: Promise<boolean>): Promise<boolean> {
  if (looking) return false // a second press while the desktop app is looked up
  looking = true
  try {
    // Extension only: a sign-out here reaches the paired desktop app while it runs.
    const st = await pass.desktopStatus?.().catch(() => undefined)
    const entry = openWords ? await findWordsEntry(pass) : undefined
    const too = st?.paired && (st.app === 'open' || st.app === 'locked') ? ` ${t('account.signOut.desktop')}`
      : st?.paired && st.app === 'closed' ? ` ${t('account.signOut.desktopStays')}` : ''
    const unsaved = (await typing) ? ` ${t('account.signOut.typing')}` : ''
    const offlineCopy = (await planNow(pass))?.state === 'offline' && (await pass.hasCopy().catch(() => false))
    const body = `${offlineCopy ? t('plan.signout') : t('account.devices.confirmThisBody')}${unsaved}${too} ${t('account.signOut.need')}`
    const open = openWords
    const link = open && entry ? { label: t('account.signOut.words'), run: () => { void open(entry.vaultId, entry.itemId) } } : undefined
    return await confirmDialog({ title: t('account.devices.confirmThis'), body, link,
      confirm: t('account.security.signout'), cancel: t('account.devices.cancel'), danger: true })
  } finally {
    looking = false
  }
}
