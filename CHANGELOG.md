# Changelog

All notable changes to this project will be documented in this file, one entry per released client version.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).
Each client is versioned on its own: the desktop app and the extension share the workspace number, the iOS app and the web vault have their own.

## Desktop 0.3.0

### Added
- Import shows you, step by step, how to get your passwords out of your old password manager.
- An empty vault shows where to begin.

### Changed
- Health only says Healthy when there is nothing to look at.

### Fixed
- An item that somebody no longer shares with you closes by itself within a minute.

## Desktop 0.2.3

### Added
- Setup has a window: it shows what it does and opens Pass when it is ready.
- Passkeys have their own row and show their website, user name and date.

### Changed
- Icons instead of words for Copy and Reveal on Windows.
- On Windows an update puts the new version in place in one go; until then you keep the Pass you have.

### Fixed
- Pass keeps its icon in the taskbar and the Start menu.
- A one-time code that stands in a field of its own shows the code, with its seconds, and Copy copies the code.
- A second one-time code in a 1Password file comes along.

## Desktop 0.2.2

### Added
- Who has access also lists single items that others shared from your vault, and invites that are still open.
- Opening Pass a second time brings the window you have to the front.
- With Microsoft Edge, Pass shows you where to get its browser extension.

### Changed
- Your vault opens at once; what changed follows.
- An import of 1,500 items takes seconds, and shows how far it is.
- Files go up and down while you go on working.
- Health shows its lists at once.
- Search also finds websites.

### Fixed
- A press on Unlock counts, also while Pass is still finishing something.
- Quick access has its own size on Windows.
- Browse opens the file window at once on Windows.
- On a Mac, Install the browser extension opens the store page. With Chrome it did nothing.
- When you sign out in your browser while typing an item, Pass asks first.

## Desktop 0.2.1

### Added
- Signed in to another Beebeeb app on this Mac? Continue with Touch ID.
- You can decline an invite to a vault.

### Changed
- Pass opens faster: it only fetches what changed.
- Long lists scroll smoothly, and the letters beside the list take you there.
- When Pass locks while you share, make a Send link or go offline, it tells you afterwards what happened.
- An open invite to a trusted contact shows the address you typed.
- On a Mac with an Apple processor files are locked and opened much faster.

### Fixed
- The window keeps the size you gave it, also after a lock.
- Importing your own export into the vault it came from no longer adds every item twice.
- Names in Shared with me can be read, and a vault that can't be read is mentioned.
- After Turn on sync the vault you just uploaded opens.
- A switch that is off can be seen in light mode.
- Importing from more than one app keeps the notes of each.
- Putting a backup back after you renamed a field keeps both fields, each on its own.

## Desktop 0.2.0

### Added
- Trash: deleted items stay there for at least 30 days. You can restore them or choose Delete forever.
- You can delete your account from the app. We email you a link. Nothing is deleted until you open it and confirm, and then you have 30 days to change your mind.
- A "Forgot password" link when you sign in.
- Vaults that others share with you are in the sidebar, below your own. What you can do there follows your role: view, edit or manage.
- "Shared with me" shows the vaults and items others share with you. You can open them, and leave a vault.
- You can remove a trusted contact, decline an invite to be one, and stop being one.
- An import of a Beebeeb Pass export brings the files of your items along.

### Changed
- The 12 words are called your master key everywhere.
- Making a vault without an account no longer asks for three of the words; a tick is enough.
- Delete asks first. The Beebeeb Pass entry can't be deleted or put in Trash.
- Storage is shown up to TB, counted in steps of 1,000.
- Buttons, switches, red and green text and the logo now look the same as in our other apps.
- Sign out always asks first and says what you need to sign in again.
- When a browser extension is paired, the sign-out question says whether it is signed out too.
- The settings page "Security" is now called "Sign-in and security".
- Deleting an account with a plan paid through Apple: the app tells you that only you can stop the plan, in your App Store subscriptions, and then lets you go on.
- Turn on sync and Go offline no longer count the Beebeeb Pass entry as one of your items. It is still copied and checked.
- When your plan has ended, you can still read, copy and export everything, and nothing on your device goes away. New items wait until you have a plan again.
- Signing out first offers to show your 12 words.
- Pass keeps the Beebeeb Pass entry in an envelope of its own.
- Notes can have several lines. The field grows while you type.
- Auto-lock counts the time your computer sleeps, and Pass keeps the auto-lock time you choose.
- A backup you open goes straight to its vault.
- An invite to a vault shows the email address you typed.
- An import says how many items came in, how many were already there and what stayed out.
- The sign-out question is the same card everywhere, and also offers to keep a copy on this computer as an offline vault.
- An item you shared is updated for the other person when you save it. If that fails, the app says so.
- Dates and times are those of this computer.
- The window frame follows light and dark.
- Escape closes Settings.

