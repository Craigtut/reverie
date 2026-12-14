# WP7 independent review

2026-12-14. I reviewed the [standalone Android probe](../../../spikes/device-link-android/) against the [WP7 plan](device-links-implementation.md#wp7-android-probe) and [reported evidence](device-links-evidence.md#wp7-android-probe). Physical verification remains open. This package is separate from desktop Gate C.

## Findings

- Corrected, pairing review (I4). Both screens initially showed the six digits alone. The validator now requires the exact name, role and profile for each counterpart. Both prompts identify the peer and echo-only access alongside the digits as required by [pairing step 6](device-links.md#pairing). I inspected both prompts and the new Rust rejection test for changes to each field.
- Open, discovery evidence. The browsing flag reports discovery state. A successful echo can use the invitation address or a cached route. Record an actual advertisement received on Android or demonstrate rediscovery after the desktop changes address and the previous route becomes unreachable.
- Corrected in source, JNI names. The generated release rules lacked protection for Kotlin methods called by name from Rust. The updated activity marks `probeVault` with `@Keep` and the vault marks the entire class, including `prepare` and `readSeed`. I compared both generated Kotlin copies with the sources. Optimized APK behavior remains untested.

## Reproduced on macOS

Before the corrections, `cargo test --locked --offline` in the probe's `src-tauri` directory passed one test. A dial-only node refused hosting, joined the receiver, matched numbers and exchanged counters across wake and reconnect. The test uses disposable identities, loopback and discovery off. It bypasses Android and the interactive prompts. Rust formatting and JavaScript syntax checks passed.

After the corrections, I ran `node --test spikes/device-link-android/probe.test.mjs`. Both tests passed with a simulated page and command bridge. They check the phone prompt, approval and cancellation for the displayed attempt, clearing sensitive fields on hide and wake without automatic echo. I did not rerun Cargo after the changes.

`cargo tree --locked --offline --target aarch64-linux-android -e normal -f '{p} {f}'` matched the probe versions in the evidence. The tree includes discovery, excludes test-loopback and portmapper, and contains no desktop owner, workspace database, PTY, speech or agent code. Hyper server support, Tokio process support and Iroh relay code remain transitive dependencies. The tree shows which features Cargo resolved. It covers the probe only.

## Source inspection

The receiver now uses separate alternate terminal screens for the invitation and the review. It leaves the invitation screen when the attempt leaves the open phase. A guard restores the previous screen on return, error or cancellation, including the Ctrl+C path. I did not exercise an interactive terminal or verify what a terminal recorder retains.

The Android entry point registers start, join, status, decide, exchange and wake. The phone dials and opens a control stream. The example receiver echoes eight-byte counters. Grants live in memory. Restarting the process requires pairing again.

The generated Kotlin copies matched the sources. Gradle targets API 37 with minimum 26. The generated manifest declares internet, local network and Wi-Fi multicast permissions and disables backup. The activity asks for local network access on API 37 or later and releases its multicast lock on pause. A visible WebView requests wake. The vault uses a Keystore AES-GCM key and an atomic file in the no-backup directory. It refuses mismatched key and file presence.

## Missing checks

I did not run Gradle, build or install an APK, or access a device. Record the phone model, Android and WebView versions, permission denial and grant, paste, confirmation on both screens, echo before and after suspension, and a fresh connection after link loss. Check seed reuse across process restart, failed unwrap, backup and transfer exclusion, and that synthetic markers stay out of logs and restored UI. Verify browsing without announcing or accepting incoming connections. The dependency tree alone cannot establish what network probes run on Android.
