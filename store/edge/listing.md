# Microsoft Edge Add-ons listing: Beebeeb Pass (version 0.2.1)

Fields follow Partner Center as described in Microsoft Learn, "Publish a Microsoft Edge extension"
(https://learn.microsoft.com/en-us/microsoft-edge/extensions/publish/publish-extension). The claims are the same as
`store/chrome/listing.md`; update both files with the code.

## Edge Add-ons ID and URL
- Edge Add-ons ID: `hkcbdgjbhpicekpkhdagjpbjbjmneobo` (the default in the desktop builds; `PASS_EXT_EDGE_ID` replaces it).
- Edge Add-ons URL: https://microsoftedge.microsoft.com/addons/detail/hkcbdgjbhpicekpkhdagjpbjbjmneobo. Build input `PASS_EXT_EDGE_URL`.

## Package
`cd extension && bun run package:edge <previous-edge-version>` writes `extension/store-dist/beebeeb-pass-edge-<version>.zip`
(production build, no "key", production host only, refuses a version that is not higher than the previous one).
Upload it in Partner Center, Step 3 "Packages".

## Availability
- Visibility: Public. Markets: all markets (the default).

## Properties
- Category: Productivity (Partner Center asks for one; pick the closest if the list differs).
- Website: https://beebeeb.io/pass (a page on our own site, not the store listing).
- Support contact: https://beebeeb.io/support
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

## Privacy and permissions
Same answers as the Chrome listing: see "Single purpose", "Permission justifications" and "Privacy practices" in
`store/chrome/listing.md`. Edge asks for the privacy policy URL above and the same data-handling statements.

## Notes for certification
Sign-in needs a Beebeeb account with Pass. The test account is filled in there, never in this repo.
The optional desktop link needs the Beebeeb Pass desktop app; the extension works without it.
