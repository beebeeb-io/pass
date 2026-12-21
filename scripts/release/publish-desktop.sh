#!/usr/bin/env bash
# publish-desktop.sh [--dry-run] <version> [<dir>]   (<dir> holds the four assets; default: current directory)
# Publishes the desktop release assets in <dir> as a PUBLIC release pass-desktop-v<version> on
# beebeeb-io/releases (never beebeeb-io/pass). Uses gh and the caller's gh login only.
#
# Order: refusal checks (all read-only) -> draft release -> upload the four assets -> download them
# back into a temp dir and re-verify sha256 -> publish -> print the four public URLs.
# --dry-run runs every read-only check and prints the gh commands instead of running them.
# Run it from the root of a checkout of beebeeb-io/pass. Release notes come from
# docs/release-notes/pass-desktop-<version>.md in that checkout, not from <dir>.
set -euo pipefail

REPO="beebeeb-io/releases"
DRY=0
if [ "${1:-}" = "--dry-run" ]; then DRY=1; shift; fi
[ $# -eq 1 ] || [ $# -eq 2 ] || { echo "usage: $0 [--dry-run] <version> [<dir>]" >&2; exit 2; }
VERSION="$1"; DIR="${2:-.}"

fail() { echo "FAILED: $*" >&2; exit 1; }
say() { echo "==> $*"; }

[[ "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "version '$VERSION' is not x.y.z"
[ -d "$DIR" ] || fail "'$DIR' is not a directory"
command -v gh >/dev/null || fail "gh is not installed"
command -v git >/dev/null || fail "git is not installed"

TAG="pass-desktop-v$VERSION"
ASSETS=(
  "beebeeb-pass-macos-universal-$VERSION.dmg"
  "beebeeb-pass-macos-universal-$VERSION.dmg.sha256"
  "beebeeb-pass-setup-windows-$VERSION.exe"
  "beebeeb-pass-setup-windows-$VERSION.exe.sha256"
)
ROOT="$(git rev-parse --show-toplevel 2>/dev/null)" || fail "not inside a git checkout of beebeeb-io/pass"
NOTES="$ROOT/docs/release-notes/pass-desktop-$VERSION.md"

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

sha_of() { if command -v sha256sum >/dev/null; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi; }

# Compare a file with the hash in its .sha256 sidecar ("<hex>  <name>").
check_sha() { # <file> <sidecar>
  local want got
  local line name
  line="$(head -n1 "$2" | tr -d '\r')"
  want="$(printf '%s' "$line" | awk '{print tolower($1)}')"
  name="$(printf '%s' "$line" | awk '{sub(/^[^ \t]+[ \t]+\*?/,""); print}')"
  [[ "$want" =~ ^[0-9a-f]{64}$ ]] || fail "$(basename "$2") does not start with a sha256"
  [ "$name" = "$(basename "$1")" ] || fail "$(basename "$2") names '$name', expected '$(basename "$1")'"
  got="$(sha_of "$1")"
  [ "$want" = "$got" ] || fail "sha256 mismatch for $(basename "$1"): file $got, $(basename "$2") $want"
}

# ---- refusal checks (read-only) ----
say "checks for $TAG"
git rev-parse --git-dir >/dev/null 2>&1 || fail "not inside a git checkout of beebeeb-io/pass"
tag_sha="$(git ls-remote --tags origin "refs/tags/$TAG^{}" | awk '{print $1}')"
[ -n "$tag_sha" ] || tag_sha="$(git ls-remote --tags origin "refs/tags/$TAG" | awk '{print $1}')"
[ -n "$tag_sha" ] || fail "tag $TAG is not on origin"
git fetch -q origin main || fail "cannot fetch origin/main"
git cat-file -e "$tag_sha^{commit}" 2>/dev/null || git fetch -q origin "refs/tags/$TAG:refs/tags/$TAG" || fail "cannot fetch tag $TAG"
git merge-base --is-ancestor "$tag_sha" origin/main || fail "tag $TAG ($tag_sha) is not an ancestor of origin/main"

for a in "${ASSETS[@]}"; do
  [ -f "$DIR/$a" ] || fail "missing asset $DIR/$a"
done
check_sha "$DIR/${ASSETS[0]}" "$DIR/${ASSETS[1]}"
check_sha "$DIR/${ASSETS[2]}" "$DIR/${ASSETS[3]}"

rv_out="$(gh release view "$TAG" -R "$REPO" 2>&1)" && rv=0 || rv=$?
if [ "$rv" = 0 ]; then
  fail "release $TAG already exists on $REPO (half-made draft? gh release delete $TAG -R $REPO, then rerun)"
elif ! printf '%s' "$rv_out" | grep -qi "release not found"; then
  fail "gh release view failed (auth or network?): $rv_out"
fi

command -v spctl >/dev/null || fail "spctl not found: run this on a Mac to check the dmg signature"
spctl -a -t open --context context:primary-signature "$DIR/${ASSETS[0]}" || fail "dmg is not signed and notarized (spctl)"
# Authenticode: osslsigncode needs a CA bundle that holds Microsoft's roots (and the timestamp CA), or it cannot
# chain the signature. Bundle = this Mac's system roots + optional BB_AUTHENTICODE_CAFILE (PEM, e.g. the Microsoft
# Identity Verification Root CA 2020 and the timestamp root). We require: chain verifies, signer CN=Initlabs B.V.
command -v osslsigncode >/dev/null || fail "osslsigncode not installed (brew install osslsigncode): cannot verify the exe's Authenticode signature"
CABUNDLE="$TMP/authenticode-ca.pem"
: >"$CABUNDLE"
if command -v security >/dev/null; then
  security find-certificate -a -p /System/Library/Keychains/SystemRootCertificates.keychain >>"$CABUNDLE" 2>/dev/null || true
  security find-certificate -a -p /Library/Keychains/System.keychain >>"$CABUNDLE" 2>/dev/null || true
fi
# Microsoft Identity Verification Root Certificate Authority 2020 (public root, not in the macOS trust store; it
# anchors the Artifact Signing chain). SHA-1 F40042E2E5F7E8EF8189FED15519AECE42C3BFA2, valid until 2045-04-16.
cat >>"$CABUNDLE" <<'PEM'
-----BEGIN CERTIFICATE-----
MIIFzDCCA7SgAwIBAgIQVJjS0dRbGZVIE3nIEcCHmTANBgkqhkiG9w0BAQwFADB3
MQswCQYDVQQGEwJVUzEeMBwGA1UEChMVTWljcm9zb2Z0IENvcnBvcmF0aW9uMUgw
RgYDVQQDEz9NaWNyb3NvZnQgSWRlbnRpdHkgVmVyaWZpY2F0aW9uIFJvb3QgQ2Vy
dGlmaWNhdGUgQXV0aG9yaXR5IDIwMjAwHhcNMjAwNDE2MTgzNjE2WhcNNDUwNDE2
MTg0NDQwWjB3MQswCQYDVQQGEwJVUzEeMBwGA1UEChMVTWljcm9zb2Z0IENvcnBv
cmF0aW9uMUgwRgYDVQQDEz9NaWNyb3NvZnQgSWRlbnRpdHkgVmVyaWZpY2F0aW9u
IFJvb3QgQ2VydGlmaWNhdGUgQXV0aG9yaXR5IDIwMjAwggIiMA0GCSqGSIb3DQEB
AQUAA4ICDwAwggIKAoICAQCzkSoHgwZn/Z6d4MfAt6TmQgR/D6bbX/vVWtdFoPt3
C/CA86ZtWk15U9ighoRXRSDHolT7x6K/isduNfOiFcQvTuNKhZZJDf++mdgU9rwn
B+5Cmyv1C5IG5P1pE2WokXLymITrgz0O5NdxEkghyw3t9kdJt5v5yccXtoRP/7is
mtdzZ0mF44a9N0DQJYbU3rXCbWJq1al4vC1vSfnlbBQU/RTH02UWN97LbrxeKY39
YpsVLNYF5rmJMjOjYsfX1lJnCMQu9FYrnguHzOyntKaq6wXNGVelOgsEJxyRZ54t
Yi0vHr7awCDLBBnKM/uJvpjicqByNb554ZyDb+RtF2+Q8z0AhnU4jtDgSZq729P4
MMrVV4hoTXLTv21/cdj9vQ2ukmRIt1tveSa1zZuVIYTR7w8yPXtXjPNFB0x84F4Y
DjV2i22eyzZ0qwX44HNdMlaUZ5clCsY1PZSX58FEi4D9wfj0dBnlMPYG+yFXPgYc
i2sVhidJe4KTylnodUfoPzj0x1N5oLa04lxR771fOMET5ngMlVouxUBZKMwPJMDs
ugl3I5k4prYc2se6ILbXN9h/N68I4ztx225zG32ZcrDkhjNZdLUWAHtQbcaGE9r9
xDmCPSQAmmDaupTABVEsNKxQmROHu7MFgLJNMAJcuCaDXbRjc++uI5VPYCi+N9Vb
pQIDAQABo1QwUjAOBgNVHQ8BAf8EBAMCAYYwDwYDVR0TAQH/BAUwAwEB/zAdBgNV
HQ4EFgQUyH7SaoUqG8oZmAQHJ89QEE9oqKIwEAYJKwYBBAGCNxUBBAMCAQAwDQYJ
KoZIhvcNAQEMBQADggIBAK9q3eYZ5y2UQxlOy+lQlWSlA5ECi+I2gDsVolLCFhm2
alpddEMw9Jv/YHQJsSEekBZtxSSPXGaIY/RPzH3yEkxAEIsBn9qpyK7ylRvPnQXr
ST50oGhb5VYsZRyCflPaVtlGF3mSRcQQNghSKRfLL6byftRpJIoej7BzDcwcSquy
qu2nkWMBZCKoMrh+MiizZ3MtkbTcMQEL90cKpvHXSu1WYMQsCKN7QLC8dCdSh9a+
iN03ioluZ4gd9cldoP62qzqA1xqXPBc2IkEerE3Vg+Y8OL1PMOlUqdO2BMMydmG7
sBjFKxizwIDVt5WwXlFNIvzsWKro2JS0pS7tkt7nGHwhV91VY/e/bc0f0qZ3KHDH
4ls6WwjSW07IAJaz4YM2r4YKZVx09ursemp0oPBL7u+Uo6xQ8oft1zowg8n7fVe+
5eP4QcrlZK6zo+xY7IWazO+56vNWGLlcc5qvxXcXg1nbNxoYclSlQdK2I3WjQ5rl
d3yWebdBjb/s3ICgn9F3dVhfNRPgJRpnC33OJfoHCuRhIdjUHOUHxjaZ9JbQxhX+
Ts3Xroud2xb9BMaSvdSI5qmjqrv3ZDg7X8wM0DW+dBkDpsWqTKJhNoI+HfMrvJdd
20t4Oy31O+9gI+j17AsjNpWvmGa/U9N7uGlKKpZmacSUxvRfbqyYeIiABlyisu2i
-----END CERTIFICATE-----
PEM
if [ -n "${BB_AUTHENTICODE_CAFILE:-}" ]; then
  [ -f "$BB_AUTHENTICODE_CAFILE" ] || fail "BB_AUTHENTICODE_CAFILE $BB_AUTHENTICODE_CAFILE not found"
  cat "$BB_AUTHENTICODE_CAFILE" >>"$CABUNDLE"
fi
sig_rc=0
sig_out="$(osslsigncode verify -CAfile "$CABUNDLE" -TSA-CAfile "$CABUNDLE" -in "$DIR/${ASSETS[2]}" 2>&1)" || sig_rc=$?
# the overall verdict is the exit code and the final "Succeeded" line (a tampered file still prints "Signature verification: ok" for its signer)
{ [ "$sig_rc" = 0 ] && printf '%s' "$sig_out" | tail -n 1 | grep -q '^Succeeded$'; } \
  || fail "exe has no valid Authenticode signature (osslsigncode; set BB_AUTHENTICODE_CAFILE to a PEM with the Microsoft roots if the chain is the problem): $(printf '%s' "$sig_out" | tail -n 5)"
printf '%s' "$sig_out" | grep -Eq 'Subject:.*CN ?= ?Initlabs B\.V\.' \
  || fail "exe is signed, but not by CN=Initlabs B.V."

[ -f "$NOTES" ] || fail "release notes file $NOTES not found"
say "all checks passed"

FILES=()
for a in "${ASSETS[@]}"; do FILES+=("$DIR/$a"); done

if [ "$DRY" = 1 ]; then
  say "dry run: would run"
  echo "gh release create $TAG -R $REPO --draft --title \"Beebeeb Pass $VERSION\" --notes-file $NOTES"
  echo "gh release upload $TAG -R $REPO ${FILES[*]}"
  echo "gh release download $TAG -R $REPO -D <tmp>   # then re-verify sha256"
  echo "gh release edit $TAG -R $REPO --draft=false --latest"
  for a in "${ASSETS[@]}"; do echo "https://github.com/$REPO/releases/download/$TAG/$a"; done
  exit 0
fi

# ---- draft, upload, verify, publish ----
say "creating draft release"
gh release create "$TAG" -R "$REPO" --draft --title "Beebeeb Pass $VERSION" --notes-file "$NOTES" >/dev/null \
  || fail "could not create draft release $TAG"
say "uploading four assets"
gh release upload "$TAG" -R "$REPO" "${FILES[@]}" || fail "upload failed; draft $TAG left on $REPO for inspection"

say "downloading back to verify"
mkdir "$TMP/dl"
gh release download "$TAG" -R "$REPO" -D "$TMP/dl" || fail "download of draft failed; draft $TAG left unpublished"
n="$(find "$TMP/dl" -type f | wc -l | tr -d ' ')"
[ "$n" = 4 ] || fail "draft has $n assets, expected 4; draft $TAG left unpublished"
for a in "${ASSETS[@]}"; do
  [ -f "$TMP/dl/$a" ] || fail "draft is missing $a; left unpublished"
  cmp -s "$TMP/dl/$a" "$DIR/$a" || fail "downloaded $a differs from local; draft left unpublished"
done
check_sha "$TMP/dl/${ASSETS[0]}" "$TMP/dl/${ASSETS[1]}"
check_sha "$TMP/dl/${ASSETS[2]}" "$TMP/dl/${ASSETS[3]}"

say "publishing"
gh release edit "$TAG" -R "$REPO" --draft=false --latest >/dev/null || fail "could not publish $TAG"
for a in "${ASSETS[@]}"; do echo "https://github.com/$REPO/releases/download/$TAG/$a"; done
