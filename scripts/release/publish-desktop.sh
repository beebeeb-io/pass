#!/usr/bin/env bash
# publish-desktop.sh [--dry-run] <version> <dir>
# Publishes the desktop release assets in <dir> as a PUBLIC release pass-desktop-v<version> on
# beebeeb-io/releases (never beebeeb-io/pass). Uses gh and the caller's gh login only.
#
# Order: refusal checks (all read-only) -> draft release -> upload the four assets -> download them
# back into a temp dir and re-verify sha256 -> publish -> print the four public URLs.
# --dry-run runs every read-only check and prints the gh commands instead of running them.
# Run it from the root of a checkout of beebeeb-io/pass.
set -euo pipefail

REPO="beebeeb-io/releases"
DRY=0
if [ "${1:-}" = "--dry-run" ]; then DRY=1; shift; fi
[ $# -eq 2 ] || { echo "usage: $0 [--dry-run] <version> <dir>" >&2; exit 2; }
VERSION="$1"; DIR="$2"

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
  "beebeeb-pass-windows-x64-$VERSION.exe"
  "beebeeb-pass-windows-x64-$VERSION.exe.sha256"
)
NOTES="docs/release-notes/$VERSION.md"

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

sha_of() { if command -v sha256sum >/dev/null; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi; }

# Compare a file with the hash in its .sha256 sidecar ("<hex>  <name>").
check_sha() { # <file> <sidecar>
  local want got
  want="$(awk 'NR==1{print $1}' "$2")"
  [[ "$want" =~ ^[0-9a-f]{64}$ ]] || fail "$(basename "$2") does not start with a sha256"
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

if gh release view "$TAG" -R "$REPO" >/dev/null 2>&1; then
  fail "release $TAG already exists on $REPO"
fi

[ -f "$NOTES" ] || fail "release notes file $NOTES not found (run from the repo root)"
say "all checks passed"

FILES=()
for a in "${ASSETS[@]}"; do FILES+=("$DIR/$a"); done

if [ "$DRY" = 1 ]; then
  say "dry run: would run"
  echo "gh release create $TAG -R $REPO --draft --title \"Beebeeb Pass desktop $VERSION\" --notes-file $NOTES"
  echo "gh release upload $TAG -R $REPO ${FILES[*]}"
  echo "gh release download $TAG -R $REPO -D <tmp>   # then re-verify sha256"
  echo "gh release edit $TAG -R $REPO --draft=false"
  for a in "${ASSETS[@]}"; do echo "https://github.com/$REPO/releases/download/$TAG/$a"; done
  exit 0
fi

# ---- draft, upload, verify, publish ----
say "creating draft release"
gh release create "$TAG" -R "$REPO" --draft --title "Beebeeb Pass desktop $VERSION" --notes-file "$NOTES" >/dev/null \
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
gh release edit "$TAG" -R "$REPO" --draft=false >/dev/null || fail "could not publish $TAG"
for a in "${ASSETS[@]}"; do echo "https://github.com/$REPO/releases/download/$TAG/$a"; done
