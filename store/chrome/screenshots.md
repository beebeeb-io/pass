# Screenshots (1280x800 PNG, demo data only)
1. screenshots/01-popup-fill.png: the popup on a sign-in page, logins for this site first, then Recent and A-Z.
2. screenshots/02-popup-item.png: an item with copy and one-time code.
3. screenshots/03-popup-generator.png: the password, passphrase and PIN generator.

Made from the built popup with a canned demo-data stub (no account, no network). The inline fill menu lives in a
closed shadow root and is not captured.
Rebuild: `cd extension && bun run build`, then `PLAYWRIGHT_MODULE=<playwright>/index.mjs node store/chrome/render-screenshots.mjs`.
