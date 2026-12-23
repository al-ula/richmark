#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
cd "$ROOT_DIR"
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT_DIR/../../target}"

PROFILE="debug"
CARGO_FLAGS=()
FETCH_FONTS=0
SERVE=0
PORT="8080"
TOOLCHAIN="nightly"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --release)
      PROFILE="release"
      CARGO_FLAGS+=("--release")
      ;;
    --locked)
      CARGO_FLAGS+=("--locked")
      ;;
    --fetch-fonts)
      FETCH_FONTS=1
      ;;
    --serve)
      SERVE=1
      ;;
    --port)
      shift
      PORT="${1:-8080}"
      ;;
    --toolchain)
      shift
      TOOLCHAIN="${1:-}"
      ;;
    -h|--help)
      cat <<'EOF'
Usage: ./web/build.sh [options]

Options:
  --release            Build the WebAssembly binary in release mode
  --locked             Build using the existing Cargo.lock
  --fetch-fonts        Download fonts into web/fonts/ for offline local serving
  --serve              Start a local HTTP server after building
  --port PORT          Port for --serve (default: 8080)
  --toolchain NAME     Rustup toolchain to use (default: nightly)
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

if ! command -v wasm-bindgen >/dev/null 2>&1; then
  echo "error: wasm-bindgen-cli is required. Install with: cargo install --locked wasm-bindgen-cli" >&2
  exit 1
fi

if ! command -v tsc >/dev/null 2>&1; then
  echo "error: TypeScript (tsc) is required to build the browser session API." >&2
  exit 1
fi

if ! rustup target list --installed --toolchain "$TOOLCHAIN" 2>/dev/null | grep -qx "wasm32-unknown-unknown"; then
  echo "error: wasm32-unknown-unknown target is not installed for toolchain '$TOOLCHAIN'." >&2
  echo "Install with: rustup toolchain install $TOOLCHAIN --target wasm32-unknown-unknown" >&2
  exit 1
fi
TOOLCHAIN="+$TOOLCHAIN"

if [[ "$FETCH_FONTS" -eq 1 ]]; then
  mkdir -p "$SCRIPT_DIR/fonts"
  declare -A FONT_URLS=(
    ["IBMPlexSans-Regular.ttf"]="https://cdn.jsdelivr.net/gh/IBM/plex@master/packages/plex-sans/fonts/complete/ttf/IBMPlexSans-Regular.ttf"
    ["IBMPlexSans-SemiBold.ttf"]="https://cdn.jsdelivr.net/gh/IBM/plex@master/packages/plex-sans/fonts/complete/ttf/IBMPlexSans-SemiBold.ttf"
    ["IBMPlexSans-Bold.ttf"]="https://cdn.jsdelivr.net/gh/IBM/plex@master/packages/plex-sans/fonts/complete/ttf/IBMPlexSans-Bold.ttf"
    ["IBMPlexSans-Italic.ttf"]="https://cdn.jsdelivr.net/gh/IBM/plex@master/packages/plex-sans/fonts/complete/ttf/IBMPlexSans-Italic.ttf"
    ["IBMPlexSans-BoldItalic.ttf"]="https://cdn.jsdelivr.net/gh/IBM/plex@master/packages/plex-sans/fonts/complete/ttf/IBMPlexSans-BoldItalic.ttf"
    ["IBMPlexSerif-Regular.ttf"]="https://cdn.jsdelivr.net/gh/google/fonts@main/ofl/ibmplexserif/IBMPlexSerif-Regular.ttf"
    ["IBMPlexSerif-Bold.ttf"]="https://cdn.jsdelivr.net/gh/google/fonts@main/ofl/ibmplexserif/IBMPlexSerif-Bold.ttf"
    ["IBMPlexSerif-Italic.ttf"]="https://cdn.jsdelivr.net/gh/google/fonts@main/ofl/ibmplexserif/IBMPlexSerif-Italic.ttf"
    ["IBMPlexSerif-BoldItalic.ttf"]="https://cdn.jsdelivr.net/gh/google/fonts@main/ofl/ibmplexserif/IBMPlexSerif-BoldItalic.ttf"
    ["IBMPlexMono-Regular.ttf"]="https://cdn.jsdelivr.net/gh/google/fonts@main/ofl/ibmplexmono/IBMPlexMono-Regular.ttf"
    ["IBMPlexMono-Bold.ttf"]="https://cdn.jsdelivr.net/gh/google/fonts@main/ofl/ibmplexmono/IBMPlexMono-Bold.ttf"
    ["IBMPlexMono-Italic.ttf"]="https://cdn.jsdelivr.net/gh/google/fonts@main/ofl/ibmplexmono/IBMPlexMono-Italic.ttf"
    ["NotoSansHebrew.ttf"]="https://cdn.jsdelivr.net/gh/google/fonts@main/ofl/notosanshebrew/NotoSansHebrew%5Bwdth%2Cwght%5D.ttf"
    ["NotoSansArabic.ttf"]="https://cdn.jsdelivr.net/gh/google/fonts@main/ofl/notosansarabic/NotoSansArabic%5Bwdth%2Cwght%5D.ttf"
    ["NotoSansSymbols2-Regular.ttf"]="https://cdn.jsdelivr.net/gh/google/fonts@main/ofl/notosanssymbols2/NotoSansSymbols2-Regular.ttf"
  )
  for filename in "${!FONT_URLS[@]}"; do
    if [[ ! -f "$SCRIPT_DIR/fonts/$filename" ]]; then
      echo "Downloading web/fonts/$filename..."
      curl -fsSL "${FONT_URLS[$filename]}" -o "$SCRIPT_DIR/fonts/$filename"
    fi
  done
fi

echo "Building richmark ($PROFILE) for wasm32-unknown-unknown..."
# GPUI's render tree in debug WASM builds can exceed wasm-ld's 1 MiB default stack.
CARGO_CMD=(cargo)
if [[ -n "$TOOLCHAIN" ]]; then
  CARGO_CMD+=("$TOOLCHAIN")
fi
"${CARGO_CMD[@]}" rustc --lib --crate-type cdylib --target-dir "$TARGET_DIR" --target wasm32-unknown-unknown -j 4 "${CARGO_FLAGS[@]}" -- \
  -C link-arg=-zstack-size=8388608

WASM_PATH="$TARGET_DIR/wasm32-unknown-unknown/$PROFILE/richmark.wasm"
mkdir -p "$SCRIPT_DIR/pkg"

echo "Generating JavaScript bindings in web/pkg/..."
wasm-bindgen "$WASM_PATH" \
  --out-dir "$SCRIPT_DIR/pkg" \
  --target web

tsc --strict --target ES2022 --lib ES2022,ESNext.Disposable,DOM --module ES2022 --moduleResolution bundler \
  --declaration --noEmitOnError "$SCRIPT_DIR/session.ts"

echo "Built web bundle in $SCRIPT_DIR"

if [[ "$SERVE" -eq 1 ]]; then
  echo "Serving http://127.0.0.1:$PORT"
  python3 -m http.server "$PORT" --directory "$SCRIPT_DIR"
fi
