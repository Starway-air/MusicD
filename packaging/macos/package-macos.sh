#!/usr/bin/env bash
set -euo pipefail

VERSION=""
ARCH=""
BINARY=""
OUTPUT_DIR=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --version)
      VERSION="${2#v}"
      shift 2
      ;;
    --arch)
      ARCH="$2"
      shift 2
      ;;
    --binary)
      BINARY="$2"
      shift 2
      ;;
    --output-dir)
      OUTPUT_DIR="$2"
      shift 2
      ;;
    *)
      echo "Unknown argument: $1" >&2
      exit 1
      ;;
  esac
done

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"

if [[ -z "$VERSION" ]]; then
  VERSION="$(python3 - "$REPO_ROOT/Cargo.toml" <<'PY'
import re, sys
with open(sys.argv[1], "r", encoding="utf-8") as f:
    text = f.read()
m = re.search(r'(?ms)^\[workspace\.package\].*?^version\s*=\s*"([^"]+)"', text)
if not m:
    raise SystemExit("Unable to parse version from Cargo.toml")
print(m.group(1).lstrip("v"))
PY
)"
fi

if [[ -z "$ARCH" ]]; then
  case "$(uname -m)" in
    arm64|aarch64) ARCH="arm64" ;;
    x86_64|amd64) ARCH="x86_64" ;;
    *) echo "Unsupported macOS architecture: $(uname -m)" >&2; exit 1 ;;
  esac
fi

if [[ -z "$BINARY" ]]; then
  if [[ "$ARCH" == "arm64" && -f "$REPO_ROOT/target/aarch64-apple-darwin/release/musicdesk" ]]; then
    BINARY="$REPO_ROOT/target/aarch64-apple-darwin/release/musicdesk"
  elif [[ "$ARCH" == "x86_64" && -f "$REPO_ROOT/target/x86_64-apple-darwin/release/musicdesk" ]]; then
    BINARY="$REPO_ROOT/target/x86_64-apple-darwin/release/musicdesk"
  else
    BINARY="$REPO_ROOT/target/release/musicdesk"
  fi
fi

if [[ ! -f "$BINARY" ]]; then
  echo "macOS binary not found: $BINARY" >&2
  exit 1
fi

OUTPUT_DIR="${OUTPUT_DIR:-$REPO_ROOT/dist}"
mkdir -p "$OUTPUT_DIR"
OUTPUT_DIR="$(cd "$OUTPUT_DIR" && pwd)"

WORK_DIR="$(mktemp -d)"
cleanup() {
  rm -rf "$WORK_DIR"
}
trap cleanup EXIT

APP_BUNDLE="$WORK_DIR/MusicDesk.app"
CONTENTS_DIR="$APP_BUNDLE/Contents"
MACOS_DIR="$CONTENTS_DIR/MacOS"
RESOURCES_DIR="$CONTENTS_DIR/Resources"
mkdir -p "$MACOS_DIR" "$RESOURCES_DIR"

cp "$BINARY" "$MACOS_DIR/musicdesk"
chmod +x "$MACOS_DIR/musicdesk"

sed "s/__VERSION__/${VERSION}/g" "$SCRIPT_DIR/Info.plist.template" > "$CONTENTS_DIR/Info.plist"

for doc in README.md LICENSE; do
  if [[ -f "$REPO_ROOT/$doc" ]]; then
    cp "$REPO_ROOT/$doc" "$RESOURCES_DIR/$doc"
  fi
done
if [[ -d "$REPO_ROOT/licenses" ]]; then
  cp -R "$REPO_ROOT/licenses" "$RESOURCES_DIR/licenses"
fi

# Build AppIcon.icns from the repository's master 1024x1024 app icon using native macOS tools.
ICONSET_DIR="$WORK_DIR/AppIcon.iconset"
mkdir -p "$ICONSET_DIR"
BASE_PNG="$REPO_ROOT/apps/musicdesk/assets/app-icon.png"
if [[ ! -f "$BASE_PNG" ]]; then
  echo "macOS master app icon not found: $BASE_PNG" >&2
  exit 1
fi

for px in 16 32 128 256 512; do
  sips -z "$px" "$px" "$BASE_PNG" --out "$ICONSET_DIR/icon_${px}x${px}.png" >/dev/null
  px2=$((px * 2))
  sips -z "$px2" "$px2" "$BASE_PNG" --out "$ICONSET_DIR/icon_${px}x${px}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET_DIR" -o "$RESOURCES_DIR/AppIcon.icns"

SIGN_IDENTITY="${APPLE_SIGNING_IDENTITY:-}"
if [[ -n "$SIGN_IDENTITY" ]]; then
  codesign --force --deep --options runtime --timestamp --sign "$SIGN_IDENTITY" "$APP_BUNDLE"
else
  codesign --force --deep --sign - "$APP_BUNDLE"
fi

ZIP_NAME="MusicDesk-${VERSION}-macos-${ARCH}.zip"
DMG_NAME="MusicDesk-${VERSION}-macos-${ARCH}.dmg"
ZIP_PATH="$OUTPUT_DIR/$ZIP_NAME"
DMG_PATH="$OUTPUT_DIR/$DMG_NAME"

rm -f "$ZIP_PATH" "$DMG_PATH"
ditto -c -k --sequesterRsrc --keepParent "$APP_BUNDLE" "$ZIP_PATH"

DMG_STAGE="$WORK_DIR/dmg-stage"
mkdir -p "$DMG_STAGE"
cp -R "$APP_BUNDLE" "$DMG_STAGE/MusicDesk.app"
ln -s /Applications "$DMG_STAGE/Applications"

hdiutil create \
  -volname "MusicDesk ${VERSION}" \
  -srcfolder "$DMG_STAGE" \
  -ov \
  -format UDZO \
  "$DMG_PATH" >/dev/null

if [[ -n "$SIGN_IDENTITY" ]]; then
  codesign --force --timestamp --sign "$SIGN_IDENTITY" "$DMG_PATH"
  if [[ -n "${APPLE_ID:-}" && -n "${APPLE_APP_PASSWORD:-}" && -n "${APPLE_TEAM_ID:-}" ]]; then
    xcrun notarytool submit "$DMG_PATH" \
      --apple-id "$APPLE_ID" \
      --password "$APPLE_APP_PASSWORD" \
      --team-id "$APPLE_TEAM_ID" \
      --wait
    xcrun stapler staple "$DMG_PATH"
    xcrun stapler staple "$APP_BUNDLE"
    rm -f "$ZIP_PATH"
    ditto -c -k --sequesterRsrc --keepParent "$APP_BUNDLE" "$ZIP_PATH"
  fi
fi

echo "macOS packaging complete:"
ls -lh "$ZIP_PATH" "$DMG_PATH"
