# Device-link backup review

2026-12-14. Independent review of the [backup changes and direct connection evidence](device-links-evidence.md#desktop-backup-policy-and-direct-connection-smoke-test). The macOS checks support directory exclusion and separation from the old workspace layout. I7 and the [pre-release checks](device-links-implementation.md#before-release) remain open.

## Findings in priority order

1. Medium, corrected in source. The [mobile startup](../../../apps/mobile/src-tauri/src/links/startup.rs) originally called a [Unix-only function](../../../packages/reverie-link/src/installation.rs) on every target. I checked the revised conditional compilation. Only Unix builds reference the function. Other hosts return a store error before opening any files or provisioning a key. A Windows viewer build remains unverified.
2. Low, corrected in the [restore policy](device-links.md#identity-secrets-and-the-trust-list). The original wording implied the user could pair again after a key mismatch. The revised text matches [desktop startup](../../../apps/desktop/src-tauri/src/peers/links/startup.rs). A mismatch permits retry. Only a missing key with a valid saved installation offers reset.

## Reproduced on macOS

- All 17 shared library tests passed with locked offline dependencies and ignored tests included. The [directory tests](../../../packages/reverie-link/src/installation/directory.rs) rejected a symlink and a shared leaf. Time Machine reported the replacement file excluded after two writes. The adjacent workspace remained included.
- All six [desktop installation tests](../../../apps/desktop/src-tauri/src/peers/links/tests/installation.rs) passed with loopback enabled. Temporary vaults covered idle startup, key loss, mismatch, reset, corruption and reconnect. The old-layout fixture left a stale file untouched and opened the new location idle without a key read. It used synthetic stale bytes and did not exercise an OS restore or pair again with a populated platform vault.

## Inspected and unverified

Desktop startup validates the channel before choosing a directory for open or reset. Windows uses a separate local app data directory with an owner and ACL check. Apple platforms set the exclusion and read it back before opening storage. Android retains its channel directories and manifest backup setting. Old desktop files remain available to older builds. A complete rollback with matching credentials remains undetectable.

The [camera example](../../../packages/device-link/examples/camera.rs) checks approval, two request and reply exchanges on different connections under one pairing, and removal at both ends. It uses memory and disables discovery. I did not rerun the temporary observation harness or verify its route and send counts. The reported samples support a single-machine smoke test only. They leave external traffic and the full network matrix unverified.

I did not run native Windows or phone builds, inspect real credential stores, perform a backup, restore or device transfer, or test exclusion failure on an installed app. Verify platform backups and transfers with disposable installations, including staged writes, removal records and credential handling. The directory check alone cannot establish I7.
