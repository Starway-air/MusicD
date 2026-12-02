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

# Generate a clean rounded-blue musical-note AppIcon.icns using native macOS tools.
ICONSET_DIR="$WORK_DIR/AppIcon.iconset"
mkdir -p "$ICONSET_DIR"
BASE_PNG="$WORK_DIR/icon-1024.png"
python3 - "$BASE_PNG" <<'PY'
import math, struct, sys, zlib

size = 1024
margin = 88.0
radius = 200.0
inner = size - margin * 2.0
half = size / 2.0

def inside_rounded_rect(x: float, y: float) -> bool:
    dx = abs(x - half) - (inner / 2.0 - radius)
    dy = abs(y - half) - (inner / 2.0 - radius)
    if dx <= 0.0 or dy <= 0.0:
        return abs(x - half) <= inner / 2.0 and abs(y - half) <= inner / 2.0
    return dx * dx + dy * dy <= radius * radius

def inside_note(x: float, y: float) -> bool:
    # Stem, flag/beam, and tilted note head aligned to tray.rs icon glyph.
    in_stem = 560.0 <= x <= 648.0 and 250.0 <= y <= 730.0
    in_beam = 560.0 <= x <= 790.0 and 245.0 <= y <= 370.0 and (y - 245.0) <= 105.0 + 0.12 * (x - 560.0)
    cx, cy = 472.0, 725.0
    dx = (x - cx) * math.cos(-0.28) - (y - cy) * math.sin(-0.28)
    dy = (x - cx) * math.sin(-0.28) + (y - cy) * math.cos(-0.28)
    in_head = (dx / 150.0) ** 2 + (dy / 108.0) ** 2 <= 1.0
    return in_stem or in_beam or in_head

rows = bytearray()
for y in range(size):
    rows.append(0)
    t = y / (size - 1)
    bg_r = int(52 + (36 - 52) * t)
    bg_g = int(140 + (108 - 140) * t)
    bg_b = int(248 + (235 - 248) * t)
    for x in range(size):
        if inside_rounded_rect(x + 0.5, y + 0.5):
            if inside_note(x + 0.5, y + 0.5):
                rows.extend((255, 255, 255, 255))
            else:
                rows.extend((bg_r, bg_g, bg_b, 255))
        else:
            rows.extend((0, 0, 0, 0))

def chunk(tag: bytes, payload: bytes) -> bytes:
    return struct.pack(">I", len(payload)) + tag + payload + struct.pack(">I", zlib.crc32(tag + payload) & 0xFFFFFFFF)

png = bytearray(b"\x89PNG\r\n\x1a\n")
png.extend(chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)))
png.extend(chunk(b"IDAT", zlib.compress(bytes(rows), 6)))
png.extend(chunk(b"IEND", b""))

with open(sys.argv[1], "wb") as f:
    f.write(png)
PY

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
