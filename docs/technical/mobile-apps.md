# Mobile and tablet apps

[Device links](runtime/device-links.md#mobile-client) · [Device links implementation](runtime/device-links-implementation.md) · [Frontend architecture](frontend-architecture.md)

Plan, 2026-12-13. Adds Android, iPhone and iPad as Reverie targets. Phones and tablets are viewers: they browse paired computers and control their sessions. They never run agents. [device-links.md](runtime/device-links.md) owns the transport, pairing and threat model. This document owns the apps, the platform setup and the responsive UI.

## Goals

- One Tauri v2 mobile app, `apps/mobile/`, building an Android APK and a universal iOS app (iPhone and iPad).
- One React frontend. Desktop, tablet and phone run the same web app, which adapts its layout to the viewport and its features to the device's role.
- The app icon on every platform.
- Pairing and the live link come last, on top of the device-link work.

Not in scope: running agents on mobile, push notifications, the Conversation view, App Store or Play Store distribution.

## Decisions

| ID | Decision | Why |
| --- | --- | --- |
| M1 | One mobile Tauri project for Android and iOS. iPad is the iOS build on a larger screen, not a separate app. | One Rust shell, one command allowlist, one release. |
| M2 | Every device runs the same React build in `apps/desktop/web`. `WorkspaceShell` mounts local services only where available. All windows share `WorkspaceFrame`, Home, Recent lists, paired session controls, device settings and connection status. | Pairing and saved views work the same wherever a device views another workspace. |
| M3 | Compact below 640 CSS px, medium from 640 to 1023, expanded from 1024. Touch controls follow the input capability. | A tablet window can cross both breakpoints during one session. |
| M4 | The canvas boards are wireframes. They settle layout and interaction patterns. Visual style comes from the existing components. | Owner direction, 2026-12-13. |
| M5 | The mobile Rust crate is its own Cargo workspace, like the desktop crate. It never depends on `reverie-core`, `reverie-persistence`, Ghostty or PTY code. It uses the independent speech crate only for viewer-local dictation. | The [mobile dependency rule](runtime/device-links.md). Keeps root `cargo test` free of Tauri. |
| M6 | Identifiers: `com.muselab.reverie.mobile`, and `com.muselab.reverie.mobile.dev` for the dev channel. | Dev and production cannot see each other (I12). Distinct from the macOS app's identifier. |
| M7 | Minimums: Android API 26, iOS 16.0. Android ships arm64 only. | Iroh links at API 26 and iOS 15. iOS 16 adds container queries and modern viewport units in WKWebView. Every current Android phone is arm64. |
| M8 | Configure iOS signing locally. | Each developer uses their own Apple team. |

## What exists

- **Desktop app.** `apps/desktop/src-tauri` (own Cargo workspace) and `apps/desktop/web` (Vite root at the repo root's `vite.config.ts`). Windows is the same app with `tauri.windows.conf.json`. No repo restructure was needed for it.
- **Remote browsing.** Any device can view paired computers. Desktops can also host their own sessions. The [workspace shell](frontend-architecture.md#workspace-shell) composes the available work.
- **Runtime shim.** `services/runtime.ts` routes commands to Tauri, the browser fixture or the terminal bridge. `services/device.ts` carries per-device capabilities.
- **Device link.** Both runtimes use `reverie-link` for pairing, saved workspace names and the current roster. The shared viewer in `reverie-peer` supplies live work.
- **Responsive layout.** Paired navigation uses a tab bar at compact widths, a sidebar sheet at medium widths and a persistent sidebar at expanded widths. Desktops with a local workspace keep their resizable grid and minimum window width.
- See the setup instructions below for the Android and iOS toolchains.

## Phases

Each phase ends with its checks green and a short entry under [Progress](#progress). Phases 3 to 6 can overlap.

### Phase 0. Toolchain

- `scripts/mobile-env.mjs` resolves `JAVA_HOME`, `ANDROID_HOME` and `NDK_HOME` from known locations, then runs the command, the same way `run-with-zig.mjs` handles Zig. No reliance on shell profiles.
- Document the one-time setup: JDK 17, SDK platform 36, NDK, Rust targets, Xcode signing team, Developer Mode on physical iOS devices.

Done when `tauri android` and `tauri ios` commands run through the wrapper.

### Phase 1. App scaffold

- `apps/mobile/src-tauri`: a library crate with `mobile_entry_point`, Tauri only, a `device_capabilities` command that reports the platform and the viewer role.
- `tauri.conf.json` with the M6 identifiers and M7 minimums. Its frontend is the shared web build. A dev overlay mirrors the desktop channel split.
- `tauri android init` and `tauri ios init`. Commit `gen/`.
- npm scripts: `mobile:android:dev`, `mobile:android:build`, `mobile:ios:dev`, `mobile:ios:build`. Mobile dev serves Vite on the LAN on its own port so it never collides with desktop dev.

Done when the app opens on an Android device, iOS phone and tablet simulators, and a physical iOS tablet.

### Phase 2. App icon

- Mobile icon sources live in `branding/` next to the Mac icon: a full-bleed iOS icon (iOS applies its own mask, so no baked squircle or transparency), and Android adaptive foreground, background and monochrome layers.
- Generate with `tauri icon` and a manifest. A dev variant carries the same badge as the desktop dev icon.

Done when the home screen icon is right on each device and in Android's themed icon mode.

### Phase 3. Responsive foundations

All in the shared web app.

- Viewport: `viewport-fit=cover`, safe area insets, dynamic viewport height, and keyboard insets from `visualViewport`.
- Device capabilities gain `role` (`owner` or `viewer`), `touch` and the platform names `android` and `ios`. Viewer devices hide everything that needs a local workspace: local projects, launch defaults, agents, dispatch, updates. Voice input runs on the viewer and sends only text.
- Settings has separate Devices and Voice input pages, also available from the first launch screen. The shared voice setup service stores the automatic download preference on each device. The native network monitor reports eligibility independently of link routing. See [Voice input](../product/core-experience/voice-input.md).
- A layout hook gives compact, medium or expanded from width (M3). Components read it instead of checking the device.
- Coarse pointer rules: 44 px minimum targets, and a touch path for every hover or right-click action (swipe and press-and-hold, per the canvas touch map).
- Harness: `?device=phone` and `?device=tablet` load a viewer fixture with paired devices, so every screen can be built and screenshotted in the browser first.

### Phase 4. Phone layout (compact)

Built from the existing components, restyled to fit. The canvas sets the structure.

- Bottom tab bar for the top level. Home is triage by session state. Projects drills down device, project, topic.
- Project and topic pages with New topic and New session. The existing launch form, sized for a phone.
- Row actions: swipe for the common ones, a press-and-hold sheet with the session menu.
- Session screen: compact header, terminal, the existing permission banner, the released and interrupted states.
- Settings: Devices with Add a device. First launch shows only the pairing entry until something is paired.

### Phase 5. Tablet layout

- Expanded (iPad landscape): the desktop layout with the sidebar, viewer role.
- Medium (iPad portrait): a slim rail (Home, Sidebar, Settings), with the sidebar sliding over the stage as a sheet, per the canvas.
- Split view and slide over fall back to compact.

### Phase 6. Terminal on touch

- Confirm WebGL2 and the 2D fallback in Android WebView and WKWebView.
- Soft keyboard input through a hidden text field, including IME and autocorrect off.
- The key bar sends Escape, Tab, Control, arrows and Enter through `terminalInputForKey`, even with the keyboard closed.
- Touch scrolling of scrollback, and wheel events for fullscreen agent UIs.
- Grid fitting when the keyboard opens and closes, under the existing resize rules.

#### Terminal gestures

On a phone or tablet the canvas receives hardware keys. Tapping the keyboard button or a recognized agent composer focuses the hidden text field for IME and software input. The button remains available if a layout changes. A mouse or trackpad still uses the desktop pointer path.

Text field focus must match the visible keyboard. Android's Back hides the keyboard but leaves the field focused, and the WebView then reopens it on the next touch, including a drag or a key bar press whose events are cancelled. `MainActivity` watches the keyboard inset and dispatches `reverie:keyboard-hidden` to the page. [`peerInput.ts`](../../apps/desktop/web/terminal/interaction/peerInput.ts) then returns focus to the canvas. Chrome never sends that event, so test keyboard dismissal in the Android app.

The viewer resolves each finger gesture locally. A tap opens a visible HTTP(S) URL or sends a left click if the app requested mouse reports. As on desktop, a mouse-reporting app owns a hyperlink label that differs from its destination. Hold to select a word and drag either handle. The key bar offers Copy and Done, plus Open and Copy link for a link. Tapping elsewhere dismisses the selection without sending a click. A swipe scrolls history or sends wheel reports.

The [composer recognizer](../../apps/desktop/web/terminal/interaction/agentComposer.ts) checks the live footer at tap time. Claude Code and Cortex Code put the draft between horizontal rules and can draw their own caret using inverse video. Claude also marks the prompt with ❯. Codex CLI uses a shaded block with › and a visible terminal cursor. Wrapped drafts keep the full width of the composer. These are layout hints, so an unfamiliar screen leaves keyboard activation to the button.

To exercise the viewer in the browser harness, open Wire sync retry with `?device=phone` or `?device=tablet`. Use the keyboard button to enter `tui`. The fullscreen fixture has a URL, scroll counters, a Cortex-style draft and a separate status line. Native keyboard presentation and external browser handoff need a device check.

### Phase 7. Live link and pairing (last)

Depends on the device-link work reaching Gate B. Coordinate with that work before starting; it is editing the same desktop peer files.

- Move the viewer service out of `apps/desktop/src-tauri/src/peers*` into a Tauri-free crate both apps wrap with commands. The mobile app registers only viewer commands. Done: `packages/reverie-link` and `reverie_peer::PhoneSessions`.
- Pairing on the joining side: paste, and QR scanning through Tauri's barcode scanner plugin. The matching number and confirm. Built (see the progress log).
- Identity storage: Android Keystore-wrapped file excluded from backup, iOS Keychain this-device-only. Done.
- Lifecycle: suspend the viewers and terminals in the background, redial and take a fresh projection on return. Done. The link itself stays up for as long as the OS keeps the process running.
- Permissions: Android local network permission, iOS local network usage description, camera usage text. Done. iOS declares both channel-specific Bonjour service types and browses for paired computers using the native DNS-SD API. The physical-device trial remains open.
- Channel: a debug build pairs with the desktop's dev channel (`npm run dev`), a release build with production. The Android build type also sets the application ID: debug builds install as `com.muselab.reverie.mobile.dev` ("Reverie Dev") beside the release app. `debugApplicationIdSuffix` in `tauri.conf.json` adds the suffix. The base identifier must stay `com.muselab.reverie.mobile` on Android because it names the Kotlin package, so `mobile:android:dev` applies `tauri.dev.android.conf.json` after the shared dev overlay to restore it.
- This covers the WP7 Android probe in the device-links plan.

### Phase 8. Distribution

On pull requests and pushes to main, [Android CI](../../.github/workflows/android.yml) builds an unsigned arm64 release APK. It checks the package identity, version, native library, alignment and release mode. The Rust advisory workflow includes the mobile lockfile. CI has no signing keys.

The viewer and desktop must have matching versions to connect. Run `npm run version:set -- X.Y.Z` at the repository root to update both. Tauri sets the Android version code to `X * 1000000 + Y * 1000 + Z`. Each published APK needs a higher code than the previous one.

#### Include Android in a release draft

1. Keep one dedicated Android release keystore and back it up securely. Reuse the signing key for every upgrade. Store the base64-encoded keystore in the GitHub Actions repository secret `ANDROID_KEYSTORE_BASE64`. Set `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS` and `ANDROID_KEY_PASSWORD` from that keystore. Keep all four values out of the checkout.
2. Set the Actions repository variable `REVERIE_ANDROID_RELEASE` to `true` before pushing the version tag. Leave it unset for desktop-only releases.
3. The [release workflow](../../.github/workflows/release.yml) builds the APK from the tag. The draft job signs it and verifies the signature before uploading `Reverie_X.Y.Z_arm64.apk` and its `.sha256` file. A failed Android build or missing key blocks the draft when Android is enabled.
4. Before publishing, check the checksum and test installation, pairing and reconnect on a physical device. Test an upgrade over the previous signed APK when one exists. The desktop updater feed only covers Windows and macOS. Android users install the matching APK manually.

iOS still uses development signing for device installs. TestFlight or ad hoc distribution remains open.

## Open questions for the owner

None block phases 0 to 6.

- iOS distribution: TestFlight, ad hoc or none for now.

## Building and running

The npm scripts run from the repository root. Android commands go through `scripts/mobile-env.mjs`, which fills in `JAVA_HOME`, `ANDROID_HOME` and `NDK_HOME` when they are unset. Run `npm run mobile:env` to see what it resolved.

| Task | Command |
| --- | --- |
| Android dev build on a connected device, live reload | `npm run mobile:android:dev` |
| Android release APK, arm64 | `npm run mobile:android:build` |
| iOS dev build on a simulator or device | `npm run mobile:ios:dev` |
| iOS release build | `npm run mobile:ios:build` |
| Regenerate the app icons | `npm run mobile:icons` |

Mobile dev serves Vite on port 1430 (HMR on 1431), so it runs beside desktop dev on 1420.

One-time setup on a Mac:

- JDK 17 or newer: `brew install openjdk@17`, or Android Studio's bundled JBR.
- Android SDK: the Homebrew `android-commandlinetools` cask or Android Studio, with the same packages as CI. Run `sdkmanager "platforms;android-36" "platforms;android-37.0" "build-tools;36.0.0" "ndk;28.2.13676358"`.
- Rust targets: `rustup target add aarch64-linux-android aarch64-apple-ios aarch64-apple-ios-sim`. `tauri android init` also adds the 32-bit and x86 Android targets.
- For physical iOS devices, enable Developer Mode and sign in to Xcode. Set `APPLE_DEVELOPMENT_TEAM` locally or put `{"bundle":{"iOS":{"developmentTeam":"YOUR_TEAM_ID"}}}` in the ignored `apps/mobile/src-tauri/tauri.ios.conf.json`. Keep team IDs out of the shared configuration and generated Xcode files.
- `apps/mobile/package.json` exists only so the generated Gradle and Xcode build steps can call back into the Tauri CLI through `npm run tauri`. Re-running `tauri android init` or `tauri ios init` must go through that script, or the generated projects call a CLI path that does not exist.

## Progress

### 2026-12-13

- Phase 0: `scripts/mobile-env.mjs` resolves the toolchain on macOS.
- Phase 1: `apps/mobile` scaffolded and both projects generated. The arm64 debug APK ran on Android. The iOS debug build ran on phone and tablet simulators.
- Phase 2: `scripts/make-mobile-icons.py` builds the iOS and Android adaptive icon sources (with a monochrome layer) from the brand mark into `branding/mobile/`, then runs `tauri icon`.
- Phase 3 added device capabilities, layout breakpoints and first launch. Both runtimes now use the [shared workspace shell](frontend-architecture.md#workspace-shell). Preview paired navigation with `?device=phone` or `?device=tablet`.
- Android launches on Reverie's dark background with light system bar icons, edge to edge.
- Phase 3 done: `services/viewerFixture.ts` serves a three-computer peer snapshot to the harness (`?device=phone` or `?device=tablet`; add `paired=none` for first launch), so viewer layouts can be built without a live link. The desktop's dashboard pieces are now presentational at the bottom (`SessionCard`, `RailRow`, `RailFrame`), with the local wrappers deriving their props, so the viewer fills the same cards and rails with remote sessions. `SidebarViews` takes an optional `local` workspace, so a viewer's sidebar is the desktop's Recent and Projects with paired computers only. Rows grow to 44px and hide hover actions under `pointer: coarse`.
- Phase 4 mostly done (compact, under 640px): a floating glass tab bar (Home, Recent, Projects, Settings). Home is the desktop's state rails across every online computer, with Approve and Deny on the cards (`answerRemote`, a `decide` through the same confirmed `peer_command` path as edits). Recent is the sidebar's Recent per computer. Projects drills computer, project, topic, with New topic and New session as real buttons. A session takes the whole screen with a glass back button; `PeerWorkspaceStage` takes a `toolbar` element so its permission mode chip sits in the phone header instead of a tab strip. The permission banner stacks its buttons below 640px and its buttons grow on touch. Not done: swipe and press-and-hold row actions.
- Phase 5 first pass: medium and expanded both use the desktop arrangement, a 264px or 300px sidebar beside Home, Settings or the session. Split view under 640px falls back to the phone layout through the same width breakpoints. Physical tablet testing remains open.
- Builds: the iOS simulator build runs on both iOS simulator layouts (first launch, since the mobile app has no peer backend until phase 7). The Android debug APK builds; a `--` inside an XML comment in the theme files broke the resource merge and is fixed. This APK was built but not installed during this check.
- Phase 4 done: press and hold opens a row's or a Home card's session menu as a bottom sheet (`NavMenuSheet`, chosen by `NavContextMenu` on touch). Swipe left on a remote row reveals Done for now (where it applies) and Archive (`SwipeRow`, with `useLongPress`). Both read one action list, `remoteSessionActions`. The viewer now mounts the confirm dialog and toasts, so a phone gets the same "Close and stop" confirmation as the desktop.
- Phase 5 done: landscape keeps the sidebar and shows a session with the desktop's tab band. Portrait has the 64px rail and the sidebar as a sheet; opening a session closes it.
- Phase 6 built, harness-verified: on touch the terminal's pointer handling steps aside, so a finger scrolls the scrollback natively and a tap focuses the input. In a mouse-reporting fullscreen app a finger drag becomes SGR wheel reports. `beforeinput` turns a soft keyboard's delete and line break into Backspace and Enter. A key bar under the terminal sends Escape, Tab, a held Ctrl, arrows and Enter through the same key encoder, and shows or hides the keyboard without moving focus. Under the phone's docked header the terminal uses an 8px inset (`DOCKED_INSET_PX`) and no edge fades. The shell follows the visual viewport above the iOS keyboard; on Android `MainActivity` pads the content by the keyboard's inset, since edge to edge turns off resizing. The harness fixture now serves a fake echo terminal in the real wire format (`viewerFixtureTerminal.ts`; type `tui` for a fullscreen app). Not yet checked on a device: WebGL2 in WKWebView and Android WebView, the soft keyboard on both, and IME composition. They need a live terminal, so they wait for pairing (phase 7).
- Phase 7 pairing screens built, harness-verified, not yet live. First launch offers Scan code and Paste invitation, each opening a full-screen join flow (`components/viewer/pairing/`): connecting, then Verify the code with the six digits and Codes match or Decline, then waiting for the computer, then Home with the new computer. A failed or expired attempt gets Couldn't add device with Try again. Settings lists the saved pairings with their status and Remove (confirmed first), and Add a device opens the same flow. The flow runs on the desktop's pairing controller (`settings/links/controller.ts`) over the same `device_link_action` command, so it inherits its rules: a pasted invitation is never kept, an abandoned attempt is cancelled, a stale comparison is refused. Scanning uses the barcode scanner plugin in windowed mode: the page goes see-through and draws its own viewfinder and Cancel, with Open Settings when camera access is off. The mobile app registers the plugin, the iOS camera usage text is in `Info.ios.plist`, and the merged Android manifest carries the camera permission; both builds pass. In the harness, `?device=phone&paired=none` starts unpaired and `viewerFixtureLink.ts` plays the computer: any text pairs, `expired` lets the invitation lapse, `unreachable` never connects. Still to do for phase 7: the mobile app has no `device_link_action`, `peer_state`, `peer_command` or link terminal commands yet. They wait on moving the viewer side of `src-tauri/src/peers` into a Tauri-free crate, after the pairing work is committed.

### 2026-12-14

- Phase 7 native side built and tested live. `packages/reverie-link` holds the Tauri-free glue both apps wrap: the identity installation, the pairing controller, the terminal registry and the private file store. The mobile app's `links/` registers `device_link_action`, `peer_state`, `peer_command`, the retry and reset commands and the three link terminal commands, originally as a dial-only phone. The viewer now accepts links from paired desktops as well. The identity seed lives in the Keychain on iOS (`vault/ios.rs`) and in a Keystore-wrapped file on Android (`DeviceVault.kt`).
- Live runs against the dev desktop (`npm run dev:agent`): pairing, Home with the computer's sessions, a remote Claude Code launch, the live terminal (WebGL2 renders in both WKWebView and Android WebView), key bar input and Escape ending the session. Done on an Android emulator (API 36) and iOS phone and tablet simulators. Concurrent viewers worked. Backgrounding the Android app fires the suspend hook and returning resumes the same screen.
- Fixed: Rust std's `File::try_lock` is unsupported on Android, so startup failed. `reverie_link::private_files::try_lock` uses `flock` there.
- Fixed in device-link: a dial-only node retires its endpoint whenever an attempt ends, and `retire` proved the ports free by holding an IPv4 and a dual-stack IPv6 probe at once. On Linux and Android those two collide, so every ended attempt (an expiry, a decline) failed cleanup and stopped the node until the app restarted. macOS allows the pair, so the desktop and iOS never hit it. Its probes now bind the way the endpoint does (IPv6 only), and the test that covers it (`i8_i14_dual_stack_collision_falls_back_and_releases_both_ports`, ignored by default) now runs on Linux in CI.
- Fixed: the Android key bar sat under the keyboard by about the navigation bar's height. `MainActivity` now pads by the whole keyboard inset, since the page's own bottom inset drops to zero while the keyboard is up.
- iOS links `SystemConfiguration` and `libresolv` (`bundle > iOS > frameworks` and `gen/apple/project.yml`), which Iroh's network code needs.
- Debug builds keep line tables only for the app crate and no debug info for dependencies. The full debug APK was 508 MB and did not fit on the emulator; it is now 133 MB.
- Testing without a hand on the device: an Android WebView is driven over CDP (`adb forward tcp:<port> localabstract:webview_devtools_remote_<pid>`), and a simulator's WKWebView through `ios_webkit_debug_proxy` pointed at that simulator's `webinspectord_sim` socket. A scripted click cannot raise the Android keyboard; that needs `adb shell input tap`.
- Not yet tested: physical Android and iOS devices, the release channel (a release build against a production desktop), QR scanning with a real camera, iOS reconnecting after the computer's address changes using native Bonjour, and IME composition.
- Independent review ([device-links-mobile-review.md](runtime/device-links-mobile-review.md)) and its corrections. The simulator build kept the last route to each computer (`reverie_link::routes`) and dials it on start and on wake, so an iPhone reconnects after the OS ends the app, with no new invitation; checked on the simulator. Each release channel has its own installation folder (`device-link` or `device-link-dev`). A failed installation shows Saved devices unavailable with Try again and Reset pairings instead of the first-launch screen; checked on the emulator by deleting the wrapped key. The Android vault recovers from a first write cut off between the key and the file. Network changes reach the node from a default-network callback on Android and a path monitor on iOS; Wi-Fi off and on was checked on the emulator. The pairing flow no longer shows a stale code after a failed status check, closes with a toast when a fresh invitation only refreshed a paired computer, and shows early join errors on the paste and scan screens. On iOS the trust folder is excluded from backup.
- Desktop and phone use the same saved route file. A reset keeps the machine ID. If pairing fails, the shared controller explains how to remove an old listing on the other computer. See the [follow-up checks](runtime/device-links-evidence.md#reconnect-and-pairing-follow-up).
- The recovery buttons are still desktop-sized on a phone.

### 2026-12-15

- Phones and tablets use 16 px body text and 14 px captions. Recent and topic sessions on phones have a full-width touch target with agent and status beneath the title. Home omits idle sessions. Projects still lists them.
- Android Back closes the topmost overlay, then leaves a session or composer, walks up the project tree and returns through recently visited tabs. At Home the system handles Back.
- The viewer waits for the saved roster before showing first launch. To preview the [connection states](runtime/device-links-evidence.md#mobile-connection-status), use the browser harness with `?device=phone&paired=connecting`, `paired=retrying` or `paired=offline`. The offline fixture starts with discovery. Retry loads a workspace after two seconds.

### Saved workspace lists

Every device uses the [same local cache and removal rules](runtime/device-links.md#saved-workspace-lists). Home shows up to four recent saved sessions per unavailable computer. Recent and Projects let you browse the rest. A spinner replaces the status mark during discovery or connection. A clock marks an offline row. The compact layout keeps the current topic open after reconnect if it still exists.

Try `?device=phone&paired=refreshing`, `?device=tablet&paired=saved` or `?device=windows&paired=saved` in the browser harness. Retry returns a live workspace after two seconds. See [test evidence](runtime/device-links-evidence.md#shared-device-views).
