#!/bin/sh
set -eu
cd "$(dirname "$0")"
cargo build --locked --release
contents=CamDump3000.app/Contents
mkdir -p "$contents/MacOS"
cp Info.plist "$contents/"
cp target/release/camdump3000 "$contents/MacOS/CamDump3000"
codesign --force --sign - CamDump3000.app
codesign --verify --strict CamDump3000.app
