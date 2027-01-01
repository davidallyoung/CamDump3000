#!/bin/sh
set -eu
cd "$(dirname "$0")"
cargo build --locked --release
app="${CAMDUMP_BUILD_DIR:-builds/1.5}/CamDump3000 1.5.app"
mkdir -p "$app/Contents/MacOS"
cp Info.plist "$app/Contents/"
cp "${CARGO_TARGET_DIR:-target}/release/camdump3000" "$app/Contents/MacOS/CamDump3000"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
