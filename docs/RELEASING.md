# Releasing Beebeeb Pass

Every release route that works today, one section each. No secret values live in this file. JS commands (`bun`) run
on the Mac or a build machine. Desktop releases are tagged `pass-desktop-v<version>`.

1. [macOS](#macos)
2. [Windows](#windows)
3. [Chrome Web Store](#chrome-web-store)
4. [Edge Add-ons](#edge-add-ons)
5. [Firefox (AMO)](#firefox-amo)
6. [Public download location](#public-download-location)

## macOS

Run `scripts/macos/release-macos.sh` on the Mac. It builds, signs, notarizes and staples the universal app, wraps it in a
dmg (Applications symlink), signs, notarizes and staples the dmg, and writes `beebeeb-pass-macos-universal-<version>.dmg`
and its `.sha256` in `target/macos-release/`. The last two lines it prints are `dmg <path>` and `sha256 <hex>`. Inputs come from the environment and are all required; the script stops naming any that is missing (its header lists them). Values stay in the Mac's keychain
and your shell, never in the repo:

- Signing identity: a Developer ID Application identity (`APPLE_SIGNING_IDENTITY`).
- Provisioning: the Developer ID provisioning profile, passed by path (`MACOS_PASS_PROVISION_PROFILE`).
- Notarization: the App Store Connect API key, by key id, issuer id and path (`BB_NOTARY_KEY_ID`, `BB_NOTARY_ISSUER`, `BB_NOTARY_KEY_PATH`).

Then publish with `scripts/release/publish-desktop.sh` (see [Public download location](#public-download-location)).
Release 0.1.0 was arm64-only and was made by hand, before the script existed.

Verify: `spctl -a -vv -t open --context context:primary-signature <dmg>` on the dmg (expect "Notarized Developer ID"),
then mount it and run `spctl -a -vv -t exec "<mount>/Beebeeb Pass.app"` on the app. Users just open the dmg and drag the
app to Applications; no zip handling is needed.

## Windows

`release.yml` (manual dispatch, on `main`) runs through the GitHub environment `pass-release`. It builds the per-user
Windows setup, signs it and gates it, then uploads the signed `beebeeb-pass-setup.exe` as a workflow artifact. Rename
the artifact to the public name `beebeeb-pass-setup-windows-<version>.exe` and write its `.sha256` next to it
(`sha256sum` format, public name inside; lowercase or uppercase hex both pass), then publish both with `scripts/release/publish-desktop.sh`.

Two things must be true or the run fails:

- The cloud signing service trusts the federated subject of the `pass-release` environment (GitHub's ID-based
  subject format; the name-based format is refused). Changing that trust is a maintainer task.
- The run starts from `main` (see Trust boundary).

### Windows Authenticode signing

Signing uses Azure Trusted Signing through GitHub OIDC in the `pass-release` environment, from `main` only. The
published publisher is `CN=Initlabs B.V.` (public trust). The environment holds identifiers only, no credentials.

How a release signs:

1. `cargo build --release --locked` for the app, the native-messaging host and the setup runs first.
2. `azure/login` authenticates by OIDC federated credential. No client secret or certificate exists anywhere. The
   OIDC assertion is valid about 5 minutes, so the login comes **after** the compile and the first sign follows it
   within about 2 minutes; do not move the login earlier (token expiry error).
3. `desktop/scripts/package.ps1 -Release -SignCommand scripts/windows/sign-artifact.ps1` signs `beebeeb-pass.exe`
   and `beebeeb-pass-nm.exe` before they are embedded in the setup, then signs the setup. `signtool` runs with the
   Artifact Signing dlib, every signature carries an RFC3161 timestamp (`http://timestamp.acs.microsoft.com`; required,
   the certificate lives 3 days) and the script re-checks each signature. `BEEBEEB_REQUIRE_SIGNING=1` makes any problem
   a hard failure. A release build never uses the host's `dev-unsigned` feature: `-Release` without `-SignCommand` throws.
4. `scripts/windows/verify-authenticode.ps1` is the fail-closed gate. Its `-SelfTest` first rejects an unsigned and a
   wrong-publisher fixture. Then the setup, and through `beebeeb-pass-setup.exe --extract` the app and the host inside
   it, must be `Valid`, signed by `CN=Initlabs B.V.` and timestamped. Missing payload files or zero files checked fail.

### Trust boundary

- The signing service trusts one federated subject. Only a job that names the environment
  `pass-release` gets it (the `windows` job of `release.yml`, and `signing-login-check.yml`).
- Signing runs only from `main`. This is enforced by the `pass-release` environment's deployment-branch policy
  (`main` only); any other branch, `release/*` included, is refused before the job starts.
- The protection is the environment's deployment-branch policy (`main` only); signing does not depend on
  any `release/*` ruleset.
- No signing secret is stored in the repository or the environment. The environment secrets are identifiers.

### Checks

- `signing-login-check.yml` (manual): the Azure login through `pass-release`, nothing built or signed. It must pass
  from `main` and fail from any other branch. Run it after any change to the identity, the environment or the rulesets.
- `verify-authenticode.ps1 -SelfTest` runs on any Windows machine and needs no credentials.

## Chrome Web Store

Item `bgeoohifkjnkofoldimneekfmdffebib`. From `extension/`: `bun run package:store <previous-store-version>` (the
version currently in the store). When the draft still holds 0.1.0, bump the version in `extension/manifest.json` first,
since the store refuses a repeated version. Upload the zip at the Chrome Web Store developer console. Listing text is in
`store/chrome/`.

## Edge Add-ons

From `extension/`: `bun run package:edge <previous-edge-version>`. Upload at the Edge Add-ons partner center; listing
text is in `store/edge/`. The extension ID is `hkcbdgjbhpicekpkhdagjpbjbjmneobo`; the desktop builds know it and the server
accepts it. Once the store lists the extension:

1. Build desktop with `PASS_EXT_EDGE_URL` set (the store URL), so the app offers the extension to people with Edge.
2. Build web with `PASS_EXT_EDGE_ID` and `PASS_EXT_EDGE_URL` set.

## Firefox (AMO)

Add-on id `pass@beebeeb.io` (set in the Firefox manifest by `extension/build.ts`; minimum Firefox 128). A maintainer does the
login and the clicks at https://addons.mozilla.org/developers/; everything else is prepared.

1. Version: bump `version` in `extension/manifest.json` (and `extension/package.json`). AMO refuses a repeated version.
   Commit first: the source zip is made from `HEAD`.
2. From `extension/`: `bun run package:firefox`. It builds the wasm, runs the production Firefox build (`BB_RELEASE=1`,
   production API only) and writes two files to `extension/store-dist/`: `beebeeb-pass-firefox-<ver>.zip` and
   `beebeeb-pass-firefox-<ver>-source.zip` (sources plus `BUILD.md`). Needs Bun, Rust with `wasm32-unknown-unknown` and `wasm-pack`.
3. Lint: `npx web-ext lint --source-dir extension/dist-firefox` must show 0 errors.
4. Listed or unlisted: choose **On this site (listed)** for the public store page; **On your own** (unlisted) gives a signed
   file to host yourself and skips the public page. Listed is the plan; the channel can be switched per version.
5. Upload the add-on zip, answer "Do you use minified, concatenated or obfuscated code?" with yes (bundled) and upload the
   source zip. Reviewers rebuild with `BUILD.md` and compare the sha256 to the add-on zip.
6. Data collection: the manifest says `data_collection_permissions: { required: ["none"] }`, so answer that the add-on
   collects no data via the extension itself. (The user's encrypted vault goes only to their own Beebeeb account.)
7. Listing text, permission reasons, reviewer notes and screenshots are kept with the maintainers.
   Put the review account credentials in the "Notes to reviewer" field of the upload form, never in a file in the repo.
8. Review: automatic checks at once; a human review can take from a few hours to a few days (about a week at worst, longer
   with source code to rebuild). The add-on can be used by testers from the unlisted channel meanwhile.
9. After approval: tell the web and desktop builds the Firefox store URL if they link to it.

## Public download location

Public downloads are GitHub releases on the PUBLIC repository `beebeeb-io/releases`, tag `pass-desktop-v<version>`. Binaries
only: no Pass source goes on that repository. Four assets per release:

- `beebeeb-pass-macos-universal-<version>.dmg` and `beebeeb-pass-macos-universal-<version>.dmg.sha256`
- `beebeeb-pass-setup-windows-<version>.exe` and `beebeeb-pass-setup-windows-<version>.exe.sha256`

Publish with `scripts/release/publish-desktop.sh`: it creates a DRAFT release with the four assets and the notes from
`docs/release-notes/pass-desktop-<version>.md`, verifies the draft (assets present, sha256 files match), and only then
publishes it. Read the script's header for its arguments and the `gh` login it needs. The notes are read from that repo path in the
checkout you run it from. The checks also run `spctl -a -t open --context context:primary-signature` on the dmg and
`osslsigncode verify` on the exe (`brew install osslsigncode`), so run it on a Mac.

If a run fails after the draft was created, the rerun refuses with "already exists": delete the half-made draft first with
`gh release delete pass-desktop-v<version> -R beebeeb-io/releases`, then rerun.

The site (separate repo) serves stable links that redirect to the latest release: `/download/pass-macos` and
`/download/pass-windows`.

There is no auto-updater yet: users update by hand, by installing the new version over the old one. Say so in each
release's notes.
