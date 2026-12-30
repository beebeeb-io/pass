# Chrome Web Store listing: Beebeeb Pass (version 0.2.1)

Every claim below is taken from `extension/manifest.json` and `extension/src/`. Update this file with the code.

## Short description (max 132 characters)
Your passwords, end-to-end encrypted. Made in Europe.

(This is the manifest `description`; the store shows it as the summary.)

## Long description
Beebeeb Pass keeps your passwords, passkeys and one-time codes, and fills them in for you. We can't read them.

- Fill in your login on the site it belongs to, after you click
- Save a new login, or update one you changed
- See and copy your one-time codes
- Save passkeys, and sign in with them
- Make strong passwords, passphrases and PINs
- Keep cards and notes too
- Have the same vault in your browser, on iPhone, Mac and Windows
- Lock it by itself, after the time you choose and when your computer locks
- Unlock from the Beebeeb Pass app on the same computer, if you turn that on

How your data is handled
- Your vault is encrypted on your device before it goes to our servers.
- The extension talks only to our own service, api.beebeeb.io. What you sync is stored in Europe.
- No ads, no tracking, and no code that is downloaded from somewhere else.

You need a Beebeeb account with a plan: Starter, Basic or Pro. It is the same account as for Beebeeb Drive.

Terms: https://beebeeb.io/terms
Privacy: https://beebeeb.io/privacy

## Single purpose
Beebeeb Pass is a password manager: it stores the user's logins, one-time codes and passkeys in an end-to-end encrypted vault and fills them in on the sites they belong to. Finding sign-in fields, filling, saving, passkeys, generating passwords and unlocking are all parts of that one purpose.

## Permission justifications
- storage: Keeps the encrypted copy of the vault for offline use, the user's settings (such as the auto-lock time) and the records needed to unlock again. The vault and the unlock records are encrypted. If the user links the desktop app, the key for that local link is kept here too. What belongs to an unlocked session is in chrome.storage.session, which is in memory and gone when the browser closes.
- unlimitedStorage: The encrypted offline copy of a vault with many items can be larger than the default quota of chrome.storage.local.
- alarms: Runs the auto-lock timer, clears a copied secret from the clipboard after 30 seconds, keeps the service worker awake while the vault is unlocked, and tries the link with the desktop app again when it was lost.
- idle: Locks the vault when the computer locks or goes to sleep. The extension only listens for the "locked" state; it does not record when the user is active. The user can turn this off in Settings.
- activeTab: When the user opens the popup, the extension reads the address of the current tab to show the logins saved for that site first, and fills in the login the user picks on that tab.
- clipboardWrite: Copies a password, a one-time code or a share link when the user clicks Copy.
- offscreen: A service worker has no clipboard. A hidden offscreen document (reason: CLIPBOARD) writes the copied code and clears it 30 seconds later, and is closed again right after. It shows nothing and reads nothing from any page.
- nativeMessaging: Talks to the Beebeeb Pass desktop app on the same computer (native host io.beebeeb.pass), so the user can link the two and unlock the extension from the app. The link is optional; the extension works without the app.
- Host permission: https://api.beebeeb.io is our own server: the extension signs in there and syncs the encrypted vault. It is the only host it connects to.

The content scripts run on https pages because a password manager has to find the sign-in fields on whichever site the user has a login for; that list cannot be known in advance. They look for sign-in fields, offer the saved logins for that exact site and fill in the one the user picks. One small script runs in the page's own context (MAIN world), because a site asks for a passkey through navigator.credentials; it only passes that request on, and falls back to the browser when the user declines. What the pages contain and which pages the user visits is not sent to us.
- Remote code: none. All code ships in the package, the wasm for the crypto too.

## Privacy practices (developer dashboard answers)
- Personally identifiable information: the email address of the account.
- Financial and payment information: people can keep cards in their vault. Encrypted; we can't read them.
- Authentication information: the saved passwords, one-time codes and passkeys. Encrypted too.
- Website content: the extension looks for sign-in fields on the page. That stays on the device.
- Not sold or passed on; not used for anything outside the single purpose; not used for credit or lending.
- Privacy policy: https://beebeeb.io/privacy
- Homepage: https://beebeeb.io/pass. Support: https://beebeeb.io/support

## Screenshots (1280x800)
See `screenshots/` and `screenshots.md`.
