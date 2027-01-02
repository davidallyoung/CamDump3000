# Check capacity and track progress

Use synthetic free-space readings and timestamps. Never fill a real disk to force a warning.

Run `cargo test --locked --lib sampl`. Expect at most 288 KiB sampled per eligible camera clip, including when several archive entries have the same size and timestamp. Skips must stay out of preflight, the transfer meter, verified duplicates and removal. For a mixed batch check the remaining files at exact fit. In the isolated UI, check that the shortcut defaults off, toggling it disarms automatic moves, and both Copy and Move list skipped clips separately with the sampling byte count. Check the all-skipped summary.

1. Run `cargo test --locked --lib space` and `cargo test --locked --lib preflight`. Check the 16,000,000-byte reserve at exact fit and one byte short. A low-space pass should count verified archive and cross-card duplicates once at most, keep same-size different content distinct and recheck available space. A missing or corrupt archive cannot reduce required space. A failed recheck must leave the batch untouched with no transfer meter.
2. Run `cargo test --locked --lib meter::` and `cargo test --locked --lib parallel_progress`. Check bytes across workers including duplicate reads, excluding verification reads. Expect the five-second moving rate to decay when idle. ETA waits three seconds. Errors remove unread work from the remaining count without adding transferred bytes.
3. For UI changes, use [isolated fixtures](cameras.md). Change destinations and confirm stale readings cannot overwrite the new one. Inspect **Checking for duplicates**, the capacity warning, and **Finishing verification** if reproducible. Confirm the meter stays below 100% during verification and the final summary shows elapsed time, average and camera bytes. Compare the file counts with the archive and error list. Report fleeting or unobserved states as pending.

## Import alerts

Run `cargo test --locked --bin camdump3000 import_feedback`. Expect one attention request for a partial failure, a blocked removal or a batch error. Success and intentional skips should stay quiet. Start a new batch before painting the previous result and check that earlier errors remain separate from current counts.

In the isolated setup, include an empty MP4 alongside a healthy clip, minimize the app and check the OS attention signal. After the next import starts, expand **Earlier imports with errors**. Check source labels, counts and paths, dismiss one group and confirm the others remain. Quit and reopen to check that no previous errors persist.

Keep synthetic evidence only and follow [Cleanup](../SKILL.md#cleanup).
