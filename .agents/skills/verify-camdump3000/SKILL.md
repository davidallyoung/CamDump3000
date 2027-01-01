---
name: verify-camdump3000
description: Verify CamDump3000 changes on macOS and Windows. Use for camera selection, automatic moves, imports, disk space, progress, USB, desktop UI, build or packaging changes and before reporting a PR ready.
---

# Verify CamDump3000

Read the [feature map](features/README.md). Choose the journeys affected by the diff, including what should happen on failure. For changes that can alter media or authorize removal, also use [verify-import-integrity](../verify-import-integrity/SKILL.md).

## Launch

Work from the repository root on macOS or Windows with stable Rust, rustfmt and Clippy. Use Git Bash on Windows. Start with `cargo test --locked` or a focused test from a journey. The automated suite uses synthetic files and never needs an attached camera.

For manual UI checks use a disposable account or VM with no existing CamDump3000 preferences, personal drives or media. Different checkouts and versions share settings. Launch `cargo run --locked` only in that environment. Never use a real library to test Move.

## Doctor

Record the revision, working changes, OS and `rustc -Vv`. Check that Cargo targets the intended host. If a test filter matches zero tests, use `cargo test --locked -- --list` and correct it. For a fresh UI run, expect no selected cameras and **Automatic moves** off. Stop if prior selections or unexpected volumes appear.

## Drive

Run `bash scripts/verify.sh` for the full native pass. It checks formatting, denies Clippy warnings across targets, runs locked tests and builds the release app. On macOS it packages into a new ignored directory and checks the signature, plist and executable. The [CI matrix](../../../.github/workflows/verify.yml) runs the same script on both systems.

Follow the selected feature guides. Record manual checks separately. Compiling examples does not exercise a USB device. Cross-compiling does not establish that Windows file sharing or volume enumeration works. Fix failures within scope, repeat the reproducer, then rerun the suite on the final diff.

## Evidence

Report command, platform, observed counts and outcomes, including failures, ignored tests and outstanding hardware or native checks. Compare the visible result with files on disk and any per-file errors. Keep synthetic screenshots and logs in `artifacts/`. Inspect them for paths, volume identifiers, usernames and filenames before sharing.

## Cleanup

Wait for verification to finish, turn off automatic moves in the test account, quit the test instance and eject only its disposable volumes. Keep relevant evidence. Tests own their temporary directories. Leave existing builds, preferences and camera files alone.

## Helpers

See the [runner](../../../scripts/verify.sh), [integration tests](../../../tests/import.rs) and [recovery tests](../../../tests/integrity.rs). When behavior changes, update the map, affected guide, regression tests and [user instructions](../../../README.md) together.
