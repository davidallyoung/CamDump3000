---
name: verify-import-integrity
description: Trace synthetic MP4 bytes from camera through archive, catalog and removal. Use for CamDump3000 scanning, path, volume authorization, copy, move, deduplication, concurrency, free-space or recovery changes.
---

# Verify import integrity

Start with disposable fixtures. Exercise the changed boundary and the failure immediately before removal. Use the [desktop isolation rules](../verify-camdump3000/SKILL.md#launch) for a manual run. Rust tests use temporary directories and arbitrary bytes with MP4 names. They do not test video decoding or hardware.

```sh
cargo test --locked --test import --test integrity
cargo test --locked --lib
```

## Trace one recording

1. On disposable card A place one visible MP4, `DJI_20241231235959_0001_D.MP4`, containing exactly `abc` without a newline. Include a non-video and check hidden entries, links and packages stay out of the scan.
2. Select only A and copy. Compare source and archived bytes, recording day `2024-12-31`, size 3 and the relative path under the SHA-256 key in `.camdump3000.json`. Reopen the library. Deselect and eject A after completion.
3. On a different disposable card B, put a renamed copy of the same bytes. Select only B. Moving the duplicate should verify the archived bytes, count one duplicate and remove the renamed copy. In a separate run on B, use the original filename with `xyz` and add an empty MP4. The new content needs its own path. The empty clip must remain on the camera.
4. Run `cargo test --locked --test import concurrent_moves` with competing workers. Twelve same-name, same-size clips should yield four distinct archives and eight duplicates without a Windows sharing error. Check every distinct input against the actual saved bytes and reopened catalog. A second library writer must fail to acquire the lock.
5. For [space checks](../verify-camdump3000/features/transfer.md), exercise both staging and the duplicate-only path. If the preflight match disappears, retain the original and report an error.

## Repeat imports

Exercise both Copy and Move with skipping enabled. Change one unsampled byte and preserve the modification time. Expect an unverified skip, an unchanged catalog and the original still on the card. Disable skipping and retry to recover both distinct clips. Change the final byte instead and confirm the clip receives full verification. With skipping off, change the compared archive just before removal or let Windows deny that write. The source must survive.

Run `cargo test --locked --lib reimport_compares` and `cargo test --locked --test import matching_timestamp`. Reopen the library and copy a renamed, identical 5 MiB clip. Expect one full camera read, no temporary video and one duplicate. Change only the last byte and move again. Verify both distinct files on disk. Damage the archive instead and restore its modification time. Move must recover the intact bytes before deleting the original.

## Interrupt and retry

Run `cargo test --locked --test import move_guards` for a newly published clip, an unindexed file, a same-batch duplicate and a duplicate after reopening. Attempt a same-size overwrite immediately before removal and restore the modification time. Windows must deny the write. On macOS the final check must detect the edit. Check the original survives, then reopen, retry and compare the catalog path and archived bytes. Keep Windows archive protection in place from the final byte verification through source removal.

On Windows, run `cargo test --locked --test import writable_archive`. Keep a write handle open on an unchanged archive. Copy should verify the duplicate. Move must retain the original until the writer closes and a retry succeeds.

Use [import tests](../../../tests/import.rs) for missing or altered archives, invalid catalog paths, conflicting names and last-second source changes. Windows can deny the competing write while Unix can accept it. Preserve the bytes actually left on the camera.

Use [recovery tests](../../../tests/integrity.rs) for failed catalog publication, interrupted removal, a truncated index and linked day folders on Unix. After retry, verify one archived copy and a valid catalog before removal. A successful batch return can still contain per-file errors. Check `Progress.errors`, the counters and the filesystem.

Report the first divergent stage, fixture, expected and actual bytes or paths and whether the original survived. Add a regression test at that boundary and repeat the affected journey. Never treat a successful import as an independent backup.
