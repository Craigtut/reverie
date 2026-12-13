# Platform boundaries and Windows qualification

[Decision record](README.md) · [Device operations](connections.md) · [Build and update constraints](updates-migration.md)

Windows is one full desktop deliverable. It must create native local work, control another machine and accept a Mac controlling a native Windows session. A Windows viewer alone does not meet the goal. Headless, mobile and accessory distribution are future work. Prove the dependency boundaries now.

## Native Windows development build

The x64 development build produced one unsigned NSIS installer for Reverie Dev 0.8.0. The generated install script includes the desktop executable, `ghostty-vt.dll` and all three agent helpers. The subsequent Devices build adds the separate SSH relay in the same installer. We built the web assets and helpers first, then used the Tauri CLI debug build with the dev identity, NSIS target and the prebuild step disabled for that run. The installer was not run. The Windows [bundle configuration](../../../apps/desktop/src-tauri/tauri.windows.conf.json) keeps updater artifacts off pending a live upgrade trial.

The isolated Windows x64 build used Zig 0.15.2. Both Ghostty crates are pinned to 0.2.0. WebView2 was present. The web build and loopback Vite server worked on the runner. An interactive desktop login still needs to verify rendering and tray behavior.

### What the native checks established

- The [session host test](../../../apps/desktop/src-tauri/tests/session_host.rs) starts the actual executable with a disposable workspace. A fixture writes to the terminal, the viewer disconnects and a new connection reads the original PID. New input reaches that process and its reply appears in Ghostty. Stop writes an exit record and leaves the Windows job empty. The same test passed against the bundled build output with only Windows system directories on PATH. This exercises the host process without opening the desktop window.
- [Windows launch](../../../packages/reverie-core/src/pty/windows.rs) attaches ConPTY and the job at process creation. The primary thread starts suspended until the host commits PID and creation time. Setting invalid initial standard handles prevents redirected host streams from leaking into the child. The native checks covered a failed identity write, input, resize, output drain and descendant cleanup on explicit stop and loss of the job owner. [Recovery](../../../packages/reverie-core/src/pty/windows/job.rs) queries the run's named job. An inconclusive query leaves the session reserved.
- [Local IPC](../../../packages/reverie-core/src/local_ipc.rs) uses local-only Windows pipes with a per-user access list. The peer PID and ticket secret bind control to the expected host. Tests covered private directory creation and reopening, timed reads, reconnect, helper handshake and changing the bridge destination while connected. A pending permission request could move to the new runtime and reject a stale decision. Windows rechecks ownership during long approval reads because socket shutdown alone left a pending read blocked in the trial.
- Claude Code and Cortex Code each returned version output through the native launch path. This test did not cover Codex. The [Windows adapter](../../../packages/reverie-core/src/agents/windows.rs) resolves known npm shims to package entrypoints and passes arguments directly. A version check establishes launch only. Real account, prompt, resume, hook and approval flows remain unverified.

