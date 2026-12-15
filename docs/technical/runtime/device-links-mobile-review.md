# Mobile phase 7 independent review

2026-12-14. Independent review of the uncommitted working tree on macOS arm64. Phase 7 remains open. The review covers functional correctness, platform behavior and test coverage. It is not a security audit.

## Findings

### 1. High. An iPhone cannot reconnect after a cold start without another invitation

**Files**

- `apps/mobile/src-tauri/src/links/startup.rs:151–158`
- `packages/device-link/src/pairing/node/service.rs:112,358–369`
- `packages/device-link/src/pairing/routes.rs:34–53`
- `packages/device-link/src/pairing/node/tests.rs:333–345`

The mobile plan says iOS dials addresses saved with the pairing. The implementation never saves those addresses. The successful route and invitation hints live in an in-memory `HashMap`. Every node starts with an empty map.

The existing restart test explicitly expects `reconnect` to return `Error::Route` before importing a fresh invitation.

**Failure scenario**

An iPhone pairs successfully. iOS later terminates the background process. The user reopens Reverie on the same Wi-Fi network with the same desktop at the same address. The pairing is still present, but discovery is disabled and there is no address to dial. Retry cannot recover the connection.

Android has the same dependency on rediscovery after restart whenever multicast is unavailable, including some Tailscale connections.

**Suggested fix**

Persist the last successful route separately from trust, as specified in the design. Restore eligible routes during startup through the existing route interface. Keep the record associated with the exact pairing and release channel. Test a complete process restart with discovery disabled and no new invitation.

### 2. High. Mobile startup failures have no recovery screen

**Files**

- `apps/desktop/web/ViewerShell.tsx:14–36`
- `apps/desktop/web/components/viewer/FirstLaunch.tsx:14–56`
- `apps/mobile/src-tauri/src/links/mod.rs:153–197`
- `apps/mobile/src-tauri/src/links/startup.rs:90–120`

The mobile backend returns `loadFailed`, an error message and an optional reset token. It registers both recovery commands. The viewer shell ignores those fields and selects first launch whenever the device list is empty.

The desktop already handles this distinction in `apps/desktop/web/components/settings/DevicesPanel.tsx:15–24`.

**Failure scenario**

A previously paired installation cannot reopen its credential store. The phone displays “No paired devices” and offers Scan code and Paste invitation. Joining fails because the installation is in `Failed` or `Missing`, and neither retry nor confirmed reset is reachable from that screen.

A transient startup failure can therefore leave the phone unusable until process restart. A genuinely missing identity can leave it unusable across restarts.

**Suggested fix**

Render a mobile recovery screen before checking the device count. Share the desktop recovery behavior, with phone-specific copy. Offer retry for startup errors and confirmed reset only when the backend supplies a reset token. Distinguish initial loading from an empty installation.

### 3. High. Development and production share the mobile installation namespace

**Files**

- `apps/mobile/src-tauri/src/links/startup.rs:125–149`
- `apps/mobile/src-tauri/src/vault/ios.rs:21–30`
- `apps/mobile/src-tauri/gen/android/app/src/main/java/com/muselab/reverie/mobile/DeviceVault.kt:21–24`
- `packages/reverie-link/src/installation.rs:113–143`
- `packages/reverie-link/src/store.rs:24–45`

The build profile selects the transport channel, but the installation directory, machine ID and platform credential names do not incorporate that channel. The serialized roster has no channel field.

This conflicts with the storage separation specified by I12 and the design's channel-scoping requirement.

**Failure scenario**

A development and production installation that retain the same application data across a build replacement open the same local installation. The production UI can present development devices as saved computers, even though the transport namespaces differ.

This scenario depends on installation and signing behavior. I did not reproduce a build replacement on either platform.

**Suggested fix**

Give each channel its own installation directory and credential namespace. Keep the existing transport separation. Explicitly decide how to handle the current unscoped development installation before shipping a release build.

