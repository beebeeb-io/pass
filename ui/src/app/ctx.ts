// The shared context every app module receives. The shell owns it and mutates it in place.
import type { Item, ItemRow, ItemType, PassApi, Vault } from '../pass.ts'

export interface AppOptions { host: 'extension' | 'web'; accountUrl: string }

export type Panel =
  | { k: 'item' }
  | { k: 'edit'; row?: ItemRow; type: ItemType; draft?: Item }
  | { k: 'generator' }
  | { k: 'import' }
  | { k: 'settings' }

export interface Ctx {
  pass: PassApi
  opts: AppOptions
  vaults: Vault[]
  vault: Vault
  rows: ItemRow[]
  sel?: string
  /** Reloads the rows of the current vault. */
  load(): Promise<void>
  reloadVaults(): Promise<void>
  setVault(v: Vault): Promise<void>
  /** Redraws the sidebar, the list and the detail column. */
  drawAll(): void
  go(p: Panel): void
  select(id: string): void
  fail(e: unknown): string
  render(): Promise<void>
}
