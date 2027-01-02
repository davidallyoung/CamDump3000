# CamDump3000 verification map

Start with [Launch and Doctor](../SKILL.md). Use every row affected by the change.

| Journey | Entry points | Evidence |
| --- | --- | --- |
| [Choose volumes and watch connections](cameras.md) | `src/main.rs`, `src/volumes.rs`, `src/usb/` | Manual and automatic confirmation scope, offline cards, startup and confirmation baselines, stale scans across renewed consent, ambiguous IDs, missed scans, reconnects, queued moves, USB speed |
| [Copy, move and retry](../../verify-import-integrity/SKILL.md) | `src/lib.rs`, `src/library.rs`, `tests/` | Source bytes, concurrent filename collisions, repeat imports without staging, changed endings, archive protection through removal, catalog after restart and failure recovery |
| [Check capacity and track progress](transfer.md) | `src/lib.rs`, `src/meter.rs`, `src/main.rs` | Sampled skips, exact fit, stale duplicates, remaining bytes, completion alerts and earlier batch errors |
| [Build and package](packaging.md) | Cargo files, `Info.plist`, `build-mac.sh`, CI | Native suites, version agreement and fresh outputs |

Add each new journey here with preconditions, actions, observable outcomes, automation gaps and cleanup. Link to the owning guide when checks overlap.
