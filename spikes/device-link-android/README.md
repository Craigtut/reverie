# Android link probe

This standalone debug APK pairs with the Rust receiver below. Both are disposable. They can exchange eight-byte counters. Neither has a workspace or terminal access. The package ID is `com.muselab.linkprobe.dev`. The two processes keep grants in memory. Restarting either process requires a new invitation. Only the phone identity persists, wrapped with a probe-specific Keystore key.

## Build and check

Start in this directory. Use the repository's installed Tauri CLI, JDK 17, Android SDK 37, NDK and the `aarch64-linux-android` Rust target. Set `JAVA_HOME`, `ANDROID_HOME` and `NDK_HOME` to the installed toolchain directories and include the JDK bin directory on PATH.

```sh
cargo test --locked --manifest-path src-tauri/Cargo.toml
node --test probe.test.mjs
node ../../node_modules/@tauri-apps/cli/tauri.js android init --ci --skip-targets-install
node prepare.mjs
node ../../node_modules/@tauri-apps/cli/tauri.js android build --debug --apk --target aarch64 --ci
```

Run init once in a new checkout. Run prepare after each generation and Kotlin edit. It copies the activity and vault into the ignored project, adds the network permissions and disables backup. The build only generates an APK. Use the debug APK for this trial. The generated project and normal Rust build artifacts are ignored.

## Physical trial

1. On the approved ARM64 test device, record the Android and WebView versions. Install only the probe APK. On Android 17 or later deny local network access, check that Start reports the missing permission, then grant it and retry. The app requests [local network access](https://developer.android.com/privacy-and-security/local-network-permission) for API 37. It uses INTERNET on all supported versions and CHANGE_WIFI_MULTICAST_STATE for the foreground [Wi-Fi multicast lock](https://developer.android.com/reference/android/net/wifi/WifiManager.MulticastLock).
2. On a private network, run `cargo run --locked --manifest-path src-tauri/Cargo.toml --bin receiver` in an interactive terminal with an alternate screen and recording disabled. Start the phone probe. Transfer the invitation privately and paste it. Clear the clipboard. The receiver clears its invitation when claimed. Check each peer's name, echo-only access and all six digits. Cancel once, then restart the receiver and use a new invitation. Approve on both devices only after checking both screens.
3. Send an echo. Background the phone, return, check the resume count, and send another echo. Record whether the same process survived. Interrupt and restore the link, then send a third echo after reconnection. A process restart is a separate test.
4. After pairing, check the browsing indicator. It only reports an active browser. To prove mDNS, confirm a reconnect after changing the receiver address, with the original route unavailable and no new invitation or hints. Record this separately from an ordinary reconnect. Check that the phone neither advertises nor accepts incoming links.
5. Restart the process and verify that the same wrapped file reopens without restoring a grant. Check failure with unavailable storage, backup exclusion and absence of the invitation in logs and restored UI. The ciphertext lives under [noBackupFilesDir](https://developer.android.com/identity/data/autobackup). Never collect the identity, clipboard, invitation or review digits in the record.
6. End the receiver with Ctrl+C. Remove only the disposable probe installation after the trial.

Record results in the [evidence file](../../docs/technical/runtime/device-links-evidence.md#wp7-android-probe).
