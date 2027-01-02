# CamDump3000

Help people import MP4s from mounted cameras on macOS and Windows while keeping control of their originals. Keep the [README](README.md) focused on the first import. Put user-facing details in [How imports work](docs/imports.md) and contributor procedures here.

## Build from source

Use stable Rust 1.89 or newer with the native build tools for your host. Run commands from the repository root. Use Git Bash for shell scripts on Windows. Keep `Cargo.lock` checked in and use `--locked` for reproducible dependency resolution.

- **macOS** — Run `./build-mac.sh` for `builds/1.5/CamDump3000 1.5.app`. The script signs locally and verifies the bundle. Set `CAMDUMP_BUILD_DIR` to a fresh folder to isolate an output from previous builds.
- **Windows** — Run `cargo build --release --locked`. The default output is `target\release\camdump3000.exe`. A custom `CARGO_TARGET_DIR` changes the output root.
- **Development** — `cargo run --locked` opens the real app with saved preferences. Keep automated verification separate from personal settings and footage. The ignored `.build/` directory is optional local tooling. A fresh checkout must work without it.

## Protect originals

- Trace selection and automatic moves through `src/main.rs` and `src/volumes.rs`. Establish a startup baseline. Check consent, ambiguous identifiers, partial discovery and reconnects. A name, DCIM folder, USB link rate or uncertain scan alone cannot establish permission to delete.
- Check scanning, capacity and worker coordination in `src/lib.rs`. Use synthetic free-space readings. Preserve the same-volume guard even when a test uses two temporary directories on one disk.
- Check staging, archive verification, catalog publication and removal in `src/library.rs`. A hash entry alone cannot authorize deletion. Protect existing files, retain the original on verification failure and check the actual bytes after a retry.
- Keep camera byte counts in `src/meter.rs` separate from negotiated USB rates in `src/usb/`. Validate platform-specific code on the affected host. Keep the safety rationale next to unsafe calls.

## Verify changes

Use [verify-camdump3000](.agents/skills/verify-camdump3000/SKILL.md) and select affected journeys from its [feature map](.agents/skills/verify-camdump3000/features/README.md). For paths affecting originals, catalog integrity, capacity or removal decisions, also use [verify-import-integrity](.agents/skills/verify-import-integrity/SKILL.md).

```sh
rustup component add rustfmt clippy
cargo test --locked
bash scripts/verify.sh
```

Use the test command for quick iterations. The full runner includes tests, formatting, Clippy, release packaging on macOS and a release build on Windows. [GitHub Actions](.github/workflows/verify.yml) runs it on both hosts. Report the platform, observed results, failures and outstanding checks. Do not infer a native pass from a cross-build.

For import timing, run `cargo run --locked --release --example import_perf`. Compare medians across multiple runs on the same idle host. Omit `--release` for development builds and add `--config profile.dev.package.sha2.opt-level=0` to measure unoptimized hashing. The example uses temporary files on local storage. Camera throughput needs a separate hardware check.

Use synthetic data. The optional `links` and `scan` examples inspect real mounted volumes. Run them only in the isolated setup in [camera checks](.agents/skills/verify-camdump3000/features/cameras.md). Keep recordings, settings, library catalogs, identifiers, personal paths, screenshots and build outputs out of Git.

When a journey changes, update its test, guide and feature map together. For a regression, reproduce the failure, make the smallest fix, rerun the reproducer and repeat the affected suite. For releases, check the Cargo version, window title, plist, package name and build instructions together.

## Pull requests

Use [pull-request](.agents/skills/pull-request/SKILL.md) for every new or updated PR, including drafts. Request an independent first-principles review. Lead with the PNG change diagram, followed by a separate architecture PNG when applicable. Include verification, review findings and real screenshots of the changed behavior or output. Use synthetic evidence and inspect it for private details before sharing. Keep PR evidence under ignored `artifacts/` until it is attached directly to an authorized PR.
