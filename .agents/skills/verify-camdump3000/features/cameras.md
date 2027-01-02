# Choose volumes and watch connections

Run `cargo test --locked --bin camdump3000`, `cargo test --locked --lib volumes::` and `cargo test --locked --lib usb::`. The app tests feed synthetic snapshots to the queue. They cannot validate physical disconnects or operating system permissions.

## Manual checks

Use the isolated account from [Launch](../SKILL.md#launch), disposable mounted media with a DCIM directory and synthetic clips, and a separate empty destination on another volume. Keep an independent copy of the fixture bytes.

1. Start with a card connected. Select it and choose the destination. Confirm no transfer starts. Check that the same drive cannot serve as both camera and destination. Inspect the minimum and default window sizes for readable controls.
2. Select several cards, including two with the same label, then disconnect one. Compare the names, mount points and destination in both dialogs. **Move now…** must exclude the offline card. **Automatic moves** must include it for future connections. Check whole-drive scope, deletion and skip wording with skipping on and off. Cancel both dialogs and confirm originals and settings stay unchanged. Enable automatic moves, then change the source or destination. Verify automatic moves turn off.
3. With synthetic data only, enable automatic moves again and reopen with the selected volume still present. Expect no transfer. Attach an unselected card and expect no transfer. Reconnect the selected card after at least two polls showing both its ID and mount point absent. A reader that keeps its drive letter may require a manual import. Confirm one move and compare bytes using [the integrity checks](../../verify-import-integrity/SKILL.md).
4. Connect a selected card while the automatic move confirmation is open. The first fresh scan after confirming must establish a baseline without moving anything.

## Synthetic failure checks

Run `cargo test --locked --bin camdump3000 confirmation` for dialog text, including an all-offline selection. Check native layout separately. Run `cargo test --locked --bin camdump3000 connection_safety` and `cargo test --locked --lib camera`. Use `cargo test --locked --lib collision_before_removal` for the last check.

- Feed an unreadable mount across several snapshots, then restore the camera. Repeat with a single absent snapshot. Neither recovery may queue a move. Two consecutive absences followed by a reconnect should queue it once.
- Start an empty scan with automatic moves enabled, then turn them off and reconfirm before the scan returns. The next fresh scan with the card present must establish the baseline and leave the queue empty. Two fresh absences and a reconnect must then queue the card once.
- Deliver an ambiguous scan from before a consent change while a move is active. The scan must still block removals.
- Present two roots with one ID at launch and while queued. Expect no usable camera selection, an empty queue and automation off. Resolving the conflict must not requeue the survivor.
- Inject a collision just before removal and restore a unique ID on the next check. Compare both original clips with the archive. The batch must retain both originals, including the duplicate.

## USB

Only in the isolated setup, `cargo run --locked --example links` shows the negotiated rate and `cargo run --locked --example scan` lists counts by recording day. Compare with the OS report and fixture dates. Confirm the UI distinguishes a slower negotiated link from device capability and shows **Speed unavailable** when unknown. USB Mbps and file MB/s measure different things. Keep raw output private.

Turn off automatic moves before ejecting fixtures. Follow [Cleanup](../SKILL.md#cleanup).
