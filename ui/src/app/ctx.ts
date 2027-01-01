// The shared context every app module receives. The shell owns it and mutates it in place.
import type { Item, ItemRow, ItemType, PassApi, PlanInfo, Vault } from '../pass.ts'

/** The web host's view of the browser extension (web/src/ext.ts). The extension's own host provides none. */
export interface ExtensionHook { browser(): 'chrome' | 'edge' | 'firefox' | 'other'; installed(): Promise<boolean> }
export interface AppOptions {
  host: 'extension' | 'web'; accountUrl: string; extension?: ExtensionHook
  /** Is an item being typed in another open Pass page? Never what. */
  typingElsewhere?(): Promise<boolean>
}

// Declared here until task 31 has it in ../pass/types.ts (31 re-exports from there later).
export interface ListFilter { type?: ItemType; vaultId?: string; tag?: string; favorites?: true; archived?: true; trash?: true; q?: string }

export type Panel =
  | { k: 'item' }
  | { k: 'edit'; row?: ItemRow; type: ItemType; draft?: Item }
  | { k: 'generator' }
  | { k: 'import' }
  | { k: 'settings'; tab?: 'general' | 'autolock' | 'autofill' | 'data' | 'about' }
  | { k: 'list'; filter: ListFilter }
  | { k: 'history'; row: ItemRow }
  | { k: 'share'; vaultId: string; itemId?: string }
  | { k: 'shared' }
  | { k: 'send' }
  | { k: 'emergency' }
  | { k: 'travel' }
  | { k: 'health'; view?: 'weak' | 'reused' | 'http' | '2fa' | 'breached' | 'old' }
  | { k: 'export'; format?: 'enc' | 'csv' }
  | { k: 'account'; tab: 'account' | 'security' | 'devices' | 'activity' | 'delete' }
  | { k: 'approve' }
  | { k: 'password' }

export interface Ctx {
  pass: PassApi
  opts: AppOptions
  vaults: Vault[]
  vault: Vault
  /** The id of `vault` when the person opened it; a vault that opened by itself is not here. */
  picked?: string
  plan?: PlanInfo | null
  rows: ItemRow[]
  /** The first read of the open vault is back. Until then nothing else is asked for. */
  listed?: boolean
  sel?: string
  /** The active list filter. Optional until shell.ts (not owned by task 32) sets it; the shell task makes it required. */
  filter?: ListFilter
  setFilter?(f: ListFilter): void
  /** Reloads the rows of the current vault. */
  load(): Promise<void>
  reloadVaults(): Promise<void>
  /** `byItself`: the person did not ask for this vault. */
  setVault(v: Vault, byItself?: boolean): Promise<void>
  /** Redraws the sidebar, the list and the detail column. */
  drawAll(): void
  go(p: Panel): void
  select(id: string): void
  fail(e: unknown): string
  render(): Promise<void>
  /** "Stay unlocked" was changed here (minutes, 0 = never). */
  stayChanged?(min: number): void
  /** Browser Back inside the app; `fallback` runs when there is no earlier in-app entry. */
  back?(fallback?: () => void): void
  /** Set by the editor while it is open: resolves false when the user chooses to stay (unsaved draft). Shell clears it on every detail redraw. */
  canLeave?(): Promise<boolean> | boolean
  /** A save runs: everything but Lock waits. Set by the editor, done by the shell. */
  hold?(on: boolean): void
}