### Removed
- "Sign out of all Beebeeb apps": Pass can only sign out Pass. Signing out here or on your other devices still works.

### Fixed
- A list with more items than fit in the window scrolls, and the letters beside it stay in sight.
- Windows: Pass starts on a PC without Microsoft's Visual C++ package. The runtime is built in.
- Inviting someone to the vault that holds your Beebeeb Pass entry: the app now says why that can't be done.
- Turn on sync: something saved in a second Pass window at the last moment is no longer lost.
- What you type in an item stays when you click another item, filter, vault or tool. Save or cancel first.
- Signing in on two devices at the same moment no longer makes a second Personal vault.
- With travel mode on, Turn on sync and an import leave the Beebeeb Pass entry alone, and the app says so.
- In an offline vault, the Beebeeb Pass entry says that the account in it is your earlier one.
- Sign out no longer drops an item you are still typing: save or cancel it first.
- With travel mode on you can't go offline, because hidden vaults would be left out. The app says so.
- An import leaves the Beebeeb Pass entry out when your vault already has it or its 12 words are for another account, and says why.
- A vault that was hidden and comes back shows all its items at once.
- Revoke access also takes back the single items you shared with that person from the vault.
- Leave works on a vault you accepted but have not opened yet.
- A vault on this computer exports whichever vault is open.
- Sharing one item: the app says that the other person can open it right away, shows who has it, and lets you take it back.
- Importing the same file again makes no second copies. Items you already have keep their changes and files; only files that are missing are added.
- After you turn travel mode on or off, the vault you had open stays open if it is still there.
- Travel mode says how many vaults it hid.
- Your new 12 words are shown again after an unlock until you tick that you saved them.
- When Pass locks while it saves or imports, the lock screen says what may be missing.
- In a shared vault you can only view, the app no longer offers New, Edit, Import, Restore or changing files.
- A shared vault that can't be read is left out, and your other vaults open.
- After removing a person, accepting an invite or approving one, the app says what really happened, also when the list can't be read.
- When your password was changed on another device, the lock screen says so and asks for your 12 words once.
- Health says when the breach check did not finish.
- Long pages scroll to the message when something is wrong, and long names and addresses stay inside their card.
- Windows: the setup no longer opens a black window beside it.

## iPhone and iPad 1.3.0

### Added
- Import shows you, step by step, how to get your passwords out of your old password manager.
- Home reminds you once when AutoFill is still off.
- What others share with you stands on the Vaults tab.

### Changed
- AutoFill asks its question at once, also on a slow connection.

### Fixed
- Face ID opens Pass at once after Lock now, also without a good connection.

## iPhone and iPad 1.2.1

### Added
- Named groups of fields from another password manager are shown and can be changed.
- Add verification code finds logins in all your vaults.

### Changed
- Your list is there right after Face ID, also on a slow connection.
- A saved item stands in the list at once.
- AutoFill saves a login faster.
- Search answers faster while you type.
- Activity opens at once.

### Fixed
- The screen stays on during a long import, export or erase.
- Importing a file again finds an item you renamed in Pass.
- Save tells you what still has to be filled in.
- In a vault you can only view, Pass no longer offers to change anything.
- With more than one open invite, each person has their own buttons.

## iPhone and iPad 1.2.0

### Added
- Pass is now made for iPad and iPhone Duo.
- There is room for your list and the item side by side.

### Changed
- Turn, fold or unfold your device and Pass moves along.
- Signing in, setting up and the lock look the same on every device.
- On your iPhone it works as it does now.

