jobs := "4"
web := "crates/richmark/web"

# List available recipes
default:
    @just --list

# Run the native desktop app in debug mode
run:
    cargo run -p richmark -j {{jobs}}

# Run the native desktop app in release mode
run-release:
    cargo run -p richmark --release -j {{jobs}}

# Build the native desktop app in debug mode
build:
    cargo build -p richmark -j {{jobs}}

# Build the native desktop app in release mode
build-release:
    cargo build -p richmark --release -j {{jobs}}

# Build the Linux x86_64 AppImage and zsync update metadata
package-appimage:
    ./crates/richmark/packaging/linux/build-appimage.sh --download-appimagetool --jobs {{jobs}}

# Build the Richmark WebAssembly bundle
web-build:
    {{web}}/build.sh

# Build the optimized Richmark WebAssembly bundle
web-build-release:
    {{web}}/build.sh --release

# Build and serve the WebAssembly app locally
web-serve port="8080":
    {{web}}/build.sh --serve --port {{port}}

# Build in release mode and serve the WebAssembly app locally
web-serve-release port="8080":
    {{web}}/build.sh --release --serve --port {{port}}

# Download Richmark web fonts for offline serving
web-fetch-fonts:
    {{web}}/build.sh --fetch-fonts

# Format the entire workspace
fmt:
    cargo fmt --all

# Check workspace formatting without modifying files
fmt-check:
    cargo fmt --all -- --check

# Run Clippy on Richmark's native targets
clippy:
    cargo clippy -p richmark --all-targets -j {{jobs}} -- -D warnings

# Type-check Richmark's native targets
check-native:
    cargo check -p richmark --all-targets -j {{jobs}}

# Type-check Richmark's WebAssembly library
check-web:
    cargo +nightly check -p richmark --lib --target wasm32-unknown-unknown -j {{jobs}}

# Run Richmark tests with capped parallelism
test:
    cargo test -p richmark -j {{jobs}}

# Run formatting, Clippy, native check, and WebAssembly check
check: fmt-check clippy check-native check-web

# Clean workspace Cargo artifacts and Richmark's generated web bindings
clean:
    cargo clean
    rm -rf {{web}}/pkg {{web}}/session.js {{web}}/session.d.ts {{web}}/provider.js {{web}}/provider.d.ts