### 4. Medium. A surviving connection does not guarantee a fresh projection on resume

**Files**

- `apps/mobile/src-tauri/src/links/mod.rs:114–130`
- `packages/reverie-peer/src/viewer/driver.rs:91–95`
- `packages/reverie-peer/src/viewer/outbox.rs:194–217`
- `packages/device-link/src/pairing/node/reconnect.rs:134–141`
- `packages/reverie-core/src/peer/link/owner.rs:90–115`

Suspension cancels queued viewer actions and advances the activity epoch. It leaves the current workspace and connection in place. Wake schedules disconnected peers only. The owner suppresses identical projections.

Consequently, the phone has no explicit indication that a projection belongs to the period after resume.

**Failure scenario**

The user briefly backgrounds the phone while the QUIC connection survives, then returns. The next `peer_state` can contain the new viewer epoch and the existing workspace snapshot. Nothing in that path requires a new projection from the desktop.

This differs from the phase 7 requirement to take a fresh projection on return.

**Suggested fix**

Define the resume contract explicitly. If a fresh projection is required, request one on a surviving connection and track its completion, or establish a new connection. Preserve pending operation receipt lookup across that transition.

### 5. Medium. Mobile has no network-change notification path

**Files**

- `apps/mobile/src-tauri/src/lib.rs:22–27`
- `apps/mobile/src-tauri/src/links/mod.rs:125–130`
- `packages/device-link/src/pairing/node/mod.rs:326–344`
- `packages/device-link/src/pairing/node/service.rs:378–389,529–530`

The node distinguishes wake from network change. The mobile app calls only `wake()`. The desktop installs a network notifier in `apps/desktop/src-tauri/src/peers/links/startup.rs:330–334`.

**Failure scenario**

A phone moves between Wi-Fi networks while the app remains open, or changes networks while backgrounded. The mobile integration never tells the pairing service to advance its network generation and restart discovery. Reconnection depends on the previous route state and lower-level network behavior.

**Suggested fix**

Connect the platform network-change callbacks to `network_notifier()`. Keep ordinary foreground transitions separate. Coordinate this with finding 1 so network changes and cold starts both have a defined route recovery path.

### 6. Medium. The phone can get stuck on the comparison screen after a transient status error

**Files**

- `apps/desktop/web/components/viewer/pairing/PairFlow.tsx:40–58,178–196,211–237`
- `apps/desktop/web/components/settings/links/controller.ts:123–158`

The pairing screen remembers the operation for which it requested a review. A failed status poll clears the controller's review. A successful poll with the same revision clears `unavailable` without restoring the review. The phone refuses to request that operation's review again.

The rendered comparison also comes from a separate `shown` state updated by an effect, while the confirmation button uses `pending.review` directly.

**Failure scenario**

The matching number appears. One status request fails, then polling recovers while the attempt remains in `reviewing`. The cached number can remain visible while the confirmation action has disappeared. The user has to cancel and start again.

I reproduced the controller state transition with a mocked transport. I also reproduced the initial render in which the confirmation button is present alongside “Getting the code…” before the display effect runs.

**Suggested fix**

Render the comparison and its confirmation action from the same current review. Allow a bounded review retry after a transient failure. Clear any cached display when the operation changes or the comparison becomes unavailable.

### 7. Medium. Route refresh and early join errors are invisible on the entry screens

**Files**

- `apps/desktop/web/components/viewer/pairing/PairFlow.tsx:76–81,249–252,288–345`
- `apps/desktop/web/components/viewer/pairing/ScanScreen.tsx:35–58`
- `apps/desktop/web/components/settings/links/controller.ts:222–225,239–248`

The controller reports a successful route refresh through `message` without creating a pending attempt. An early join failure also produces a message without a pending attempt.

Neither the scan screen nor the paste screen receives that message.

**Failure scenario**

A user imports a fresh invitation for an already paired computer. The backend refreshes its addresses, but the paste screen stays open with an empty field. The scanner can remain on its scanning screen after the native scan has completed.

