#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
CRATE_DIR="$(cd "$SCRIPT_DIR/../.." && pwd)"
WORKSPACE_DIR="$(cd "$CRATE_DIR/../.." && pwd)"
TARGET_DIR="${CARGO_TARGET_DIR:-$WORKSPACE_DIR/target}"

ARCH="${ARCH:-x86_64}"
VERSION="${GITHUB_REF_NAME:-}"
BINARY_PATH=""
OUT_DIR="$WORKSPACE_DIR/dist"
GITHUB_REPO="${GITHUB_REPOSITORY:-al-ula/richmark}"
UPDATE_TAG="latest"
UPDATE_INFO=""
ENABLE_ZSYNC=1
APPIMAGETOOL="${APPIMAGETOOL:-}"
DOWNLOAD_APPIMAGETOOL=0
JOBS="4"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --version)
      shift
      VERSION="${1:-}"
      ;;
    --binary)
      shift
      BINARY_PATH="${1:-}"
      ;;
    --out-dir)
      shift
      OUT_DIR="${1:-}"
      ;;
    --repo)
      shift
      GITHUB_REPO="${1:-}"
      ;;
    --update-tag)
      shift
      UPDATE_TAG="${1:-}"
      ;;
    --update-info)
      shift
      UPDATE_INFO="${1:-}"
      ;;
    --no-zsync)
      ENABLE_ZSYNC=0
      ;;
    --appimagetool)
      shift
      APPIMAGETOOL="${1:-}"
      ;;
    --download-appimagetool)
      DOWNLOAD_APPIMAGETOOL=1
      ;;
    --jobs)
      shift
      JOBS="${1:-4}"
      ;;
    -h|--help)
      cat <<'EOF'
Usage: ./crates/richmark/packaging/linux/build-appimage.sh [options]

Options:
  --version TAG              Version label for the AppImage filename (default: GITHUB_REF_NAME or v<Cargo.toml version>)
  --binary PATH              Path to a prebuilt richmark release binary (default: builds with cargo --release --locked)
  --out-dir DIR              Output directory for artifacts (default: ./dist)
  --repo OWNER/REPO          GitHub repository for gh-releases-zsync metadata (default: GITHUB_REPOSITORY or al-ula/richmark)
  --update-tag TAG           GitHub release tag channel in zsync update info (default: latest)
  --update-info STRING       Explicit AppImage update information string
  --no-zsync                 Skip embedding update info and generating .zsync metadata
  --appimagetool PATH        Path to appimagetool binary
  --download-appimagetool    Download appimagetool from AppImage/appimagetool continuous release if unavailable
  --jobs N                   Parallel Cargo build jobs when building the binary (default: 4)
EOF
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      exit 1
      ;;
  esac
  shift
done

if [[ "$ARCH" != "x86_64" ]]; then
  echo "error: unsupported AppImage architecture '$ARCH' (expected x86_64)" >&2
  exit 1
fi

if [[ -z "$VERSION" ]]; then
  CRATE_VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$CRATE_DIR/Cargo.toml" | head -n 1)"
  if [[ -z "$CRATE_VERSION" ]]; then
    echo "error: could not determine version from $CRATE_DIR/Cargo.toml" >&2
    exit 1
  fi
  VERSION="v${CRATE_VERSION}"
fi

WORK_DIR="$(mktemp -d)"
cleanup() {
  rm -rf "$WORK_DIR"
}
trap cleanup EXIT

if [[ -z "$BINARY_PATH" ]]; then
  echo "Building richmark release binary..."
  (cd "$WORKSPACE_DIR" && cargo build -p richmark --release --locked -j "$JOBS")
  BINARY_PATH="$TARGET_DIR/release/richmark"
fi

if [[ ! -x "$BINARY_PATH" ]]; then
  echo "error: richmark binary not found or not executable at '$BINARY_PATH'" >&2
  exit 1
fi
BINARY_PATH="$(cd "$(dirname "$BINARY_PATH")" && pwd)/$(basename "$BINARY_PATH")"

if [[ -z "$APPIMAGETOOL" ]]; then
  if command -v appimagetool >/dev/null 2>&1; then
    APPIMAGETOOL="$(command -v appimagetool)"
  elif [[ "$DOWNLOAD_APPIMAGETOOL" -eq 1 ]]; then
    APPIMAGETOOL="$WORK_DIR/appimagetool-${ARCH}.AppImage"
    echo "Downloading appimagetool (${ARCH})..."
    curl -fsSL \
      "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-${ARCH}.AppImage" \
      -o "$APPIMAGETOOL"
    chmod +x "$APPIMAGETOOL"
  else
    echo "error: appimagetool not found on PATH (pass --appimagetool PATH or --download-appimagetool)" >&2
    exit 1
  fi
else
  if [[ ! -x "$APPIMAGETOOL" ]]; then
    echo "error: appimagetool not found or not executable at '$APPIMAGETOOL'" >&2
    exit 1
  fi
  APPIMAGETOOL="$(cd "$(dirname "$APPIMAGETOOL")" && pwd)/$(basename "$APPIMAGETOOL")"
fi

