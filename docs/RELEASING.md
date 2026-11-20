# Releasing Beebeeb Pass (Windows)

The release workflow (`.github/workflows/release.yml`, manual dispatch) builds the per-user Windows setup, signs it
and gates it. It uploads the signed `beebeeb-pass-setup.exe` as a workflow artifact and publishes nothing.

## Windows Authenticode signing

Same Azure Artifact Signing account and profile as Beebeeb Drive: public trust, publisher `CN=Initlabs B.V.`

| Item | Value |
|------|-------|
| Account / endpoint | `beebeebsigning` / `https://weu.codesigning.azure.net/` |
| Certificate profile | `beebeeb-publictrust` (3-day certificates, auto-rotating) |
| CI identity | app registration `beebeeb-pass-release`, federated credential `repo:beebeeb-io/pass:environment:pass-release` |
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

## Trust boundary

- Azure trusts one subject: `repo:beebeeb-io/pass:environment:pass-release`. Only a job that names the environment
  `pass-release` gets it (the `windows` job of `release.yml`, and `signing-login-check.yml`).
- Signing runs only from `main`. This is enforced by the `pass-release` environment's deployment-branch policy
  (`main` only); any other branch, `release/*` included, is refused before the job starts.
- Required reviewers are not set: a private repository on this plan cannot have them (Drive can, its repository is
  public). The protection is the environment's deployment-branch policy (`main` only); signing does not depend on
  any `release/*` ruleset.
- No signing secret is stored in the repository or the environment. The environment secrets are identifiers.

## Checks

- `signing-login-check.yml` (manual): the Azure login through `pass-release`, nothing built or signed. It must pass
  from `main` and fail from any other branch. Run it after any change to the identity, the environment or the rulesets.
- `verify-authenticode.ps1 -SelfTest` runs on any Windows machine and needs no credentials.