## iPhone 1.1.2

### Added
- Signed in to another Beebeeb app on this iPhone? Continue with one tap.
- An item that somebody shared with you opens: look at it and copy from it.
- Search finds items that people shared with you.

### Changed
- Signing in again fills in your email.
- When travel mode hides the vault you are looking at, the page says so and how to get it back.
- After an import you read in plain words what stayed out and why.
- Files are locked and opened much faster.

### Fixed
- The lock page scrolls, so with large text the password, Unlock and your master key are always in reach.
- Importing the same file again adds nothing twice.
- Cancel on Turn on sync brings you back with your vault still open.
- The Sign out button is in full view on a small iPhone, and long addresses are whole.
- Importing from more than one app keeps the notes of each.
- Putting a backup back after you renamed a field keeps both fields, each on its own.

## iPhone 1.1.1

### Added
- The owner of a vault can remove a person from it. That also takes back the single items you shared with that person from the vault.
- An item shows who you shared it with, and you can stop sharing it.
- You can remove a trusted contact, decline an invite to be one, and stop being one.

### Changed
- The Beebeeb Pass entry shows everything it holds, also its notes, files and other fields.
- An import says how many items came in, how many stayed out and why, and goes into the vault shown on the page.
- AutoFill shows Saved as soon as the login is saved.
- Signing out is done at once, also on a slow connection.
- An item you shared is updated for the other person after you edit it.
- Turn on sync says what Merge does with items the account already has, and why "Check master key" can't be pressed yet.
- Someone who can manage a vault is shown as "Can manage".
- Swiping to delete asks first, as the other ways do.

### Fixed
- The 12 words are shown whole on a small iPhone and with large text.
- If this iPhone was signed out from another device, the sign-in says so.
- When your password was changed on another device, the lock screen says so.
- Back and Sign out work while Pass is still signing in or opening.
- The end of Turn on sync no longer waits for iCloud, and the question about the old backup comes back after a lock.
- Travel mode counts only the vaults it hid, and says why the switch can't be pressed.
- The travel mode page stays open when no vault is left to show.
- An offline vault no longer says that it syncs.
- People, contacts and invites that could not be loaded are no longer shown as none.
- A shared vault that can't be read is left out, and your other vaults open.

## iPhone 1.1.0

Not released on its own. Everything here is in 1.1.1.

### Changed
- After a save, AutoFill shows Saved within about 3 seconds.
- Signing out says what you need to sign in again.
- Deleting an account with a plan paid through Apple: the app tells you that only you can stop the plan, in your App Store subscriptions, and then lets you go on.
- Go offline no longer counts the Beebeeb Pass entry as one of your items. It is still copied and checked.
- The Beebeeb Pass entry with your 12 words can't be deleted any more, and neither can the vault that holds it. The app says why.
- In Trash, the Beebeeb Pass entry can only be restored.
- Trash is emptied after at least 30 days, counted on this iPhone. Until then you can restore an item.
- When your plan has ended, you can still read, copy and export everything, and nothing on your device goes away. New items wait until you have a plan again.
- Signing out first offers to show your 12 words.
- Pass keeps the Beebeeb Pass entry in an envelope of its own.

### Fixed
- Inviting someone to the vault that holds your Beebeeb Pass entry: the app now says why that can't be done.
- With travel mode on you can't make a new vault, because it would be hidden at once. The app says why.
- With travel mode on, Turn on sync and an import leave the Beebeeb Pass entry alone.
- With travel mode on, Go offline stops and says why, because hidden vaults would not be copied. It also stops when you have no vault of your own to copy.
- Turn on sync: when Pass locks while it copies, Finish turning on sync carries on after you unlock, also right after creating an account.
- Turn on sync: your 12 words never go into a vault that others can open. They go into one only you can open; without one, the app asks you to make it first.
- Turn on sync: when only the last step fails, the app says that your vault is in your account already.
- After Turn on sync, Settings no longer asks you to choose a plan you already have.
- In an offline vault, the Beebeeb Pass entry no longer says that it syncs.
- An import leaves the Beebeeb Pass entry out when your vault already has it, and says why.
- A vault that was hidden and comes back shows all its items at once.
- With travel mode on and no vault to show, the app says that your vaults are hidden instead of offering to make the first one.
- An import that makes new vaults is refused while travel mode is on, because they would be hidden at once.
- In a shared vault that you can only read, items no longer offer Delete.
- Deleting your account after you were signed out somewhere else no longer says that your password is wrong.
- Signing in with a passkey that is no longer in your vault: the sheet closes within about 3 seconds.
- Export backup asks for Face ID or your password first, as the other exports do.
- Without a network, your password now shows the 12 words too.
- Without a network, Health looks at the copies on the iPhone.
- After an import, Pass suggests deleting the export file only when everything in it came in.
- Turning on travel mode or leaving a shared vault takes its items out of Home, Vaults and Search at once.
- Coming back after the auto-lock time shows the lock screen straight away.