if [[ "$ENABLE_ZSYNC" -eq 1 && -z "$UPDATE_INFO" ]]; then
  if [[ "$GITHUB_REPO" != */* ]]; then
    echo "error: --repo must be in OWNER/REPO format (got '$GITHUB_REPO')" >&2
    exit 1
  fi
  REPO_OWNER="${GITHUB_REPO%%/*}"
  REPO_NAME="${GITHUB_REPO#*/}"
  UPDATE_INFO="gh-releases-zsync|${REPO_OWNER}|${REPO_NAME}|${UPDATE_TAG}|Richmark-*-${ARCH}.AppImage.zsync"
fi

if [[ "$ENABLE_ZSYNC" -eq 1 ]] && ! command -v zsyncmake >/dev/null 2>&1; then
  echo "note: zsyncmake not found on PATH; relying on appimagetool's bundled zsyncmake" >&2
fi

APPDIR="$WORK_DIR/Richmark.AppDir"
mkdir -p \
  "$APPDIR/usr/bin" \
  "$APPDIR/usr/share/applications" \
  "$APPDIR/usr/share/icons/hicolor/256x256/apps" \
  "$APPDIR/usr/share/icons/hicolor/scalable/apps" \
  "$APPDIR/usr/share/metainfo"

install -m 0755 "$BINARY_PATH" "$APPDIR/usr/bin/richmark"
install -m 0644 "$SCRIPT_DIR/io.github.al_ula.Richmark.desktop" \
  "$APPDIR/io.github.al_ula.Richmark.desktop"
install -m 0644 "$SCRIPT_DIR/io.github.al_ula.Richmark.desktop" \
  "$APPDIR/usr/share/applications/io.github.al_ula.Richmark.desktop"
install -m 0644 "$SCRIPT_DIR/richmark.svg" \
  "$APPDIR/usr/share/icons/hicolor/scalable/apps/richmark.svg"

ICON_PNG="$APPDIR/richmark.png"
if command -v rsvg-convert >/dev/null 2>&1; then
  rsvg-convert -w 256 -h 256 "$SCRIPT_DIR/richmark.svg" -o "$ICON_PNG"
elif command -v inkscape >/dev/null 2>&1; then
  inkscape "$SCRIPT_DIR/richmark.svg" --export-type=png --export-filename="$ICON_PNG" -w 256 -h 256 >/dev/null 2>&1
elif command -v magick >/dev/null 2>&1; then
  magick -background none "$SCRIPT_DIR/richmark.svg" -resize 256x256 "$ICON_PNG"
else
  echo "error: SVG-to-PNG converter required for AppImage .DirIcon (install librsvg2-bin for rsvg-convert)" >&2
  exit 1
fi
install -m 0644 "$ICON_PNG" "$APPDIR/usr/share/icons/hicolor/256x256/apps/richmark.png"
ln -s "richmark.png" "$APPDIR/.DirIcon"

# appimagetool expects <desktop-basename>.appdata.xml in usr/share/metainfo.
install -m 0644 "$SCRIPT_DIR/io.github.al_ula.Richmark.metainfo.xml" \
  "$APPDIR/usr/share/metainfo/io.github.al_ula.Richmark.appdata.xml"

cat >"$APPDIR/AppRun" <<'EOF'
#!/bin/sh
set -eu
HERE="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
exec "${HERE}/usr/bin/richmark" "$@"
EOF
chmod 0755 "$APPDIR/AppRun"

if command -v desktop-file-validate >/dev/null 2>&1; then
  desktop-file-validate "$APPDIR/io.github.al_ula.Richmark.desktop"
fi

if command -v appstreamcli >/dev/null 2>&1; then
  appstreamcli validate --no-net "$APPDIR/usr/share/metainfo/io.github.al_ula.Richmark.appdata.xml"
fi

mkdir -p "$OUT_DIR"
OUT_DIR="$(cd "$OUT_DIR" && pwd)"

APPIMAGE_NAME="Richmark-${VERSION}-${ARCH}.AppImage"
APPIMAGETOOL_ARGS=()
if [[ "$ENABLE_ZSYNC" -eq 1 ]]; then
  APPIMAGETOOL_ARGS+=("-u" "$UPDATE_INFO")
fi

# Run inside OUT_DIR with a bare output filename so zsyncmake records the basename
# in the .zsync Filename header and writes the .zsync file alongside the AppImage.
echo "Packaging ${APPIMAGE_NAME}..."
(
  cd "$OUT_DIR"
  ARCH="$ARCH" APPIMAGE_EXTRACT_AND_RUN=1 \
    "$APPIMAGETOOL" "${APPIMAGETOOL_ARGS[@]}" "$APPDIR" "$APPIMAGE_NAME"
)

if [[ ! -f "$OUT_DIR/$APPIMAGE_NAME" ]]; then
  echo "error: expected AppImage not found at '$OUT_DIR/$APPIMAGE_NAME'" >&2
  exit 1
fi

if [[ "$ENABLE_ZSYNC" -eq 1 ]]; then
  ZSYNC_FILE="$OUT_DIR/${APPIMAGE_NAME}.zsync"
  if [[ ! -f "$ZSYNC_FILE" ]]; then
    echo "error: expected zsync file not found at '$ZSYNC_FILE'" >&2
    exit 1
  fi
  if command -v readelf >/dev/null 2>&1; then
    if ! readelf -p .upd_info "$OUT_DIR/$APPIMAGE_NAME" 2>/dev/null | grep -Fq "$UPDATE_INFO"; then
      echo "error: embedded .upd_info does not match expected update info: $UPDATE_INFO" >&2
      exit 1
    fi
  fi
fi

(
  cd "$OUT_DIR"
  sha256sum "$APPIMAGE_NAME" > "${APPIMAGE_NAME}.sha256"
)

echo "Built AppImage artifacts in $OUT_DIR:"
echo "  $APPIMAGE_NAME"
echo "  ${APPIMAGE_NAME}.sha256"
if [[ "$ENABLE_ZSYNC" -eq 1 ]]; then
  echo "  ${APPIMAGE_NAME}.zsync"
fi
