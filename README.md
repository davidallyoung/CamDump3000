# CamDump3000

A Rust desktop app that imports MP4 videos from selected camera drives on macOS and Windows. Automatic moves start **off**.

## First import

1. Open **CamDump3000.app** on macOS or **CamDump3000.exe** on Windows. Connect the camera in USB storage mode or insert its SD card. Each volume must be mounted as a drive with a DCIM folder. MTP and PTP devices without a mounted drive are unsupported.
2. Check the camera volumes to include. For a DJI camera with internal storage and a card, select both if you want both imported. Selection follows the volume ID, so a replacement card needs its own selection.
3. Choose a destination folder or keep the default CamDump3000 folder under Movies on macOS or Videos on Windows. A custom destination must already exist and be mounted before the camera connects.
4. Use **Copy now** to keep the originals, or **Move now** to remove each original after verification. Wait for the import to finish before ejecting the camera.
5. Optionally enable **Automatic moves** and confirm. Leave the app open or minimized. It checks for newly connected volumes every two seconds. Opening the app with the camera already attached does not start a transfer. Changing the source or destination turns automatic moves off.

To launch the app when you sign in, add it to Login Items on macOS or put a shortcut in the Windows Startup folder. No startup item is installed by default.

## What happens to the files

- The importer searches the entire selected drive for MP4 files, including mixed-case extensions. It skips dotfiles, links, macOS app and Photos library packages, and Windows hidden and system files. Other formats stay on the camera.
- Folder names use the DJI recording start date when present in the filename, otherwise the local modification date. A clip starting just before midnight goes into the day it started. A typical path is `2026-12-31/DJI_20261231235836_0013_D.MP4`.
- The app hashes the video with SHA-256 while copying it to a temporary file, then verifies the stored bytes. The destination's `.camdump3000.json` maps hashes to relative paths and sizes. Keep this file with the library. The adjacent lock file prevents simultaneous writes by two app instances.
- A duplicate counts separately from a newly imported file. **Move also removes verified duplicates from the camera.** The app rechecks the actual archived file before trusting a match. Missing or changed copies are imported again. Different videos with the same filename receive numbered suffixes.
- Three transfers run in parallel by default. Click or drag the number to select 1–8. Higher settings can slow a single USB drive. Allow space for a temporary copy of each active file, even when checking duplicates.
- On error, inspect the file messages and retry the affected volume. Successful moves stay complete. A verified import is still a single copy, so keep a separate backup.

## Build and test

Use stable Rust 1.89 or newer. On this Mac, `source .build/env` from the project directory selects the local toolchain if needed.

```sh
cargo test --locked
cargo run --locked --example scan
cargo build --release --locked
```

The scan example only lists camera names and counts by day. Tests use temporary files. On macOS, run `./build-mac.sh` to package and locally sign the app. On Windows, the release build produces `target\release\camdump3000.exe`. These local builds are for personal use and have no publisher certificate.
