// i18n: English only in v1. Catalogs live in ./i18n/<module>.ts (export `en`), keys are `<module>.<name>`.
import * as auth from './i18n/auth.ts'
import * as shell from './i18n/shell.ts'
import * as vaults from './i18n/vaults.ts'
import * as item from './i18n/item.ts'
import * as editor from './i18n/editor.ts'
import * as generator from './i18n/generator.ts'
import * as imp from './i18n/import.ts'
import * as settings from './i18n/settings.ts'
import * as clipboard from './i18n/clipboard.ts'
import * as lockscreen from './i18n/lockscreen.ts'
import * as signup from './i18n/signup.ts'
import * as recover from './i18n/recover.ts'
import * as link from './i18n/link.ts'
import * as itemlist from './i18n/itemlist.ts'
import * as cmdk from './i18n/cmdk.ts'
import * as history from './i18n/history.ts'
import * as attachments from './i18n/attachments.ts'
import * as share from './i18n/share.ts'
import * as send from './i18n/send.ts'
import * as emergency from './i18n/emergency.ts'
import * as travel from './i18n/travel.ts'
import * as health from './i18n/health.ts'
import * as exp from './i18n/export.ts'
import * as account from './i18n/account.ts'
import * as plan from './i18n/plan.ts'
import * as onboard from './i18n/onboard.ts'
import * as apps from './i18n/apps.ts'

const CATALOGS: Record<string, Record<string, string>>[] = [
  auth, shell, vaults, item, editor, generator, imp, settings, clipboard, lockscreen, signup, recover, link,
  itemlist, cmdk, history, attachments, share, send, emergency, travel, health, exp, account, plan, onboard, apps,
].map((m) => ({ en: m.en }))

let current = 'en'

export const locale = (): string => current
export function setLocale(l: string): void { current = l in (CATALOGS[0] ?? {}) ? l : 'en' }

export function t(key: string, vars?: Record<string, string | number>): string {
  let s: string | undefined
  for (const c of CATALOGS) { const v = c[current]?.[key]; if (v !== undefined) { s = v; break } }
  if (s === undefined) return key
  return vars ? s.replace(/\{(\w+)\}/g, (m, k: string) => (k in vars ? String(vars[k]) : m)) : s
}

/** Registers extra strings (tests, hosts). */
export function addCatalog(l: string, strings: Record<string, string>): void { CATALOGS.push({ [l]: strings }) }