## Extension 0.3.0

### Added
- Logins are offered on every address of the same site, with the address they were saved for.
- Login pages in Dutch, German, French, Spanish, Italian, Portuguese and Polish are recognised better.
- Login forms built with web components are recognised.
- Setup shows how to get your passwords out of your old password manager.

### Changed
- Setup lets you keep using your password.
- The locked card shows the ways to unlock that you have.

## Extension 0.2.2

### Changed
- The vault opens faster: the page is smaller and only what changed is fetched.
- Searching and clicking no longer rebuild the list.
- An import of 1,500 items takes seconds.
- Copying a password no longer empties the small window's lists.

### Fixed
- Importing a file again finds an item you renamed in Pass, and what is already in another vault of yours.
- Items that somebody else shared from your vault stand under Who has access.
- The set-up can open a file with a password.
- The small window shows at once whether your vault is open.
- The extension does much less work on pages without a sign-in.

## Extension 0.2.1

### Changed
- After unlocking, the list you look at loads first.
- Lists, people and a second tab keep loading while a file goes up or down.
- Health shows its lists at once, says that it is checking for breaches, and Check again really checks again.
- The question before signing out comes quickly, and says so when you are still typing an item in another tab.
- An import says in plain words what stayed out.
- Without a vault the small window always shows the same text, and an invite that waits for you.
- An import that reaches the limit of 300 items a minute waits and goes on by itself.
- After you change your password, Pass says whether your other devices stay signed in.

### Fixed
- You can lock while an item is being saved.
- Importing the same file again adds nothing twice.
- The safety number of a trusted contact stands in four columns, easy to read out loud.
- Leaving a vault that travel mode hides says so right away.
- Importing from more than one app keeps the notes of each.
- Putting a backup back after you renamed a field keeps both fields, each on its own.

## Extension 0.2.0

### Added
- You can approve an invite to your vault in the extension too.
- You can remove a trusted contact, decline an invite to be one, and stop being one.
- The pages without a vault have Lock and Sign out. The one in the vault tab also shows an invite that waits for you.

### Changed
- Sign out and Use another account ask first and say what you need to sign in again.
- Trash is emptied after at least 30 days, counted in this browser.
- The Beebeeb Pass entry can't be deleted for good, and a vault that holds it can't be deleted. If the entry is in Trash, you can restore it.
- When the desktop app is paired, the sign-out question says whether it is signed out too.
- Deleting an account with a plan paid through Apple: the extension tells you that only you can stop the plan, in your App Store subscriptions, and then lets you go on.
- When your plan has ended, you can still read, copy and export everything, and nothing on your device goes away. New items wait until you have a plan again.
- Signing out first offers to show your 12 words.
- Pass keeps the Beebeeb Pass entry in an envelope of its own.
- What you import in the set-up goes into your own vault, and the set-up names it. A new login is saved in your own vault too, unless you pick another.
- Changes from another device show by themselves.
- After you share, the page says what happens next.
- An import says how many items came in, how many came in without a part, and what stayed out and why.
- A date in the popup is written like 17 Aug 1990.
- Two-factor is written out in plain words.

