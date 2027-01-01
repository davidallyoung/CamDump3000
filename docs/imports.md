# How imports work

[First import](../README.md#your-first-import) · [Free space](#free-space) · [Transfer speed](#transfer-speed) · [Retry an import](#retry-an-import)

## Cameras and destinations

CamDump3000 looks for mounted drives with a `DCIM` folder. If your camera only offers MTP or PTP and no drive appears, use a card reader. A replacement card with a new volume ID needs its own selection.

If two detected cameras share an ID, the app blocks imports and turns off automatic moves. Wait for any current transfer to finish, disconnect the extra card and check your selection again. Keep automatic moves off for cloned cards. The app cannot tell them apart if only one is connected.

The app looks across the entire selected drive for MP4 files, including mixed-case extensions. It skips dotfiles, links, macOS apps and Photos libraries, and Windows hidden and system files. Other formats stay on the camera.

Connect your destination before importing. A custom folder must already exist. Keep the hidden `.camdump3000.json` catalog with the library. Its neighboring lock file helps prevent two copies of the app from writing the same catalog at once.

## Copies and duplicates

CamDump3000 computes a SHA-256 fingerprint as it copies a clip into a temporary file. It reads the stored bytes back to verify the copy. The catalog records each fingerprint, relative path and size. When a fingerprint matches, the app checks the actual archived file. Missing or changed copies can be imported again.

**Copy now** leaves the original in place. **Move now…** removes each verified original, even if it was already in the library. A move can leave you with only one copy. Keep a separate backup.

## Free space

The destination reading refreshes about every two seconds. If the folder disappears or the drive changes, space may show as unavailable. Check the connection and selected folder before retrying.

The app checks for room for the batch plus 16 MB for overhead. If space is tight, **Checking for duplicates** compares clips whose sizes match other clips or catalog entries. This may read some clips twice. The app checks available space again using just the new content and the reserve.

If space is unknown or insufficient, the batch stops before transfer. The low-space warning shows how much more room you need. Free up space or choose another drive. Other apps can still use space during the import.

When the space check finds duplicates, new clips are saved first. Each duplicate is verified again before removal. If its match disappears, the original stays on the camera.

## Transfer speed

The USB rate beside a drive describes the connection in bits per second. **Speed unavailable** means the operating system could not identify the link. The transfer panel measures actual video data in bytes per second.

- **Current speed** combines all workers over the last five seconds. The default is three parallel transfers. Choose one to eight. More workers can slow a single drive.
- **Remaining** counts camera bytes left to read. After three seconds the time estimate uses the average since transfer began, including verification delays.
- **Verifying…** means the camera reads have finished and the app is checking the results. Progress holds below 100% while verification is underway.
- The final summary includes duplicate reads during transfer. Reading the destination again adds time without increasing the camera byte count.

## Retry an import

If you see **Needs attention**, read the file messages, check the destination and retry the affected volume. Earlier successful moves stay complete. Keep the card connected until the app finishes and inspect the archive before clearing anything.

## Automatic moves and upgrades

Leave **Automatic moves** off for manual control. When enabled and confirmed, the app checks for newly connected selected drives about every two seconds while open or minimized. The first scan after launch or confirmation establishes which drives are already present. Changing the camera selection or destination turns automatic moves off.

For a previously connected card, the app waits for two scans showing both its drive location and ID absent before a return can trigger a move. A quick reconnect, a reader that keeps its drive letter or a temporarily unreadable camera folder can leave the app waiting. Use **Move now…** after checking the selected drives, or turn off automatic moves and use **Copy now**.

If a camera scan fails, the app clears queued moves and turns automatic moves off. Check the drives before enabling it again. The importer rechecks the drive ID and location before deleting each original. If that check fails, the original stays on the card even if a verified copy already exists. Review the file messages before retrying.

Versioned builds share saved camera selections, the destination, automatic move preference and catalog. Let any running import finish and close the old version before opening another. The app adds no startup item. If you previously added it to macOS Login Items or the Windows Startup folder, check which version starts when you sign in.
