# CamDump3000

A Rust desktop app that imports MP4 videos from selected camera drives on macOS and Windows. Automatic moves start **off**.

## Version 1.5

The versioned builds are separate apps. Close any previous version after it finishes importing before opening 1.5. All versions use the same camera selections, destination, automatic move setting and hash catalog.

- Before **Copy now**, **Move now** or an automatic move, the app checks whether the entire batch fits with 16 MB left for catalog updates and filesystem overhead. If it fits, copying starts immediately.
- If space is tight, **Checking for duplicates** shows progress as the app hashes clips whose sizes match catalog entries or other clips in the batch. It verifies the actual archived files and counts each new SHA-256 hash once across all selected volumes. This can add a second read of candidate clips. The transfer meter starts after this check.
- The app checks free space again before transferring anything. If the new videos plus the buffer still won't fit, the warning shows how much more space you need, and the Duplicates counter shows how many clips were excluded. Free space or choose another drive and retry. If the available space cannot be read, the batch stops. Other apps can still use space during a transfer.
- The Destination row shows space available to your account on the selected drive. It refreshes every two seconds during imports and while idle. If the chosen folder is missing or the drive has been replaced, the reading becomes unavailable.
- Each connected camera volume shows its negotiated USB speed. USB 2.0 at 480 Mbps appears in amber, USB 3.0 at 5 Gbps or faster in teal. These are link rates in bits per second. The transfer display measures actual file data in bytes per second. If the OS cannot identify a USB link, the app shows “Speed unavailable”.
- The progress bar counts camera bytes across all workers. The app holds the last percent until verification finishes.
- Current speed is the combined MB/s over the last five seconds. Remaining is the amount of camera data left to read. After three seconds the estimate uses the batch average, including verification delays. During the final checks the estimate changes to “Verifying…”.
- The completion summary shows average speed, bytes transferred from the camera and elapsed transfer time. These include reading duplicate clips. Reading back the destination for verification adds time without increasing the byte count.

## First import

1. Open **CamDump3000 1.5.app** on macOS or **CamDump3000 1.5.exe** on Windows. Connect the camera in USB storage mode or insert its SD card. Each volume must be mounted as a drive with a DCIM folder. MTP and PTP devices without a mounted drive are unsupported.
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
- Three transfers run in parallel by default. Click or drag the number to select 1–8. Higher settings can slow a single USB drive. When the space check identifies duplicates, the app saves new clips first, then verifies those duplicates again without writing temporary copies. If a match can no longer be verified, the original stays on the camera.
- On error, inspect the file messages and retry the affected volume. Successful moves stay complete. A verified import is still a single copy, so keep a separate backup.

## Build and test

Use stable Rust 1.89 or newer. To use the local toolchain on this Mac, run `source .build/stats-env` from the main checkout.

```sh
cargo test --locked
cargo run --locked --example links
cargo run --locked --example scan
cargo build --release --locked
```

The links example checks connection rates without reading videos. The scan example only lists camera names and counts by day. Tests use temporary files. On macOS, run `./build-mac.sh` to package and locally sign the app in `builds/1.5/`. On Windows, the release build produces `target\release\camdump3000.exe`. These local builds are for personal use and have no publisher certificate.