An invalid or expired invitation rejected before an attempt starts has a similar problem.

**Suggested fix**

Give the controller a distinct result for a completed route refresh. Return to the device list with confirmation. Show early join failures directly on the active entry screen and offer an explicit retry.

### 8. Medium. Interrupted Android provisioning has no working recovery path

**Files**

- `apps/mobile/src-tauri/gen/android/app/src/main/java/com/muselab/reverie/mobile/DeviceVault.kt:28–35,42–70`
- `packages/reverie-link/src/installation.rs:127–139`
- `apps/mobile/src-tauri/src/links/startup.rs:38–60,90–120`

Android creates the Keystore entry before finishing the wrapped file. The reader treats an incomplete pair as unavailable. The writer contains cleanup for a previous incomplete creation, but normal installation opening calls the reader first and stops on that error.

**Failure scenario**

First-time provisioning is interrupted between those two durable operations. The next attempt cannot reach the writer's recovery branch. Retrying continues to produce the same installation error, even if no pairing was ever saved.

**Suggested fix**

Define an explicit recovery state for interrupted first-time provisioning. Keep it distinct from an unavailable credential store and an installation with surviving pairing records. Exercise each interruption point with a platform test.

### 9. Low. The retirement probe does not match the endpoint's socket configuration

**Files**

- `packages/device-link/src/driver/factory.rs:163–186`
- `packages/device-link/src/driver/supervisor.rs:191–205`
- `packages/device-link/src/driver/tests/lifecycle.rs:110–130`

The sequential probe fixes the self-collision described in the Android evidence. Each old address must still bind successfully during the same pass.

The pinned Iroh 1.7.0 IP transport uses `netwatch::UdpSocket::bind_full`. The pinned netwatch 0.20.3 implementation explicitly sets `set_only_v6(true)` before binding an IPv6 socket. The retirement probe uses the platform's default IPv6 behavior instead.

**Failure scenario**

On a platform with dual-stack wildcard defaults, the IPv6 probe can fail because of an unrelated IPv4 socket even when the old IPv6 endpoint has released its socket. The sequential check also gives up the previous evidence that both probes could be held simultaneously.

**Suggested fix**

Use `socket2` to construct the probes with the same family configuration as netwatch. Set `IPV6_V6ONLY` before the IPv6 bind, retain both probes until the complete pass succeeds, then release them together.

The current change is a reasonable correction for the observed self-collision. Matching the actual endpoint configuration gives a more precise check and removes dependence on OS defaults.

## Reproduced

I used the existing macOS arm64 test executables to avoid generating repository files. Their Cargo fingerprints identify the discovery, test-loopback and desktop device-link-loopback configurations. The executables were built after the relevant source changes. I did not independently rebuild them.

| Command or check | Result |
| --- | --- |
| `target/debug/deps/device_link-dcbe431de204dd57 --quiet` | 42 passed, 63 failed, 4 ignored. All 63 failures reported `Bind`. |
| `target/debug/deps/device_link-dcbe431de204dd57 i8_i14_dual_stack --ignored` | Failed at the first endpoint bind, `lifecycle.rs:118`. Retirement was never reached. |
| `target/debug/deps/reverie_link-5133cd73f0d71786` | 10 passed, 1 failed with `Bind` at `store/tests.rs:242`. |
| `target/debug/deps/reverie_link-5133cd73f0d71786 --skip i6_removal_fences_access` | 10 passed. |
| `target/debug/deps/reverie_peer-b9231f7f8d3a2d48 --quiet` | 17 passed, including queued action cancellation on suspend. |
| `target/debug/deps/reservation_model-6029dd1f9d0e4839 --quiet` | 1 passed. |
| `target/debug/deps/dependencies-b5deca1594c16eff --quiet` | 1 passed. |
| Desktop test executable `reverie_desktop-1d62508caf98cf86 phone --test-threads=2` | Both phone tests failed at the desktop host bind, `phone.rs:111,179`. |
| Same desktop executable, installation tests excluding the socket-dependent saved-installation case | 3 passed, covering idle first run, independent credential lifetimes, confirmed reset and corrupt records. |
| `cargo tree --frozen --manifest-path apps/mobile/src-tauri/Cargo.toml --target aarch64-apple-ios-sim --prefix none -e normal --format '{p} [{f}]'` | Passed. |
| Same dependency check with `--target aarch64-linux-android` | Passed. |
| In-memory Node test of the actual `createPanel` controller with mocked replies | Reproduced the missing review after a failed poll followed by recovery at the same revision. Also confirmed that refresh and early join failure produce messages without pending attempts. |
| In-memory React server rendering of `PairFlow` and `ViewerShell` with stubbed platform components | Reproduced the missing entry-screen messages, initial comparison render before the display effect, and selection of first launch for a failed installation. |
| `git diff --check` over the reviewed tracked Rust paths | Reported a new blank line at EOF in `packages/reverie-core/src/peer/mod.rs:48`. |

