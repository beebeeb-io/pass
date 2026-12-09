# Chrome Web Store listing: Beebeeb Pass (version 0.1.0)

Every claim below is taken from `extension/manifest.json` and `extension/src/`. Update this file with the code.

## Short description (max 132 characters)
Your passwords, end-to-end encrypted. Made in Europe.

(This is the manifest `description`; the store shows it as the summary.)

## Long description
Beebeeb Pass is a password manager that cannot read your passwords. Your vault is encrypted on your device with a key
that never leaves it; the Beebeeb server only stores and syncs ciphertext. Made in Europe by Initlabs B.V.

What the extension does
- Fills logins: on a sign-in or sign-up page it offers the logins saved for that exact site, and fills after you click.
- Saves and updates logins after you submit a form, when you accept the prompt.
- Fills one-time codes (TOTP) and copies them from the popup.
- Passkeys: creates and uses passkeys stored in your vault, when a site asks for one.
- Generates passwords, passphrases and PINs.
- Keeps the same vault live across the Beebeeb Pass apps (web, desktop, iPhone): changes show up within seconds.
- Locks itself after the time you choose, or as soon as the popup closes.
- Optional link to the Beebeeb Pass desktop app on the same computer, so you can unlock from the app.

How your data is handled
- End-to-end encrypted: vault items are encrypted and decrypted only on your device.
- The only server the extension talks to is api.beebeeb.io (Beebeeb, EU hosting).
- No ads, no tracking, no analytics, no sale of data, no remote code.

You need a Beebeeb account with Pass to sign in.

## Single purpose
Store and fill the user's end-to-end encrypted logins, one-time codes and passkeys in the browser: one password
manager, with sign-in detection, autofill, saving, passkeys and unlock as parts of that purpose.

## Permission justifications
- storage: keeps the encrypted vault snapshot for offline use, the auto-lock setting and the desktop link record in
  chrome.storage.local, and the unlocked session in chrome.storage.session (cleared when the browser closes). Only
  allow-listed keys are written to local storage; no token or key is stored there.
- unlimitedStorage: the encrypted offline snapshot of a vault with attachments and many items can pass the default
  10 MB quota of chrome.storage.local. It holds ciphertext only.
- alarms: schedules the auto-lock timer, a keep-alive while the vault is unlocked (a service worker is stopped by
  Chrome otherwise) and the retry of the desktop link. Alarms are cleared when the vault locks.
- activeTab: when the user opens the popup, it reads the URL of the current tab to list the logins for that site, and
  sends the fill command to that tab after the user chooses an item.
- offscreen: Chrome's service worker has no clipboard, so a hidden offscreen document (reason CLIPBOARD) writes the copied
  one-time code and clears it 30 seconds later. It is created for the one operation and closed straight after; it
  shows nothing and reads nothing from the page.
- clipboardWrite: copies a password, a one-time code or a share link when the user presses Copy.
- nativeMessaging: talks to the Beebeeb Pass desktop app (native host `io.beebeeb.pass`) on the same computer so the
  extension can unlock from it. It is used only when the user has the desktop app and turned the link on; the
  messages are encrypted between the extension and the app.
- Host permission https://api.beebeeb.io/*: the extension signs in and syncs the encrypted vault with the Beebeeb API.
  It is the only host the extension connects to (also pinned in the page CSP connect-src).
- Content scripts on all https sites (https://*/*): the sign-in detection and the fill menu must run on whichever site
  the user has a login for, which cannot be listed up front. Nothing from the vault is drawn or read until the user
  clicks a field; the menu offers only logins for that exact site; the page never receives vault data before the
  user's trusted click.
- MAIN world content script (passkeys-main.js, at document_start): a site asks for a passkey through
  navigator.credentials in the page's own JavaScript world. The hook must live there to see create/get calls and to
  fall back to the browser when the user declines. It holds no secret and asks the isolated script over
  window.postMessage; the service worker re-checks every request against the tab URL the browser reports.
- Remote code: none. All code ships in the package (wasm for the crypto is in the package too; CSP is
  `script-src 'self' 'wasm-unsafe-eval'`).

## Privacy practices (developer dashboard answers)
Data types collected: Personally identifiable information (email address of the account), Authentication information
(passwords and passkeys the user saves), Website content (the URL of the page, to match logins). All of it only to
provide the single purpose.
- Handled how: vault contents (passwords, notes, cards, passkeys, one-time-code seeds) are encrypted on the device
  before they leave it; Beebeeb stores ciphertext and cannot read it. The account email and sign-in metadata are
  handled by the Beebeeb server to run the account.
- Not sold or transferred to third parties; not used for purposes unrelated to the single purpose; not used for
  creditworthiness or lending.
- No remote code: no.
- All three certifications in the dashboard: yes.
- Privacy policy URL: https://beebeeb.io/privacy
- Data is encrypted in transit (HTTPS, WSS) and at rest; users can delete their account and data.
- Website support URL: https://beebeeb.io

## Screenshots (1280x800)
See `screenshots/` and `screenshots.md`.
