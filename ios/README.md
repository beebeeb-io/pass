# Beebeeb Pass for iOS

The Xcode project is generated: `ios/project.yml` is the source, `xcodegen` writes `BeebeebPass.xcodeproj`
(gitignored). The Rust side comes from `scripts/build-apple.sh`, which fills the gitignored `target/apple/`
(xcframework + Swift bindings). Day-to-day simulator work goes through `scripts/ios-*.sh`.

Two variants, picked by the `PASS_VARIANT` build setting (see `project.yml`):

| | prod | test |
|---|---|---|
| Bundle id | `io.beebeeb.pass.ios` | `io.beebeeb.pass.ios.test` |
| Name (home screen) | Pass | Pass Test |
| API (Release) | production | local dev API |
| Goes to | App Store Connect / TestFlight | a phone, as a development install beside the real app |

## iCloud containers

The app, not the AutoFill extension, has one iCloud Documents container per variant (`iCloud.io.beebeeb.pass.ios` and
`iCloud.io.beebeeb.pass.ios.test`; `BB_ICLOUD_ID_*` in `project.yml` and the four app entitlements files). An Account
Holder or Admin of the team makes them by hand in Certificates, Identifiers & Profiles and assigns each to its app id
only; the App Store Connect API key cannot, and until it is done signed builds fail. A container can never be renamed or
deleted. `scripts/ios-icloud-check.sh <.ipa|.app>` checks a signed build: signature and embedded profile.

## Release

One script, three steps: `scripts/ios-release.sh archive|export|upload [--unsigned] [--variant prod|test]`.
Everything it writes lands in `build-release/<variant>/` (the archive, the .ipa, the logs). It only builds, packages
and uploads: it never installs or opens an app and never reads a vault.

### 1. Archive

```sh
scripts/build-apple.sh                              # only when the crates changed since target/apple was built
scripts/ios-release.sh archive --variant prod
```

- Refuses when `target/apple/` is missing or older than the crates (the same rule as `ios_build`).
- Runs `xcodegen`, then archives the Release configuration to `build-release/prod/BeebeebPass.xcarchive`.
- The build number is `git rev-list --count HEAD`; the version is `MARKETING_VERSION` in `project.yml`. Raise the
  version there for a new App Store version. A new commit gives a new build number, and a signed archive refuses
  uncommitted changes.
- The dSYMs stay inside the archive (`dSYMs/`). Keep the archive of every build that ships: crash reports are
  symbolicated from it.
- `--unsigned` adds `CODE_SIGNING_ALLOWED=NO`. That is a check that Release compiles and packages (the finish check
  runs it for both variants); an unsigned archive cannot be exported.

### 2. Export

```sh
scripts/ios-release.sh export --variant prod        # build-release/prod/export/*.ipa
scripts/ios-release.sh export --variant test        # a development .ipa for a registered phone
```

- prod uses `ios/ExportOptions-appstore.plist`: method `app-store-connect`, team `R8352WDJJR`, automatic signing,
  symbols uploaded.
- test uses `ios/ExportOptions-development.plist`: a development-signed .ipa of Beebeeb Pass Test. Install it with
  `xcrun devicectl device install app --device <udid> build-release/test/export/*.ipa`.
- Signing is automatic. With `ASC_KEY_ID`, `ASC_ISSUER_ID` and `ASC_KEY_PATH` set, archive and export pass the App
  Store Connect API key to `xcodebuild`, so the Mac needs no signed-in Apple ID. Without them it uses the account in
  Xcode's settings.

### 3. Upload (prod only, on Guus's go)

```sh
BB_IOS_UPLOAD_OK=1 ASC_KEY_ID=… ASC_ISSUER_ID=… ASC_KEY_PATH=/path/to/AuthKey.p8 \
  scripts/ios-release.sh upload --variant prod
```

- Refuses with one line and exit 1 unless `BB_IOS_UPLOAD_OK=1` and all three `ASC_*` values are set. The test variant
  is never uploaded.
- Uploads the exported .ipa with `xcrun altool --upload-app` and prints only the build number and the result. The
  full output is in `build-release/prod/upload.log`. The key values are never printed; keep the `.p8` outside the
  repo.
- App Store Connect takes each build number once. To upload again, commit and archive again.

### 4. TestFlight groups

After the upload, App Store Connect processes the build for a few minutes. Export compliance needs no answer per
build (`ITSAppUsesNonExemptEncryption` is `false` in the Info.plist). Then, under TestFlight in App Store Connect:

- Internal group (the team, up to 100 App Store Connect users): add the build. It is available at once, without
  review.
- External group (invited testers or a public link): add the build and fill in "What to Test". The first build of
  each version goes through Beta App Review; later builds of the same version usually pass without it.
- A build expires 90 days after upload.

Submitting a build for App Store review is a separate step, done in App Store Connect.