The execution sandbox prevented the socket tests from binding. Requests to rerun outside the sandbox failed with `approval request failed`. These results do not establish a transport regression or a successful retirement.

Both mobile dependency trees resolved Iroh 1.7.0 with `tls-ring,tls-ring-ml-kem` and Noq 1.7.0 with `ring,ring-ml-kem,runtime-tokio,rustls`. Neither included Reverie core, persistence, PTY, Ghostty, speech or SQLite dependencies.

I did not run the iOS Cargo build, a fresh desktop build, `npm run check` or the complete integration suite. No repository files were edited.

## Inspection only

### Pairing and phone limits

The source implements the intended division of responsibility.

- `packages/reverie-peer/src/link/profile.rs:10–16,100–125` assigns phones `Role::DialOnly` and rejects phone-to-phone enrollment and prefaces.
- `packages/device-link/src/pairing/node/service.rs:180–186` requires an accepting role before hosting.
- `packages/reverie-peer/src/viewer/phone.rs:68–100` accepts desktop viewers on dial-only links.
- `packages/reverie-peer/src/viewer/driver.rs:255–268` runs the phone's control and projection tasks without an owner service.
- `packages/device-link/src/pairing/streams.rs:157–172` requires two `Role::Both` endpoints for an agent stream.
- `packages/reverie-core/src/peer/link/sessions.rs:95–118` creates a desktop viewer only for a remote desktop.
- `packages/reverie-core/src/peer/link/owner.rs:195–247` creates agent routes only for desktops.

The shared pairing controller retains the operation, displayed review and decision separately. Approval consumes the matching decision. The underlying attempt checks the current review again before accepting it.

I found no functional change to the single-attempt rule in I3 or the underlying approval transaction in I4. Finding 6 concerns how the phone presents that transaction.

The removal path still calls `node.remove` before clearing application state. The phone additionally removes matching terminal entries and waits for its viewer registry to discard the pairing. I did not reproduce live removal or concurrent removal during terminal use, so I6 remains unverified on the phone.

### Terminal lifecycle

The native lifecycle events are wired through Tauri's window-event handler. The pinned Tao implementation maps Android pause and resume to the corresponding window events. Its iOS implementation maps resignation of active status and entry into the foreground to suspension and resume.

The terminal path has several independent checks.

1. Suspension advances the window epoch while holding the window mutex.
2. It clears the terminal registry and advances each viewer's activity epoch.
3. Terminal open holds the window epoch guard through registration.
4. Terminal actions hold the same guard through queue submission.
5. The registry compares the complete target, including epoch, pairing, connection, run and attachment.
6. The viewer captures its activity epoch before asynchronous attachment work begins.
7. The terminal sender watches that epoch, and input requires an applied grid generation.

By inspection, a new input request carrying the old attachment and old viewer epoch is rejected after suspension. A newly opened attachment does not inherit the old input queue.

This does not establish that a write already accepted before suspension can be recalled. It also does not resolve the fresh-projection issue in finding 4.

