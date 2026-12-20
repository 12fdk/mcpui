#!/usr/bin/env bash
# Bump the version, build + notarize the DMG, and publish a GitHub release.
# Run on the Mac, from a clean, up-to-date main:
#
#   make release              # patch bump (0.1.0 -> 0.1.1)
#   make release BUMP=minor   # 0.1.0 -> 0.2.0
#   make release BUMP=major   # 0.1.0 -> 1.0.0
#
# If the build fails, the release commit and tag are removed again and
# nothing is pushed. Secrets come from the vault through bao-dotenv.
set -euo pipefail

# next_version <x.y.z> <patch|minor|major>
next_version() {
  local major minor patch
  IFS=. read -r major minor patch <<<"$1"
  case "$2" in
    patch) echo "$major.$minor.$((patch + 1))" ;;
    minor) echo "$major.$((minor + 1)).0" ;;
    major) echo "$((major + 1)).0.0" ;;
    *) echo "BUMP must be patch, minor or major, not '$2'" >&2; return 1 ;;
  esac
}

if [[ "${1:-}" == --selftest ]]; then
  [[ $(next_version 0.1.9 patch) == 0.1.10 ]]
  [[ $(next_version 0.1.9 minor) == 0.2.0 ]]
  [[ $(next_version 1.4.2 major) == 2.0.0 ]]
  ! next_version 0.1.0 huge 2>/dev/null
  echo "release.sh selftest ok"
  exit 0
fi

BUMP=${1:-patch}
cd "$(dirname "$0")/.."

echo "==> checks"
[[ $(git branch --show-current) == main ]] || { echo "release from main only" >&2; exit 1; }
[[ -z $(git status --porcelain) ]] || { echo "working tree is not clean" >&2; exit 1; }
git fetch -q origin main
[[ $(git rev-parse HEAD) == $(git rev-parse origin/main) ]] || { echo "main is not in sync with origin/main" >&2; exit 1; }

OLD=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
NEW=$(next_version "$OLD" "$BUMP")
TAG=v$NEW
git rev-parse -q --verify "refs/tags/$TAG" >/dev/null && { echo "tag $TAG exists" >&2; exit 1; }
echo "==> $OLD -> $NEW"

# Only the first `version = ` line, which is [package].
sed -i '' "1,/^version = /s/^version = \".*\"/version = \"$NEW\"/" Cargo.toml
cargo update -q -p mcpui # syncs Cargo.lock (only the mcpui entry)
git commit -qam "Release $TAG"
git tag -a "$TAG" -m "MCPUI $NEW"

undo() {
  echo "==> release failed: removing the local commit and tag $TAG" >&2
  git tag -d "$TAG" >/dev/null
  git reset -q --hard HEAD~1
}
trap undo ERR
bao-dotenv run -- scripts/make-dmg.sh
trap - ERR

DMG=dist/MCPUI-$NEW.dmg
(cd dist && shasum -a 256 "MCPUI-$NEW.dmg" > "MCPUI-$NEW.dmg.sha256")

echo "==> publish $TAG"
git push -q origin main "$TAG"
gh release create "$TAG" "$DMG" "$DMG.sha256" --title "MCPUI $NEW" --generate-notes --verify-tag
echo "==> released $TAG"
