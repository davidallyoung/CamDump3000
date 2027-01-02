# How imports work

[First import](../README.md#your-first-import) · [Free space](#free-space) · [Transfer speed](#transfer-speed) · [Retry an import](#retry-an-import)

## Cameras and destinations

CamDump3000 looks for mounted drives with a `DCIM` folder. If your camera only offers MTP or PTP and no drive appears, use a card reader. A replacement card with a new volume ID needs its own selection.

If two detected cameras share an ID, the app blocks imports and turns off automatic moves. Wait for any current transfer to finish, disconnect the extra card and check your selection again. Keep automatic moves off for cloned cards. The app cannot tell them apart if only one is connected.

The app looks across the entire selected drive for MP4 files, including mixed-case extensions. It skips dotfiles, links, macOS apps and Photos libraries, and Windows hidden and system files. Other formats stay on the camera.

Connect your destination before importing. A custom folder must already exist. Keep the hidden `.camdump3000.json` catalog with the library. Its neighboring lock file helps prevent two copies of the app from writing the same catalog at once.

## Copies and duplicates

CamDump3000 computes a SHA-256 fingerprint as it reads a clip. For a new clip, it writes a temporary file and reads it back to verify the copy. The catalog records each fingerprint, relative path and size.

On repeat imports, the app looks for an archived clip of the same size, preferring the same filename. It compares the files byte for byte while reading the camera. If every byte matches and the fingerprint agrees with the catalog, it skips the temporary write and a second hash. This still reads the whole clip over USB. If the comparison fails, the app checks for another match by fingerprint or saves a verified copy. Missing or changed copies can be imported again.

**Copy now** leaves the original in place. **Move now…** removes each verified original, even if it was already in the library. A move can leave you with only one copy. Keep a separate backup.

Before you confirm **Move now…**, check the connected camera names and drive locations, the destination and the duplicate setting. Selected offline cards are listed separately and excluded from this run. Move scans the whole selected drive, including folders outside `DCIM`.

On Windows, Move keeps the verified archive open to block changes until the original has been removed. For a newly saved clip, this requires one extra read from the destination drive. If the app cannot protect or verify the archive, it keeps the original and reports an error. Close any app editing the archived clip before retrying.

### Skip likely duplicates on a return visit

Turn on **Skip likely duplicates and keep them on the camera** to reduce reads over USB. This setting starts off and applies to Copy, Move and automatic moves. Changing it turns off automatic moves until you enable them again.

For clips with the same size and modification time as an archived file, CamDump3000 compares nine 32 KiB samples spread from the first byte to the last. It reads clips of 288 KiB or less in full. If the samples match, the app leaves the original on the card, even during Move. Expand the skipped count to see the files. Skips are separate from verified duplicates.

**A change between samples can go undetected.** Before clearing a card, turn off skipping and run **Copy now** to check every byte while keeping the originals. Clips without a likely match still go through the usual full verification.

## Free space

The destination reading refreshes about every two seconds. If the folder disappears or the drive changes, space may show as unavailable. Check the connection and selected folder before retrying.

After excluding any skipped clips, the app checks for room for the batch plus 16 MB for overhead. If space is tight, **Checking for duplicates** compares clips whose sizes match other clips or catalog entries. This may read some clips twice. The app checks available space again using just the new content and the reserve.

If space is unknown or insufficient, the batch stops before transfer. The low-space warning shows how much more room you need. Free up space or choose another drive. Other apps can still use space during the import.

When the space check finds duplicates, new clips are saved first. Each duplicate is verified again before removal. If its match disappears, the original stays on the camera.

## Transfer speed

The USB rate beside a drive describes the connection in bits per second. **Speed unavailable** means the operating system could not identify the link. The transfer panel measures actual video data in bytes per second.

- **Current speed** combines all workers over the last five seconds. The default is three parallel transfers. Choose one to eight. More workers can slow a single drive.
- **Remaining** counts camera bytes left to read. After three seconds the time estimate uses the average since transfer began, including verification delays.
- **Verifying…** means the camera reads have finished and the app is checking the results. Progress holds below 100% while verification is underway.
- The final summary includes duplicate reads during transfer. Reading the destination again adds time without increasing the camera byte count.
- Camera bytes read for sampling appear separately. If all clips are skipped, no transfer starts.

## Retry an import

If you see **Needs attention**, read the file messages, check the destination and retry the affected volume. Earlier successful moves stay complete. Keep the card connected until the app finishes and inspect the archive before clearing anything.

CamDump3000 asks the operating system for your attention once when an import fails, even if only one clip failed or removal was blocked. Intentionally skipped clips do not trigger an alert. If another import starts, expand **Earlier imports with errors** above the current results to see each affected batch and its files. **Dismiss these errors** clears just that batch’s messages. They also clear when you quit.

## Automatic moves and upgrades

Leave **Automatic moves** off for manual control. The confirmation lists all selected cameras, including offline cards that can trigger a future move. When enabled and confirmed, the app checks for newly connected selected drives about every two seconds while open or minimized. The first scan started after launch or confirmation establishes which drives are already present. A card connected while you confirm stays put, even if you just turned automatic moves off and back on. Changing the camera selection or destination turns automatic moves off.

For a previously connected card, the app waits for two scans showing both its drive location and ID absent before a return can trigger a move. A quick reconnect, a reader that keeps its drive letter or a temporarily unreadable camera folder can leave the app waiting. Use **Move now…** after checking the selected drives, or turn off automatic moves and use **Copy now**.

If a camera scan fails, the app clears queued moves and turns automatic moves off. Check the drives before enabling it again. The importer rechecks the drive ID and location before deleting each original. If that check fails, the original stays on the card even if a verified copy already exists. Review the file messages before retrying.

Versioned builds share saved camera selections, the destination, automatic move preference and catalog. Let any running import finish and close the old version before opening another. The app adds no startup item. If you previously added it to macOS Login Items or the Windows Startup folder, check which version starts when you sign in.