### Fixed
- Inviting someone to the vault that holds your Beebeeb Pass entry: the app now says why that can't be done.
- With travel mode on, the extension no longer offers to make a first vault. It says that your vaults are hidden.
- With travel mode on, an import leaves the Beebeeb Pass entry out and says so.
- Items from an import can always be restored from Trash, starred, pinned and archived.
- Signing out asks first when you have something half typed, also in another open Pass tab.
- In a shared vault you can only read, items no longer show actions that you can't use.
- Trash no longer says "Deleted forever soon". It says how long the item has been there.
- An import leaves the Beebeeb Pass entry out when your vault already has it, and says why.
- Deleting your account asks for your password again if you waited too long, instead of showing an error.
- A vault that was hidden and comes back shows all its items at once.
- The import in the set-up no longer says that duplicates are skipped.
- After an export, a generated file password stays on the page.
- Without a copy in this browser, a request for emergency access can still be denied.
- After an import, Pass suggests deleting the export file only when everything in it came in.
- A website you typed is saved with the item, also without Enter, and stays there when a save fails.
- Locking and signing out clear the stored site icons.
- A larger window that stays open shows the lock screen as soon as Pass locks.
- Right after the browser starts, the popup waits a moment and tries again instead of showing an error.
- When a lock stops a change, an import or an export, the lock screen says so.
- If you were signed out from another device, the extension says so.
- If people you share an item with may still see the old version after a save, the extension says so and tries again.
- A shared vault that can't be read is left out, and your other vaults open.
- Leaving a shared vault while travel mode hides it: the extension asks you to turn travel mode off first.
- Health says when the breach check did not finish.
- A new auto-lock time counts at once.
- When a website can't be added to or taken off the never-offer list, the extension says why.

## Web vault, March 2027

### Added
- Links to the apps and the Firefox extension.
- Import shows you the steps for each password manager.

## Web vault, February 2027

### Added
- With Microsoft Edge, Pass shows you where to get its browser extension.

### Changed
- The vault opens faster: the page is smaller and only what changed is fetched.
- Searching and clicking no longer rebuild the list.
- An import of 1,500 items takes seconds.

### Fixed
- Importing a file again finds an item you renamed in Pass, and what is already in another vault of yours.
- Items that somebody else shared from your vault stand under Who has access.

## Web vault, January 2027

### Changed
- After unlocking, the list you look at loads first.
- Lists, people and a second tab keep loading while a file goes up or down.
- Health shows its lists at once, says that it is checking for breaches, and Check again really checks again.
- The question before signing out comes quickly, and says so when you are still typing an item in another tab.
- An import says in plain words what stayed out.
- Export CSV opens with CSV chosen.
- An import that reaches the limit of 300 items a minute waits and goes on by itself.
- After you change your password, Pass says whether your other devices stay signed in.

### Fixed
- You can lock while an item is being saved.
- Importing the same file again adds nothing twice.
- The safety number of a trusted contact stands in four columns, easy to read out loud.
- Leaving a vault that travel mode hides says so right away.
- Importing from more than one app keeps the notes of each.
- Putting a backup back after you renamed a field keeps both fields, each on its own.

## Web vault, December 2026

### Added
- You can remove a trusted contact, decline an invite to be one, and stop being one.
- The page without a vault has Lock and Sign out, and shows an invite that waits for you.

### Changed
- Sign out always asks first and says what you need to sign in again.
- The settings page "Security" is now called "Sign-in and security".
- Trash is emptied after at least 30 days, counted on this device. A clock that is wrong no longer empties it early.
- The Beebeeb Pass entry can't be deleted for good, and a vault that holds it can't be deleted. If the entry is in Trash, you can restore it.
- Deleting an account with a plan paid through Apple: the web vault tells you that only you can stop the plan, in your App Store subscriptions, and then lets you go on.
- When your plan has ended, you can still read, copy and export everything, and nothing on your device goes away. New items wait until you have a plan again.
- Signing out first offers to show your 12 words.
- Pass keeps the Beebeeb Pass entry in an envelope of its own.
- Settings and Health fit a phone.
- Changes from another device show by themselves.
- After you share, the page says what happens next.
- An import says how many items came in, how many came in without a part, and what stayed out and why.
- Settings show only what works in the web vault. The pages about the desktop app and autofill are in the extension.
- Two-factor is written out in plain words.

