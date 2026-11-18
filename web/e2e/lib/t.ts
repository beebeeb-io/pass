// Visible text comes from the app's own catalogs, so a copy change never breaks a selector.
import { en as auth } from '../../../ui/src/i18n/auth.ts'
import { en as shell } from '../../../ui/src/i18n/shell.ts'
import { en as vaults } from '../../../ui/src/i18n/vaults.ts'
import { en as item } from '../../../ui/src/i18n/item.ts'
import { en as editor } from '../../../ui/src/i18n/editor.ts'
import { en as generator } from '../../../ui/src/i18n/generator.ts'
import { en as imp } from '../../../ui/src/i18n/import.ts'
import { en as settings } from '../../../ui/src/i18n/settings.ts'
import { en as lockscreen } from '../../../ui/src/i18n/lockscreen.ts'
import { en as signup } from '../../../ui/src/i18n/signup.ts'
import { en as recover } from '../../../ui/src/i18n/recover.ts'
import { en as link } from '../../../ui/src/i18n/link.ts'
import { en as itemlist } from '../../../ui/src/i18n/itemlist.ts'
import { en as cmdk } from '../../../ui/src/i18n/cmdk.ts'
import { en as history } from '../../../ui/src/i18n/history.ts'
import { en as attachments } from '../../../ui/src/i18n/attachments.ts'
import { en as share } from '../../../ui/src/i18n/share.ts'
import { en as send } from '../../../ui/src/i18n/send.ts'
import { en as emergency } from '../../../ui/src/i18n/emergency.ts'
import { en as travel } from '../../../ui/src/i18n/travel.ts'
import { en as health } from '../../../ui/src/i18n/health.ts'
import { en as exp } from '../../../ui/src/i18n/export.ts'
import { en as account } from '../../../ui/src/i18n/account.ts'

const ALL: Record<string, string> = Object.assign({}, auth, shell, vaults, item, editor, generator, imp, settings, lockscreen,
  signup, recover, link, itemlist, cmdk, history, attachments, share, send, emergency, travel, health, exp, account)

/** Exact English string for a catalog key, `{x}` filled from vars. */
export function t(key: string, vars: Record<string, string | number> = {}): string {
  const s = ALL[key]
  if (s === undefined) throw new Error(`unknown i18n key ${key}`)
  return s.replace(/\{(\w+)\}/g, (_, k: string) => String(vars[k] ?? `{${k}}`))
}
/** Exact, anchored RegExp of a catalog string (role/label names match substrings by default). */
export const tx = (key: string, vars: Record<string, string | number> = {}): RegExp =>
  new RegExp(`^${t(key, vars).replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}$`)
