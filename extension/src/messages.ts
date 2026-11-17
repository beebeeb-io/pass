// Content script ↔ background protocol. Secrets only travel in `fill` (after a user click on the menu) and
// `submitted` (what the user just typed into the page).
export type Msg =
  | { t: 'list' }
  | { t: 'fill'; vaultId: string; id: string }
  | { t: 'generate' }
  | { t: 'submitted'; username: string; password: string }
  | { t: 'pending' }
  | { t: 'save' }
  | { t: 'dismiss' }
  | { t: 'never'; on: boolean }

export interface MenuItem { vaultId: string; id: string; title: string; sub: string }
export interface Offer { kind: 'new' | 'update'; username: string; title?: string }
export interface Reply {
  ok: boolean
  error?: string
  never?: boolean
  state?: 'signed-out' | 'locked' | 'unlocked'
  items?: MenuItem[]
  data?: { username: string; password: string }
  password?: string
  offer?: Offer
}
