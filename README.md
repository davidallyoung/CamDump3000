# CamDump3000

CamDump3000 gets MP4 videos off your camera and into a folder you can browse by date. It’s a desktop app for **macOS and Windows** that checks each copy and recognizes clips you’ve already imported, even if you renamed them on the camera.

Come home with footage on both an SD card and your camera’s internal storage? Select both and import them in one go. A DJI clip that started just before midnight lands in the folder for the day you pressed record.

**Getting started** — Download the source and [build the app on your Mac or Windows PC](AGENTS.md#build-from-source).

## Your first import

1. **Connect your camera or card.** Use USB storage mode or a card reader. The drive should appear in Finder or File Explorer and contain a `DCIM` folder.
2. **Open CamDump3000 and select your drives.** The app looks for MP4s across each selected drive, including folders outside `DCIM`.
3. **Choose a destination.** The default is `Movies/CamDump3000` on Mac or `Videos\CamDump3000` on Windows. Use **Choose folder…** to pick an existing folder on another drive.
4. **Click Copy now.** Your originals stay on the camera. Wait for **Import complete**, check the counts and open a clip in its new folder before ejecting the card.

For example, a clip from New Year’s Eve might end up here.

```text
CamDump3000/
└── 2026-12-31/
    └── DJI_20261231235836_0013_D.MP4
```

No DJI timestamp in the filename? CamDump3000 uses the file’s local modification date. Different clips with the same name get numbered copies so both survive.

## Before you clear a card

**Move now… deletes originals after verification, including duplicates.** Start with Copy and keep a separate backup of footage you care about.

Automatic moves are off by default. If two connected camera drives share a volume ID, CamDump3000 stops camera selection and turns automatic moves off. Cloned cards can look identical when connected separately, so use **Copy now** with one card at a time.

See [How imports work](docs/imports.md) for automatic moves, duplicate checks, space warnings and retries.

## License

You can use, change and share CamDump3000 under the [BSD Zero Clause License](LICENSE).
