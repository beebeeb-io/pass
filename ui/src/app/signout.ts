// The question before a sign-out in this browser: only its button signs out, Escape closes it, focus starts on Cancel.
// With `openWords`, and a Beebeeb Pass entry that holds the 12 words, it also offers the words first; that link signs nobody out.
import { t } from '../i18n.ts'
import { h } from './dom.ts'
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

const ASK_MS = 1000
/** The answer, or undefined when it fails or takes longer than a second: the question must not wait for it. */
const soon = <T>(p: Promise<T> | undefined): Promise<T | undefined> =>
  Promise.race([Promise.resolve(p).catch(() => undefined), new Promise<undefined>((ok) => setTimeout(() => ok(undefined), ASK_MS))])

/** Says that the sign-out runs, until it is over. */
export async function signingOut(run: () => Promise<unknown>): Promise<void> {
  const note = h('div', { class: 'toast', role: 'status' }, t('account.signOut.busy'))
  document.body.append(note)
  try { await run() } finally { note.remove() }
}

let looking = false
/** `openWords`: how to open the entry with its confirm card. Without it (locked, not enabled) the question stays as today.
 *  `typing`: an item is being typed in another open Pass page; the question then says that it is not saved. */
export async function askSignOut(pass: PassApi, openWords?: (vaultId: string, itemId: string) => void | Promise<void>, typing?: Promise<boolean>): Promise<boolean> {
  if (looking) return false // a second press while the desktop app is looked up
  looking = true
  try {
    // Extension only: a sign-out here reaches the paired desktop app while it runs.
    const [st, entry, busy, plan] = await Promise.all([
      soon(pass.desktopStatus?.()), soon(openWords ? findWordsEntry(pass) : undefined), soon(typing), soon(planNow(pass))])
    const too = st?.paired && (st.app === 'open' || st.app === 'locked') ? ` ${t('account.signOut.desktop')}`
      : st?.paired && st.app === 'closed' ? ` ${t('account.signOut.desktopStays')}` : ''
    const unsaved = busy ? ` ${t('account.signOut.typing')}` : ''
    const offlineCopy = plan?.state === 'offline' && (await soon(pass.hasCopy()))
    const body = `${offlineCopy ? t('plan.signout') : t('account.devices.confirmThisBody')}${unsaved}${too} ${t('account.signOut.need')}`
    const open = openWords
    const link = open && entry ? { label: t('account.signOut.words'), run: () => { void open(entry.vaultId, entry.itemId) } } : undefined
    return await confirmDialog({ title: t('account.devices.confirmThis'), body, link,
      confirm: t('account.security.signout'), cancel: t('account.devices.cancel'), danger: true })
  } finally {
    looking = false
  }
}
