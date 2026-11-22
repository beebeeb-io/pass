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
  'popup-signin': u('PM-A03', POP),
  'popup-signin-filled': u('PM-A03', POP),
  'popup-signin-wrong': u('PM-A19', POP),
  'popup-second-factor': u('PM-A26', POP),
  'popup-not-enabled': u('PM-A46', 'closed-beta dead end not drawn'),
  'popup-phrase': u('PM-A23', POP),
  // popup, unlocked
  'popup-list': u('PM-03', POP),
  'popup-list-site': u('PM-09b', 'For this site and Recent sections: closest is quick access matches'),
  'popup-list-small': u('PM-03', POP),
  'popup-search': u('PM-09e', POP),
  'popup-search-none': u('PM-09d', POP),
  'popup-filter-cards': u('PM-03h', 'type filter chips not drawn, only the menu'),
  'popup-empty': u('PM-03c', POP),
  'popup-no-vaults': u('PM-03c', 'create-first-vault dead end not drawn'),
  'popup-error': u('PM-03f', 'load error with Try again not drawn; PM-03f is the sync error banner'),
  'popup-item': u('PM-04', POP),
  'popup-item-revealed': u('PM-04b', POP),
  'popup-item-totp': u('PM-04', 'one-time codes list not drawn'),
  'popup-copy-toast': u('PM-04e', 'copy toast crop'),
  'popup-generator': u('PM-08', POP),
  'popup-generator-passphrase': u('PM-08', 'passphrase mode not drawn'),
  'popup-new': u('PM-07', 'type chooser not drawn'),
  'popup-edit': u('PM-07f', POP),
  'popup-new-login': u('PM-07', POP),
  'popup-health-badge': u('PM-03', 'health badge in the popup bar not drawn'),
  'popup-settings': u('PM-15', 'the popup has no settings screen'),
  // popup, locked
  'popup-locked': u('PM-02', POP),
  'popup-locked-wrong': u('PM-02b', 'wrong password not drawn; PM-02b is biometric failed'),
  'popup-locked-pin': u('PM-02', 'PIN lock not drawn'),
  'popup-locked-pin-wrong': u('PM-02b', 'wrong PIN not drawn'),
  'popup-locked-passkey': u('PM-02', 'passkey unlock not drawn'),
  'popup-session-ended': u('PM-02', 'session ended not drawn'),
  // inline menu and prompts, on a page
  'inline-closed': u('PM-09', 'nothing to draw: the page before the menu opens'),
  'inline-open-matches': u('PM-09b', INL),
  'inline-open-search': u('PM-09e', INL),
  'inline-open-no-match': u('PM-09d', INL),
  'inline-open-generate': u('PM-09k', INL),
  'inline-locked': u('PM-09', INL),
  'prompt-save': u('PM-09k', 'save prompt not drawn'),
  'prompt-update': u('PM-09k', 'update prompt not drawn'),
  // verify window
  'verify-waiting': u('PM-02', 'verify window not drawn; PM-02 is the lock screen'),
  'verify-ready': u('PM-02', 'verify window not drawn; PM-02 is the lock screen'),
  'verify-wrong': u('PM-02b', 'verify window not drawn'),
  // vault tab: the full app in a tab
  'vault-welcome': m('PM-A01'),
  'vault-signin': m('PM-A03'),
  'vault-linked': u('PM-03c', 'linked-to-browser card not drawn'),
  'vault-list': m('PM-03'),
  'vault-item': m('PM-04'),
  'vault-settings-autolock': m('PM-15'),
  'vault-settings-autofill': m('PM-15c'),
  'vault-lock': m('PM-02'),
}