The ordinary `peer_command` path at `apps/mobile/src-tauri/src/links/mod.rs:217–225` uses a temporary epoch guard that ends before `sessions.command(request)`. The desktop equivalent keeps a named guard through submission. Make those paths consistent and add a scheduling test for suspension during command submission. Whether the mobile callbacks can interleave there was not established.

The web shell releases terminal control on suspension and requires an explicit “Return to session” gesture in `PeerWorkspaceStage.tsx:174–209,322–323,407–418`. The evidence that the same screen resumes does not establish that the previous attachment survived.

### Endpoint retirement and I14

| Platform | Assessment |
| --- | --- |
| Linux | Sequential probes avoid the reported collision under the usual dual-stack default. The default is configurable. |
| Android | The reported API 36 emulator result is consistent with the change. I did not reproduce it. |
| macOS | The sequential probes remove a simultaneous-bind requirement. The supplied evidence reports that the ignored test passed. My sandbox failed at the initial bind. |
| iOS | The same source path applies. I found no independent runtime evidence for retirement on an iOS device. |

Linux documents the shared-port behavior and the configurable default in [IPV6_V6ONLY](https://man7.org/linux/man-pages/man2/IPV6_V6ONLY.2const.html).

The change weakens one particular observation. It establishes that each old address was bindable at a separate instant. It does not establish simultaneous availability.

Simultaneous availability is stronger than I14's basic release requirement. Neither approach reserves the addresses through the subsequent endpoint bind. Another process can acquire a released address. The factory already handles address-in-use during binding.

The supervisor still retires the epoch, cancels workers, joins them, closes the endpoint and drops the endpoint before probing. I found no change to that ordering.

I would use the IPv6-only probes described in finding 9 and retain the ignored test as a separate platform check.

### Identity storage and backup semantics

The shared installation distinguishes absence from credential-store errors. It provisions during an initiated pairing when no saved records exist. A missing credential with saved records enters explicit recovery. The file store checks the local public identity when opening its roster.

The Android adapter uses a Keystore AES-GCM key and an `AtomicFile` under `noBackupFilesDir`. The manifest disables ordinary backup. Android documents that `noBackupFilesDir` is excluded from Auto Backup. It also documents manufacturer-dependent behavior for device transfers when relying on `allowBackup="false"` alone. See [Android Auto Backup](https://developer.android.com/identity/data/autobackup).

Partial Android vault state produces an error in the normal read path. Finding 8 concerns availability after that error.

The iOS adapter requests `AccessibleAfterFirstUnlockThisDeviceOnly` and explicitly disables synchronization. I checked the pinned `security-framework` 3.7.0 mapping to Apple's corresponding constants.

Those attributes match the requested accessibility and device-migration behavior. Apple distinguishes device-bound restoration from exclusion from backups altogether. A `ThisDeviceOnly` item can be restored to the same device. See [Restricting Keychain item accessibility](https://developer.apple.com/documentation/security/restricting-keychain-item-accessibility?language=objc).

The claim in `apps/mobile/src-tauri/src/vault/mod.rs:1–5` that the item never backs up is stronger than that documented guarantee.

The mobile trust directory also needs separate backup verification. `startup.rs:126–139` uses `app_data_dir()/device-link` and sets Unix permissions. I found no explicit iOS backup-exclusion attribute for that directory. Apple documents that Application Support is backed up by default in [File System Basics](https://developer.apple.com/library/archive/documentation/FileManagement/Conceptual/FileSystemProgrammingGuide/FileSystemOverview/FileSystemOverview.html).

I did not inspect actual backups, transfer an installation or exercise a physical device's credential store. I cannot certify I7 from the platform configuration alone.

### Diagnostics

The debug trace in `apps/mobile/src-tauri/src/links/mod.rs:69–91` formats the attempt phase, listening flag, discovery flag, connection count and classified error.

The startup diagnostic at `apps/mobile/src-tauri/src/links/startup.rs:116–120` also formats a classified error. The error enum at `packages/device-link/src/driver/mod.rs:21–43` contains no arbitrary transport-error string.

Neither explicit diagnostic formats the seed, invitation, matching number or terminal contents.

This conclusion covers those application logging statements. I did not collect Android logcat, the iOS console, crash reports or WebView diagnostics. End-to-end diagnostic coverage remains open.

## Missing checks

### Required before closing phase 7

| Check | Expected result |
| --- | --- |
| Cold restart with discovery disabled | A previously paired phone reconnects to an unchanged desktop without importing another invitation. |
| Mobile installation recovery | A failed installation displays its error and retry action. A confirmed missing identity offers the token-bound reset. An empty installation alone shows first launch. |
| Development and production installation isolation | Each build opens its own installation, independent of retained app data. Test both replacement directions where supported. |
| Android interrupted provisioning | Exercise interruptions during credential creation and wrapped-file installation. Reopening produces a defined, recoverable state. |
| iOS credential behavior | Check first unlock, subsequent locking, restart, unavailable Keychain, same-device restoration and migration to another device. |
| Trust-store backup behavior | Verify the actual backup and transfer disposition of the installation ID, roster, removal journal and staging files separately from the credential. |
| Pairing comparison recovery | Interrupt status polling during review. Recover the same attempt, display the current comparison and require an explicit matching decision. |
| Invitation entry outcomes | Exercise malformed, expired, already-paired, refreshed and unreachable invitations through both paste and real camera scanning. |
| Surviving connection across suspend | Establish whether the projection is fresh before returning control. Check rapid background and foreground transitions. |
| Terminal suspension | Suspend before the first frame, during a pending input, during resize and during history retrieval. Verify release and a fresh attachment on return. |
| Network change | Switch Wi-Fi networks, lose multicast and reconnect over Tailscale. Record network-generation changes and reconnect behavior. |
| Removal during phone use | Exercise removal from each side during terminal control and pending operations. Check both successful and unconfirmed removal. |

### Retirement regression coverage

Run the ignored dual-stack test in Linux CI explicitly. The normal suite skips it.

```sh
cargo test -p device-link --features discovery i8_i14_dual_stack -- --ignored
```

Add coverage for:

- IPv4 and IPv6 wildcard sockets sharing a port.
- Different ephemeral ports after fallback.
- An outstanding socket reference that delays release.
- An unrelated IPv4 bind on the IPv6 probe's port.
- Repeated expiry, decline and cancellation followed by a successful pairing in the same process.
- Endpoint replacement followed by reconnect with the existing identity.

The new desktop phone tests use IPv4 loopback. They cannot reproduce the original wildcard collision.

### Platform and integration evidence

The following remain outstanding for this review.

- Fresh Rust builds and the complete device-link integration suite with working socket permissions.
- The iOS simulator-target compile check.
- Physical Android and iOS trials, including Android API 37 permission approval and refusal, multicast reception and real camera scanning.
- Release-profile mobile builds against a matching production desktop.
- Diagnostic checks using disposable test data across success, cancellation, storage failure and application restart.

The recorded Android emulator and Apple simulator trials remain implementation evidence. I did not independently reproduce them. The cold-start routing and recovery-screen findings need resolution before treating the mobile lifecycle as complete.
## Disposition

2026-12-14, by the implementer after the review. Socket-binding failures in the review's runs came from its sandbox; the same suites pass outside it (see below).

| Finding | Status | What changed and how it was checked |
| --- | --- | --- |
| 1. No reconnect after a cold start | Corrected, verified | device-link gained a read-only `PairedNode::last_route`. `reverie_link::routes::SavedRoutes` keeps the last route per pairing in `link-routes.v1`, apart from the trust list, prunes it to current grants and feeds it back through `hint` on start and on wake. New test `i5_i14_a_saved_route_reconnects_a_restarted_dialer_without_an_invitation`. On the iPhone simulator (discovery off) the app was killed, went offline on the desktop, and came back online with its workspace after relaunch with no invitation. The [desktop follow-up](device-links-evidence.md#reconnect-and-pairing-follow-up) verified the shared route file across restart and network change on loopback without discovery. |
| 2. No recovery screen on the phone | Corrected, verified | `FirstLaunch` shows the desktop's `DeviceRecovery` (exported, with phone wording) when the installation fails to load or the first state call fails. `ViewerShell` shows nothing until the first state arrives. On the Android emulator, deleting the wrapped key file under a paired installation led to Saved devices unavailable, and Reset pairings returned to first launch. |
| 3. Channels share an installation | Corrected, verified | The phone opens `device-link` for production and `device-link-dev` for development. The credential names follow the installation ID in that directory. A new debug build on both platforms opened `device-link-dev`. Existing test installs keep a stale `device-link` folder from earlier dev builds. |
| 4. Fresh projection on resume | Accepted, open for the owner | A link that survives a short suspension keeps its projection stream, so changes sent while the phone was frozen arrive in order on resume. A lost link redials and takes a fresh projection. The phase 7 text now says the link stays up while the OS keeps the process running. |
| 5. No network change path | Corrected, partly verified | `links/network.rs`: Android reports from a default-network callback in `MainActivity` (only a different network or different link addresses), iOS from an `NWPathMonitor` filtered to a change of interface addresses. Each skips the first report, since a change also cancels a pairing attempt. After the node invalidates, the saved routes are offered again. On the emulator, turning Wi-Fi off and on reported three changes, none at startup, and the computer stayed online. iOS reporting is untested (the simulator shares the Mac's network). |
| 6. Stuck comparison after a status error | Corrected, unit tested | While reviewing, the code and its button render from the current review only. The cached code is kept only to show beside the wait after approving, and is dropped when the status becomes unavailable or the operation changes. The flow asks for the code again up to three times. New `controller.test.ts` covers the failed poll, recovery at the same revision and a second review. |
| 7. Invisible refresh and early join errors | Corrected | A route refresh increments `refreshed` in the controller display; the flow closes with an "Already paired" toast. A join that ends without an attempt shows its message on the paste screen, and the scan screen leaves the see-through viewfinder for "Checking the invitation" and then the error. Not exercised on a device. |
| 8. Interrupted Android provisioning | Corrected, verified | `DeviceVault.read` reports either half alone as a missing seed. `write` removes an orphan key or an unreadable file, and still refuses to replace a complete pair. The shared installation replaces a missing seed only while nothing is saved. On the emulator, provisioning after the reset above found the old Keystore key without its file and wrote a new pair. |
| 9. Retirement probe configuration | Corrected | The probes now bind like netwatch (`IPV6_V6ONLY` on IPv6, through `socket2`, already in the tree) and are held together again. The ignored dual-stack test passes on macOS and now runs on Linux in CI. |
| Inspection: `peer_command` epoch guard | Corrected | The guard is held through submission, as on the desktop. |
| Inspection: vault comment, iOS trust directory backup | Corrected | The comment no longer claims the Keychain item never backs up. The phone's trust directory is excluded from iOS backup (`com_apple_backup_excludeItem` confirmed on the simulator), so a restored phone starts unpaired. |
| `git diff --check` blank line | Corrected | |

Rerun on macOS after the corrections: `cargo test -p device-link --features discovery` (106 passed, 4 ignored), the ignored dual-stack test, `cargo test -p reverie-link --features test-loopback` (13 passed), `npm run test:device-link`, `npm run check` and `vitest` (all passed). Still open from Missing checks: physical devices, release builds against a production desktop, real camera scans, iOS network changes, interrupted provisioning at each step on a device, and removal during phone use.

A reset phone keeps its machine ID, so a computer that still lists the old pairing refuses the new one. The shared failure message now explains how to remove the old entry. The follow-up covered this in the controller test. No phone run verified the revised wording.
