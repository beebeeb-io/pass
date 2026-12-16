// Frame map for the extension capture: state id (capture.ts) -> nearest design frame in board/briefs/pass-board/ (PM-*, light and
// <id>-dark.png). The board draws no browser-extension frame: board.html has only the `.kit-p-ext` size rules (13 px body, 36 px
// rows, 360 wide popup), so the popup, the inline menu and the prompts are all "undrawn" and carry the nearest macOS frame and
// why. The vault tab is the full Pass app in a tab, so it maps to the same frames as the web app (../frames.ts).
// compare.ts lists the undrawn states in UNDRAWN.md.
export type Entry = { frames: string[]; nearest?: string; why?: string }
const m = (...frames: string[]): Entry => ({ frames })
const u = (nearest: string, why: string): Entry => ({ frames: [], nearest, why })
const POP = 'no popup frame drawn (only the .kit-p-ext sizes)'
const INL = 'no inline-menu frame drawn; PM-09 quick access is the desktop panel'

export const FRAME_MAP: Record<string, Entry> = {
  // popup, signed out
  'popup-signin': m('43-signin-popup'),
  'popup-signin-filled': u('PM-A03', POP),
  'popup-signin-wrong': m('45-signin-error-password'),
  'popup-second-factor': m('44-signin-2fa'),
  'popup-not-enabled': u('PM-A46', 'closed-beta dead end not drawn'),
  'popup-phrase': u('PM-A23', POP),
  // popup, unlocked
  'popup-list': m('13-popup-home'),
  'popup-list-site': m('13-popup-home'),
  'popup-list-small': m('13-popup-home'),
  'popup-search': m('13-popup-home'),
  'popup-search-none': u('PM-09d', POP),
  'popup-filter-cards': u('PM-03h', 'type filter chips not drawn, only the menu'),
  'popup-empty': m('29-popup-empty'),
  'popup-no-vaults': u('PM-03c', 'create-first-vault dead end not drawn'),
  'popup-error': u('PM-03f', 'load error with Try again not drawn; PM-03f is the sync error banner'),
  'popup-item': m('17-detail-login'),
  'popup-item-revealed': m('19-detail-login-revealed'),
  'popup-item-totp': u('PM-04', 'one-time codes list not drawn'),
  'popup-copy-toast': m('18-detail-login-copied'),
  'popup-generator': m('25-generator-password'),
  'popup-generator-passphrase': m('26-generator-passphrase'),
  'popup-new': u('PM-07', 'type chooser not drawn'),
  'popup-edit': m('24-login-edit'),
  'popup-new-login': m('23-login-new'),
  'popup-health-badge': u('PM-03', 'health badge in the popup bar not drawn'),
  'popup-settings': u('PM-15', 'the popup has no settings screen'),
  // popup, locked
  'popup-locked': m('11-unlock-password'),
  'popup-locked-wrong': u('PM-02b', 'wrong password not drawn; PM-02b is biometric failed'),
  'popup-locked-pin': m('10-unlock-pin'),
  'popup-locked-pin-wrong': u('PM-02b', 'wrong PIN not drawn'),
  'popup-locked-passkey': u('PM-02', 'passkey unlock not drawn'),
  'popup-session-ended': u('PM-02', 'session ended not drawn'),
  // inline menu and prompts, on a page
  'inline-closed': u('PM-09', 'nothing to draw: the page before the menu opens'),
  'inline-open-matches': m('31-inpage-login-suggestions'),
  'inline-open-search': m('31b-inpage-login-suggestions-search-b'),
  'inline-open-no-match': m('31-inpage-login-suggestions'),
  'inline-open-generate': m('31-inpage-login-suggestions'),
  'inline-locked': m('12-unlock-inpage-card'),
  'prompt-save': m('33-inpage-save'),
  'prompt-update': m('34-inpage-update'),
  // verify window
  'verify-waiting': u('PM-02', 'verify window not drawn; PM-02 is the lock screen'),
  'verify-ready': u('PM-02', 'verify window not drawn; PM-02 is the lock screen'),
  'verify-wrong': u('PM-02b', 'verify window not drawn'),
  // vault tab: the full app in a tab
  'vault-welcome': m('PM-A01'),
  'vault-signin': m('61-vault-signin'),
  'vault-linked': u('PM-03c', 'linked-to-browser card not drawn'),
  'vault-list': m('35-page-all-items'),
  'vault-item': m('35-page-all-items'),
  'vault-settings-autolock': m('PM-15'),
  'vault-settings-autofill': m('PM-15c'),
  'vault-lock': m('60-vault-lock'),
  // pass-ext-feel UI leg (L1): frames in design/pass-ext-2026-12/frames (dark; the light theme has frames 62-66 only)
  'popup-home': m('13-popup-home'),
  'popup-menu': m('14-popup-menu'),
  'popup-plus-menu': m('15-popup-plus-menu'),
  'popup-vault-switcher': m('16-popup-vault-switcher'),
  'popup-recent': m('28-popup-recent'),
  'popup-loading': m('30-popup-loading'),
  'popup-item-login': m('17-detail-login'),
  'popup-item-note': m('20-detail-note'),
  'popup-item-card': m('21-detail-card'),
  'popup-item-identity': m('22-detail-identity'),
  'popup-edit-reused': m('24-login-edit'),
  'popup-new-login-L1': m('23-login-new'),
  'popup-new-card': m('49-editor-card'),
  'popup-generator-pin': m('27-generator-pin'),
  'popup-generator-passphrase-L1': m('26-generator-passphrase'),
  'popup-icons': m('13-popup-home'),
  'popup-generator-colours': m('25-generator-password'),
  'vault-list-L1': m('35-page-all-items'),
  'vault-item-login': m('35-page-all-items', '17-detail-login'),
  'vault-item-note': m('35-page-all-items', '20-detail-note'),
  'vault-item-card': m('35-page-all-items', '21-detail-card'),
  'vault-item-identity': m('35-page-all-items', '22-detail-identity'),
  'vault-empty': m('41-page-empty'),
  'vault-loading': m('42-page-loading'),
  'vault-health': m('36-page-health'),
  'wizard-1': m('01-wizard-1-welcome'),
  'wizard-2': m('02-wizard-2-account'),
  'wizard-3': m('03-wizard-3-desktop'),
}
