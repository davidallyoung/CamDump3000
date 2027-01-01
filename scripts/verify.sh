#!/bin/sh
# Run on macOS or in Git Bash on Windows. Never launch the app or probe drives.
set -eu
cd "$(dirname "$0")/.."

cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked

case "$(uname -s)" in
    Darwin)
        mkdir -p artifacts
        output=$(mktemp -d artifacts/package.XXXXXXXX)
        CAMDUMP_BUILD_DIR="$output" ./build-mac.sh
        set -- "$output"/*.app
        test "$#" -eq 1
        plutil -lint "$1/Contents/Info.plist"
        executable=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "$1/Contents/Info.plist")
        test -x "$1/Contents/MacOS/$executable"
        printf 'Verified local bundle %s\n' "$1"
        ;;
    MINGW*|MSYS*)
        cargo build --release --locked
        test -s "${CARGO_TARGET_DIR:-target}/release/camdump3000.exe"
        ;;
    *)
        echo "Verify on macOS or Windows (Git Bash)." >&2
        exit 1
        ;;
esac
