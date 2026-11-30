# CXF on iOS: from Apple's typed export to the JSON this importer reads

Status: **unverified against a device or the iOS 26 SDK.** The CXF side (key names, encodings) is checked against
the CXF 1.0 Proposed Standard (2025-08-14), section 3 and Appendix A (`tests/cxf_spec.rs`, fixture
`tests/fixtures/cxf-appendix-a.json`). The Apple Swift names below are from the notes in
`board/evidence/pass-ios-launch/c5b/cxf-spec-notes.md` and memory of `AuthenticationServices`; the iOS builder must
confirm each against the Xcode 26 headers (`ASImportableAccount`, `ASImportableItem`, `ASImportableCredential`,
`ASImportableEditableField`, `ASExportedCredentialData`) before shipping. The CXF import row ships behind a flag, off,
until a real export is verified.

## What the app does

1. `ASCredentialImportManager.importCredentials(token:)` returns `ASExportedCredentialData` (typed, Codable).
2. The app encodes it to the CXF JSON by the table below (do **not** rely on the default `JSONEncoder`: its keys are the
   Swift names, `Data` is standard base64 and `Date` is a double). Easiest: a `CodingKeys` + custom `encode` on small
   wrapper structs in Swift, with `JSONEncoder.dataEncodingStrategy = .custom { b64url }` and
   `dateEncodingStrategy = .custom { Int($0.timeIntervalSince1970) }`.
3. Hand the bytes to `import(Format::Cxf, bytes, now_ms, None)`. No Rust entry point for Apple's Codable JSON is
   added: the Rust side stays one CXF reader, and the mapping lives in the Swift wrapper.

## Encodings (every one of them matters)

| CXF | Swift | Rule |
|---|---|---|
| `b64url` (ids, credentialId, userHandle, key, fingerprints) | `Data` | base64url, **no padding**, `-`/`_` (the importer tolerates padding and standard base64, the spec does not) |
| timestamps (`timestamp`, `creationAt`, `modifiedAt`) | `Date` | UNIX **seconds**, integer |
| totp `secret` | `Data` (raw key) or `String` | CXF wants a **Base32** string (RFC 4648, upper case); if Apple gives raw bytes, Base32-encode them |
| passkey `key` | `Data` | PKCS#8 DER of a P-256 key, base64url (both the 67-byte and the 138-byte form with public key import) |
| `period`, `digits` | `UInt` | JSON numbers |
| `algorithm` | enum | lower case `sha1`, `sha256`, `sha512` |
| `EditableField.value` | `String` | always a JSON string (booleans as `"true"`/`"false"`) |
| `fieldType` | enum | `string`, `concealed-string`, `email`, `number`, `boolean`, `date`, `year-month` (`YYYY-MM`), `wifi-network-security-type`, `country-code`, `subdivision-code` |

## Keys

| Swift (to confirm) | CXF JSON key |
|---|---|
| `ASExportedCredentialData.accounts` | `accounts` (plus header: `version {major:1, minor:0}`, `exporterRpId`, `exporterDisplayName`, `timestamp`; the importer only needs `version.major == 1` and `accounts`) |
| account `id`, `userName`, `email`, `fullName`, `collections`, `items` | `id`, `username`, `email`, `fullName`, `collections`, `items` |
| item `id`, `created`, `lastModified`, `title`, `subtitle`, `favorite`, `scope`, `credentials`, `tags` | `id`, `creationAt`, `modifiedAt`, `title`, `subtitle`, `favorite`, `scope`, `credentials`, `tags` |
| scope `urls: [URL]` | `scope.urls: [String]` (`absoluteString`); `androidApps` is `[]` |
| credential enum case `.basicAuthentication` | `{"type":"basic-auth","username":EF,"password":EF}` |
| `.creditCard` | `"credit-card"`: `number`, `fullName`, `cardType`, `verificationNumber`, `pin`, `expiryDate` (year-month), `validFrom` |
| `.passkey` (`credentialID`, `relyingPartyIdentifier`, `userName`, `userDisplayName`, `userHandle`, `key`) | `"passkey"`: `credentialId`, `rpId`, `username`, `userDisplayName`, `userHandle`, `key` |
| `.totp` | `"totp"`: `secret`, `period`, `digits`, `algorithm`, `username`, `issuer` |
| `.note` | `"note"`: `content` (EF string) |
| `.wifi` | `"wifi"`: `ssid`, `networkSecurityType`, `passphrase`, `hidden` |
| `.apiKey` | `"api-key"`: `key`, `username`, `keyType`, `url`, `validFrom`, `expiryDate` |
| `.customFields` | `"custom-fields"`: `fields: [EF]` |
| `.generatedPassword` | `"generated-password"`: `password` (plain string, not an EF) |
| other cases (ssh-key, address, passport, drivers-license, identity-document, person-name, file, item-reference) | write them with their CXF `type`; the importer lists them as skipped with the type |

EF (EditableField) = `{"id"?: b64url, "fieldType": "...", "value": "...", "label"?: "..."}`. A bare string where the spec
wants an EF is also read, but write the object.

## What the importer does with it

- Item type by credentials: credit-card, wifi, api-key, basic-auth, generated-password (in that rank), else a bare totp is a
  Login, a lone passkey a Passkey item, a lone note a Note, lone custom-fields a Custom item.
- Passkeys import with signature counter 0 (the spec: importers set zero and never increment). `fido2Extensions`
  (hmac-secret, credBlob, largeBlob) are not carried; each is listed as skipped.
- Collections, `extensions` and `subtitle` are ignored. Android apps in a scope are ignored.
- Export side (`beebeeb_pass::export::cxf_document`): Pass passkeys have no signature counter field and always sign
  with counter 0, so none has to be left out. If a counter is ever added, exclude non-zero ones there and tell the user.

## Known gaps in the Pass exporter (crates/beebeeb-pass/src/export.rs, not changed here)

- `credit-card.number` is written with `fieldType: "string"`; the spec says `concealed-string`.
- `wifi.networkSecurityType` is written as `wifi-network-security-type` even when the Pass value is free text; the spec
  enum is `unsecured`, `wpa-personal`, `wpa2-personal`, `wpa3-personal`, `wep` (otherwise use `string`).
- `hidden`, `cardType`, `validFrom` of cards/wifi/api keys are not exported as typed members (they travel as custom fields).
- `tests/cxf_spec.rs::export_has_the_spec_shapes` pins the first gap; remove it from the list when fixed.
