#!/bin/sh
set -eu
cd "$(dirname "$0")"
cargo build --locked --release
app="builds/1.2/CamDump3000 1.2.app"
mkdir -p "$app/Contents/MacOS"
cp Info.plist "$app/Contents/"
cp "${CARGO_TARGET_DIR:-target}/release/camdump3000" "$app/Contents/MacOS/CamDump3000"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