### Fixed
- Inviting someone to the vault that holds your Beebeeb Pass entry: the app now says why that can't be done.
- A page that was open for a while no longer makes a second Personal vault.
- With travel mode on you can't make a new vault, because it would be hidden at once.
- With travel mode on, an import leaves the Beebeeb Pass entry out and says so.
- Items from an import can always be restored from Trash, starred, pinned and archived.
- Signing out asks first when you have something half typed.
- In a shared vault you can only read, items no longer show actions that you can't use.
- Trash no longer says "Deleted forever soon". It says how long the item has been there.
- An import leaves the Beebeeb Pass entry out when your vault already has it, and says why.
- Deleting your account asks for your password again if you waited too long, instead of showing an error.
- A vault that was hidden and comes back shows all its items at once.
- After an export, a generated file password stays on the page.
- Without a copy in this browser, a request for emergency access can still be denied.
- After an import, Pass suggests deleting the export file only when everything in it came in.
- Locking and signing out clear the stored site icons.
- Adding a file while you type a website no longer drops the website.
- When a lock stops a change, an import or an export, the lock screen says so.
- If you were signed out from another device, the sign-in page says so.
- Signing out ends within seconds, also when the server does not answer.
- The list of people in a vault waits when Pass is busy with something else, instead of failing.
- If people you share an item with may still see the old version after a save, the web vault says so and tries again.
- A shared vault that can't be read is left out, and your other vaults open.
- Leaving a shared vault while travel mode hides it: the web vault asks you to turn travel mode off first.
- Health says when the breach check did not finish.
- A new auto-lock time counts at once.
- A website you typed stays there when a save fails.

## iOS 1.0.1 - 2026-12-23, App Store

### Added
- Backup of an offline vault to your own iCloud, off until you say yes. It is encrypted first and opens only with your 12 words.
- Open a backup on the iPhone, from iCloud or from a file.
- A forgotten account password: your 12 words get you back in to set a new one.
- With an account, AutoFill fills your logins without a connection too.

### Changed
- Plans and storage come from your Beebeeb account, so what you bought shows up on every device.
- New sign-in and sign-up screens.
- Importing again keeps what you added in Pass, and deleted items can be restored from Trash.

### Fixed
- With an offline vault, a login saved by AutoFill could be overwritten by the app.
- Saving a new login with AutoFill confirms it and shows it under Recently used.
- Saving a passkey in an offline vault.

## iOS 1.0.0 - 2026-12-21, App Store

### Added
- First release of the iOS app: vault, AutoFill, attachments, find duplicates, sign-up and sign-in with a two-step code, Dynamic Type.

## Extension 0.1.2 - 2026-12-17

### Changed
- New icons, matching the iOS app icon.
- Every in-page card now lives in an extension-owned frame, and the extension asks for no permission while idle.
- One search ranking in the vault: title, host and username first, then URL path, then notes.

## Desktop 0.1.3 - 2026-12-21

### Changed
- Public downloads: macOS and Windows builds are published in [beebeeb-io/releases](https://github.com/beebeeb-io/releases/releases) and at beebeeb.io/download/pass-macos and /download/pass-windows.

## Desktop 0.1.2 - 2026-12-10

### Added
- Release channels tooling; signed Windows setup and a notarized macOS app.

### Fixed
- Live sync: the socket of the web vault and the extension never connected, and a refresh on connect broke the first load.

## Extension 0.1.1 - 2026-12-10

### Fixed
- Live sync connection (same fix as desktop 0.1.2).

## Desktop 0.1.0 - 2026-12-06

### Added
- First macOS (Apple silicon) and Windows app: sign-in, unlock, vault list and item view, browser link for the extension.

## Web vault 0.1.0

### Added
- The web vault at pass.beebeeb.io, sharing its screens with the extension.

## Extension 0.1.0 - 2026-11

### Added
- First Chrome extension: sign-in, unlock, vault list, item view and copy.

## Before the public repository

The work from November 2026 up to these releases (the Rust client library, wasm and UniFFI bindings, the security model,
sharing, passkeys, import, and the first versions of each client) is summarised by the entries above, not listed per commit.