The [temporary SSH trial](implementation.md#batch-4-windows-and-multi-machine-work) verified that a viewer could reach a disposable owner's pipe through the relay, reconnect after interruption and disconnect. The updated NSIS script places `reverie-peer.exe` under the default per-user application directory. We verified the Mac dev bundle's ad hoc signature and relay location. Both packages still need an interactive trial.

### Remaining qualification

Use a disposable workspace and an interactive Windows login for the next trial. Keep SSH aliases, addresses, keys and local runner configuration outside tracked files.

1. Install the dev package on a clean machine. Start a terminal in a folder without Git, close to tray, reopen, terminate only the desktop process and recover the same child. Verify explicit Quit stops the whole local tree. Include long paths, Unicode and nested jobs imposed by launchers.
2. Verify each installed agent with its own CLI settings, hook commands, permission requests, native history and resume. Exercise failed helper lookup and an agent that is absent. Test real WebView2 input, rendering, scrollback and focus.
3. Test pipe rejection across OS accounts, then the separate opt-in peer endpoint under an SSH login. SSH must never relay private host control or agent bridge traffic.
4. Prove installer behavior while an older host still maps the executable and DLL. Verify rollback, retained helper lookup and uninstall before enabling signed Windows updates. Debug packaging provides no evidence of safe replacement.

## Platform implementation map

| Surface | Work and validation |
| --- | --- |
| Build scripts | [tauri.conf.json](../../../apps/desktop/src-tauri/tauri.conf.json) lets the helper build select its target. [stage-bridge.mjs](../../../scripts/stage-bridge.mjs) stages Windows executables with their suffixes. The main development launcher uses Node on both platforms. Verify optimized builds and the release pipeline. Keep debug automation out of release bundles. |
| Native terminal | Keep macOS dylib rpath and architecture checks. Verify Windows DLL lookup in the installed layout, including retained host builds. Update the [debug bridge example](../../../apps/desktop/src-tauri/examples/terminal-debug-bridge.rs) that imports terminal source by path. |
| Process tracking | Use the Windows job for live containment and retain the macOS identity checks for legacy records. Validate CPU and memory with many live runs. |
| CLI launch | [agents.rs](../../../packages/reverie-core/src/agents.rs) already handles PATHEXT discovery. Test actual execution of native executables and supported command wrappers. Resolve user profile, CLI homes, path separators, Unicode, spaces, drive paths, cwd changes and native resume. Do not reconstruct a shell command from untrusted strings. Keep WSL out of the native proof. |
| Hook and agent bridge | Audit [hook_config.rs](../../../packages/reverie-core/src/hook_config.rs) for POSIX shell and curl assumptions, [Codex hook generation](../../../packages/reverie-core/src/codex_hooks.rs) for exact trusted paths and [bridge installation](../../../apps/desktop/src-tauri/src/bridge_installer.rs) for platform-specific configuration. Prefer bundled forwarders. Validate real hook, approval, file-watch, MCP and activity behavior per CLI. Missing third-party executables are capability failures with actionable UI. |
| Files and workspace | Preserve folder-based projects without Git. Use platform file identity where available, otherwise provide existing missing-folder repair. Test General scratch creation, per-user permissions, symlink limitations, long paths and case handling. Never assume a Mac path is meaningful on a Windows owner. |
| UI | [Tauri uses WebView2](https://v2.tauri.app/reference/webview-versions/) on Windows. Verify WebGL2 and fallback, glyphs, scaled monitors, focus after tray restore, mouse, clipboard, IME, Ctrl shortcuts, summon and paste. Remove macOS title-bar offsets and key labels where inapplicable. Check light and dark. |
| Speech and shortcuts | Skip model provisioning and microphone initialization. Suppress microphone, push-to-talk and voice-only settings and hotkeys. Keep text dispatch available. Resolve saved voice defaults to supported behavior without deleting the original preference. Test a viewer that can dictate to a host that cannot. |
| Sleep and resources | Keep-awake and pressure handling currently have platform-specific behavior. Reflect unsupported power controls accurately. Protect active remote work even with the local window hidden. Test system sleep, wake and SSH interruption independently. |
| Release | Build, sign, install, update, repair and uninstall on the supported Windows target. Verify user/channel separation, correct updater artifacts, locked files and installed helper resolution. An uninstall or intentional retirement must surface active runs and clean them deliberately. Never conflate uninstall with relaunch. |

## Future deployment tests

- **Headless.** Run the same runtime via a test executable with explicit roots and no native UI dependency. Exercise start, status, approval timeout, terminal attach and quit with zero viewers. Later a Linux distribution can provide a CLI entry point. SSH reaches a running owner. Logouts, service managers, process groups, signal forwarding, persistent volumes, PID 1 reaping and resource limits require separate deployment proofs. A destroyed container or VM can preserve durable data only if storage survives. ARM builds and memory on small machines are unverified.
- **Mobile.** Build client-only Rust independently. Keep the API narrow enough for a native or Tauri binding with explicit stream cancellation, byte buffer ownership, suspend/reconnect and lease expiry. No mobile UI stack is selected. Do not compile native agent or server dependencies into a phone viewer. No requirement for an always-running phone process.
- **Restricted accessories.** Allow a read-only projection of explicitly selected fields and bounded updates. No implied network access, execution privileges or identity inheritance. Hardware, USB protocol and app implementation are out of scope.

## Decision gates

Do not accept a Windows release on a cross-compile alone. Require a native installed Windows workspace, real local PTYs, verified descendant termination, bilateral remote creation/control and an update under live work. Record adapter availability explicitly. A passing synthetic terminal cannot establish a CLI's native resume, trust or approval behavior.
