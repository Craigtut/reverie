# WP6 cutover review

2026-12-14. A fresh GPT-6.3 Astra reviewer checked the [cutover requirements](device-links-implementation.md#wp6-cutover) after the owner authorized WP6. The reviewer ran 26 focused Vitest cases for device links, device state and the terminal client. All passed. The reviewer inspected native code, staging and installers without running a build, installer or signed update.

The reviewer traced desktop command registration and the [peer commands](../../../apps/desktop/src-tauri/src/peers.rs) against the web store and [terminal service](../../../apps/desktop/web/services/peerTerminal.ts). The old route reader, SSH transport and relay target were gone. Three helpers remained in staging, Tauri configuration, Mac update validation and Windows setup. No blocking regression was found.

An unreleased Mac build that requires four helpers in the update archive will reject a three-helper archive. The tagged 0.8.0 release predates that check. The [packaging guide](../packaging-and-distribution.md#test-two-installed-dev-builds) now advises manual bundle replacement for affected development builds.

After the coordinator reproduced a lock release failure, the reviewer inspected the [lock owner](../../../apps/desktop/src-tauri/src/peers/links/store.rs) and [Unix regression test](../../../apps/desktop/src-tauri/src/peers/links/store/tests.rs). The guard is created after exclusive acquisition and moves into the file store. Its destructor explicitly unlocks the file. Closing an old duplicate cannot release a subsequent owner's lock. The reviewer reported no further issue. See the [coordinator's results](device-links-evidence.md#wp6-desktop-cutover).
