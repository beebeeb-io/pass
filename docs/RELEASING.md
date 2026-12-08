# Releasing Beebeeb Pass

Every release route that works today, one section each. No secret values live in this file. JS commands (`bun`) run
on the Mac or a build VM, never on the CI host. Desktop releases are tagged `desktop-v<version>`.

1. [macOS](#macos)
2. [Windows](#windows)
3. [Chrome Web Store](#chrome-web-store)
4. [Edge Add-ons](#edge-add-ons)
5. [Public download location](#public-download-location)

## macOS

Run `scripts/macos/release-macos.sh` on the Mac. It builds, signs, notarizes and staples the app, and prints the
output zip (in `target/macos-release/`) and its sha256. Inputs (the script's header lists the exact variable names; values stay in the Mac's keychain
and your shell, never in the repo):

- Signing identity: Developer ID Application, Devidee B.V. (team `R8352WDJJR`).
- Provisioning: the Developer ID provisioning profile, passed by path.
- Notarization: the App Store Connect API key, referenced by key id and issuer id (names as in the script).

Then publish by hand: `gh release upload desktop-v<version> <zip> --repo beebeeb-io/pass` (create the release first
if it does not exist) and put the sha256 in the release notes. Release 0.1.0 was arm64-only and was made by hand the
same way, before the script existed.

Verify: extract with `ditto -x -k <zip> <dir>`, then run `spctl -a -vv <dir>/*.app`. Do not use plain `unzip`: it adds
`._*` files and spctl then reports a sealed resource missing. The same goes for users: tell them to open the zip in
Finder or run `ditto -x -k`, not `unzip`.

## Windows

`release.yml` (manual dispatch, on `main`) runs through the GitHub environment `pass-release`. It builds the per-user
Windows setup, signs it and gates it, then uploads the signed `beebeeb-pass-setup.exe` as a workflow artifact. Attach
that artifact to the `desktop-v<version>` release by hand.

Three things must be true or the run fails:

- Azure trusts the subject `repo:beebeeb-io@278807441/pass@1443423710:environment:pass-release`
  (GitHub's new ID-based subject format). The old name-based subject (repository name instead of IDs)
  fails with AADSTS700213. The federated credential on app registration `beebeeb-pass-release` carries the new
  subject; adding or changing it is Guus's to do.
- GitHub Actions billing is on for private repositories. It was off on 2026-12-07: runs then fail with 0 steps and no
  log. Check billing first when a run dies that way.
- The run starts from `main` (see Trust boundary).

### Windows Authenticode signing

Same Azure Artifact Signing account and profile as Beebeeb Drive: public trust, publisher `CN=Initlabs B.V.`

| Item | Value |
|------|-------|
| Account / endpoint | `beebeebsigning` / `https://weu.codesigning.azure.net/` |
| Certificate profile | `beebeeb-publictrust` (3-day certificates, auto-rotating) |
| CI identity | app registration `beebeeb-pass-release`, federated credential subject `repo:beebeeb-io@278807441/pass@1443423710:environment:pass-release` |
| Role | `Artifact Signing Certificate Profile Signer`, scoped to the account |
| GitHub environment | `pass-release` in `beebeeb-io/pass`; env secrets `AZURE_CLIENT_ID`, `AZURE_TENANT_ID`, `AZURE_SUBSCRIPTION_ID` (identifiers, not credentials) |

How a release signs:

1. `cargo build --release --locked` for the app, the native-messaging host and the setup runs first.
2. `azure/login` authenticates by OIDC federated credential. No client secret or certificate exists anywhere. The
   OIDC assertion is valid about 5 minutes, so the login comes **after** the compile and the first sign follows it
   within about 2 minutes; do not move the login earlier (AADSTS700024).
3. `desktop/scripts/package.ps1 -Release -SignCommand scripts/windows/sign-artifact.ps1` signs `beebeeb-pass.exe`
   and `beebeeb-pass-nm.exe` before they are embedded in the setup, then signs the setup. `signtool` runs with the
   Artifact Signing dlib, every signature carries an RFC3161 timestamp (`http://timestamp.acs.microsoft.com`; required,
   the certificate lives 3 days) and the script re-checks each signature. `BEEBEEB_REQUIRE_SIGNING=1` makes any problem
   a hard failure. A release build never uses the host's `dev-unsigned` feature: `-Release` without `-SignCommand` throws.
4. `scripts/windows/verify-authenticode.ps1` is the fail-closed gate. Its `-SelfTest` first rejects an unsigned and a
   wrong-publisher fixture. Then the setup, and through `beebeeb-pass-setup.exe --extract` the app and the host inside
   it, must be `Valid`, signed by `CN=Initlabs B.V.` and timestamped. Missing payload files or zero files checked fail.

### Trust boundary

- Azure trusts one subject: `repo:beebeeb-io@278807441/pass@1443423710:environment:pass-release`. Only a job that names the environment
  `pass-release` gets it (the `windows` job of `release.yml`, and `signing-login-check.yml`).
- Signing runs only from `main`. This is enforced by the `pass-release` environment's deployment-branch policy
  (`main` only); any other branch, `release/*` included, is refused before the job starts.
- Required reviewers are not set: a private repository on this plan cannot have them (Drive can, its repository is
  public). The protection is the environment's deployment-branch policy (`main` only); signing does not depend on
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
text is in `store/edge/`. Once the store gives the extension ID:

1. Build desktop with `PASS_EXT_EDGE_ID` and `PASS_EXT_EDGE_URL` set (the Edge ID and store URL).
2. Build web with the same two variables.
3. Add `chrome-extension://<edge id>` to `EXTENSION_ORIGINS` in `/opt/beebeeb/.env` on node1 and node2. This is a
   production env change: Guus's go first, then follow `docs/DEPLOYMENT.md`.

## Public download location

Open. Guus decides where public downloads live: the beebeeb.io site or a public repository. Until then the release
assets sit on the private `beebeeb-io/pass` releases.
