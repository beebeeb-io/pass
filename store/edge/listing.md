# Microsoft Edge Add-ons listing: Beebeeb Pass (version 0.1.0)

Fields follow Partner Center as described in Microsoft Learn, "Publish a Microsoft Edge extension"
(https://learn.microsoft.com/en-us/microsoft-edge/extensions/publish/publish-extension). The claims are the same as
`store/chrome/listing.md`; update both files with the code.

## Edge Add-ons ID and URL
- Edge Add-ons ID: `hkcbdgjbhpicekpkhdagjpbjbjmneobo` (the default in the desktop builds; `PASS_EXT_EDGE_ID` replaces it).
- Edge Add-ons URL: set when the store lists it. Build input `PASS_EXT_EDGE_URL`.

## Package
`cd extension && bun run package:edge <previous-edge-version>` writes `extension/store-dist/beebeeb-pass-edge-<version>.zip`
(production build, no "key", production host only, refuses a version that is not higher than the previous one).
Upload it in Partner Center, Step 3 "Packages".

## Availability
- Visibility: Public. Markets: all markets (the default).

## Properties
- Category: Productivity (Partner Center asks for one; pick the closest if the list differs).
- Website: https://beebeeb.io (a page on our own site, not the store listing).
- Support contact: https://beebeeb.io
- Privacy policy URL (Privacy step): https://beebeeb.io/privacy
- Mature content: no.

## Store listing (English)
- Extension name: Beebeeb Pass (from the manifest).
- Short description (from the manifest `description`, not editable in Partner Center; changing it needs a new zip):
  Your passwords, end-to-end encrypted. Made in Europe.
- Extension logo: `logo-300.png` (300x300 PNG, 1:1; Edge asks for 300x300 recommended, 128x128 minimum), made from
  `extension/icons/icon.svg`.
- Screenshots (max 6; 640x480 or 1280x800): reuse `../chrome/screenshots/01-popup-fill.png`,
  `02-popup-item.png`, `03-popup-generator.png` (all 1280x800).
- Small promo tile (440x280), large promo tile (1400x560), YouTube video: none.
- Search terms (max 7 terms, 30 characters each, 21 words in total): password manager, passwords, passkeys,
  autofill, one-time codes, encrypted, Beebeeb

### Description (min 250, max 10,000 characters)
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

## Privacy and permissions
Same answers as the Chrome listing: see "Single purpose", "Permission justifications" and "Privacy practices" in
`store/chrome/listing.md`. Edge asks for the privacy policy URL above and the same data-handling statements.

## Notes for certification
Sign-in needs a Beebeeb account with Pass. Test account: _set in Partner Center, never in this repo_.
The optional desktop link needs the Beebeeb Pass desktop app; the extension works without it.
