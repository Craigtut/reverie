# Platform boundaries and Windows qualification

[Decision record](README.md) · [Device operations](connections.md) · [Build and update constraints](updates-migration.md)

Windows is one full desktop deliverable. It must create native local work, control another machine and accept a Mac controlling a native Windows session. A Windows viewer alone does not meet the goal. Headless, mobile and accessory distribution are future work. Prove the dependency boundaries now.

## macOS CLI history and resume

On 2026-12-12, three installed CLIs ran in disposable homes with a loopback text fixture. The sandbox blocked external connections and Keychain access. For each CLI, a second process resumed by native ID. Its request contained the first prompt, the fixture reply and the follow-up. Both turns appeared in the original transcript.

- Codex CLI 0.177.3 ran interactively in a PTY with `--cd` and `--ask-for-approval on-request`. The copied executable lacked its background server package, so both launch and `resume` used `--no-daemon`.
- Claude Code 2.1.346 used print mode with `--session-id`, then `--resume` and the same UUID.
- Cortex Code 0.9.0 used `exec --permission-mode ask` and `--resume` with a custom local provider. The fixture omitted model discovery. An explicit model worked.

These checks covered the CLIs directly. Repeat through Reverie with installed helpers, interactive approvals and real accounts to qualify desktop continuity across an update.

## Native Windows development build

The x64 [Windows configuration](../../../apps/desktop/src-tauri/tauri.windows.conf.json) builds one NSIS installer with the desktop, `ghostty-vt.dll`, three agent helpers and the SSH relay. The release workflow adds the Tauri signature after packaging. Installed production builds use the shared update feed.

The native trial used Windows x64 and Zig 0.15.2. Both Ghostty crates are pinned to 0.2.0. The runner built the web assets and debug helpers before running the Tauri debug build with the NSIS target and prebuild disabled. Unsigned test packages used a separate product name, dev identifier, installation directory, WebView2 profile and scratch home. The trial version numbers below came from Tauri config overlays. They are not published releases.

Use [run-with-zig.mjs](../../../scripts/run-with-zig.mjs) for Windows desktop builds and tests. It defaults `LIBGHOSTTY_VT_SYS_OPTIMIZE` to `ReleaseFast` on Windows. Set the same environment variable when invoking Cargo or Tauri directly. Rust debug assertions and the dev channel remain available.

The Zig Debug DLL crashed two installed hosts in `simdutf::convert_utf8_to_utf32_with_errors`. A single printable ASCII byte passed to `ghostty_terminal_vt_write` reproduced the access violation outside Reverie. ReleaseFast, ReleaseSafe and Debug with SIMD disabled all handled repeated UTF-8 writes. After a debug installer upgrade through the wrapper, the installed DLL matched the build output and two ConPTY fixtures streamed output concurrently. The [session host test](../../../apps/desktop/src-tauri/tests/session_host.rs) also passed.

### What the native checks established

- The [session host test](../../../apps/desktop/src-tauri/tests/session_host.rs) starts the actual executable with a disposable workspace. The fixture signals readiness, the viewer disconnects and a new connection reads the original PID. The child records the new input in its temporary directory so terminal echo cannot satisfy the check. Stop writes an exit record and leaves the Windows job empty. The same test passed against the bundled build output with only Windows system directories on PATH. This exercises the host process without opening the desktop window.
- [Windows launch](../../../packages/reverie-core/src/pty/windows.rs) attaches ConPTY and the job at process creation. The primary thread starts suspended until the host commits PID and creation time. Setting invalid initial standard handles prevents redirected host streams from leaking into the child. The native checks covered a failed identity write, input, resize, output drain and descendant cleanup on explicit stop and loss of the job owner. [Recovery](../../../packages/reverie-core/src/pty/windows/job.rs) queries the run's named job. An inconclusive query leaves the session reserved.
- [Local IPC](../../../packages/reverie-core/src/local_ipc.rs) uses local-only Windows pipes with a per-user access list. The peer PID and ticket secret bind control to the expected host. Tests covered private directory creation and reopening, timed reads, reconnect, helper handshake and changing the bridge destination while connected. A pending permission request could move to the new runtime and reject a stale decision. Windows rechecks ownership during long approval reads because socket shutdown alone left a pending read blocked in the trial.
- The [Windows adapter](../../../packages/reverie-core/src/agents/windows.rs) resolves known npm shims to package entrypoints and passes arguments directly. In isolated homes, Claude Code and Cortex Code 0.7.0 printed version and help through ConPTY. Claude reached its welcome screen and stopped at the deliberately offline network check. Cortex rejected `--permission-mode ask`. Without flags it reached sign-in and exited on Ctrl+C. The [compatibility check](../../../packages/reverie-core/src/agents/cortex_cli.rs) recognized version 0.7 and reported the upgrade requirement. Newer Windows Cortex versions still need testing. This trial did not cover Codex. No provider prompts or accounts were used.

### Installed desktop and updates

- An interactive Windows test launched the installed app. UI Automation found the WebView2 document, project navigation and new session controls. Closing the main window hid its native handle while the owner stayed alive. A second launch exited and the original handle became visible again.
- A trial invoked the installed tray menu's Quit command with two ConPTY fixtures reporting working status through local hooks. Choosing Keep Reverie open preserved both streams. Repeating Quit and confirming stopped all nine recorded processes, including both hosts and MCP helpers. Physical tray interaction remains unverified.
- The [NSIS hooks](../../../apps/desktop/src-tauri/native/installer.nsh) replace the default force-shutdown check for install and uninstall. They probe each installed payload for exclusive write access before changing files. With the original installed desktop acting as the terminal host, silent upgrade and uninstall both returned 2. The same process accepted input after reconnect. Individual locks on the DLL and each of the four helpers also blocked replacement. All installed hashes stayed unchanged. An unlocked upgrade from 0.8.0 to 0.8.1 succeeded.
- [Private host images](../../../apps/desktop/src-tauri/src/terminal/host/windows_image.rs) keep the executable and DLL outside the installation while a terminal runs. The installer creates `reverie-hosts.lock` and records the host protocol under the per-user uninstall key. Hosts keep the marker open for reading. Uninstall, relocation and a protocol change require an unlocked marker. An in-place compatible update can replace the installed files after the desktop and any installed helper processes exit.
- A temporary variant of the session host test launched a real ConPTY fixture from the installed 0.8.2 payload using the private image path. After releasing the parent marker handle and disconnecting the viewer, the 0.8.3 installer ran with `/S /NS /UPDATE`. The installed executable changed. Uninstall returned 2 while the host stayed active. The test reattached to the same child PID, delivered input, read its reply and stopped the run with an empty job. A separate held marker with an incompatible test protocol in the trial registry also blocked replacement. After the run, the upgraded app passed the window check again and a normal silent uninstall removed the installation.

The [repeatable installer trial](windows-release.md#native-trial-result) now runs that live upgrade with optimized packages and verifies the hook, terminal reply and rollback.

The [temporary SSH trial](implementation.md#batch-4-windows-and-multi-machine-work) verified that a viewer could reach a disposable owner's pipe through the relay, reconnect after interruption and disconnect. The updated NSIS script places `reverie-peer.exe` under the default per-user application directory. We verified the Mac dev bundle's ad hoc signature and relay location. The subsequent [installed desktop trial](implementation.md#installed-desktop-pairing) verified pairing, terminal input in both directions and reconnect with disposable CLI stand-ins.

### Remaining qualification

Use a disposable workspace and an interactive Windows login for the next trial. Keep SSH aliases, addresses, keys and local runner configuration outside tracked files.

1. On a clean machine, start a terminal in a folder without Git from the installed UI. Use the tray menu to reopen, terminate only the desktop process and recover the same child. Verify explicit Quit stops the whole local tree. Include long paths, Unicode and nested jobs imposed by launchers.
2. Verify each installed agent with its own CLI settings, hook commands, permission requests, native history and resume. Exercise failed helper lookup and an agent that is absent. Test real WebView2 input, rendering, scrollback and focus.
3. Test pipe rejection across OS accounts, then the separate opt-in peer endpoint under an SSH login. SSH must never relay private host control or agent bridge traffic.
4. Verify an in-app upgrade with the release installer, helper invocation after replacement, multiple surviving generations, rollback and relaunch from the installed UI. The lock checks are a preflight. They cannot prevent a new helper starting mid-copy or undo partial writes after an installer failure.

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
| Release | Build, install, update, repair and uninstall the unsigned package on the supported Windows target. Verify user/channel separation, locked files and installed helper resolution. An uninstall or intentional retirement must surface active runs and clean them deliberately. Never conflate uninstall with relaunch. |

## Future deployment tests

- **Headless.** Run the same runtime via a test executable with explicit roots and no native UI dependency. Exercise start, status, approval timeout, terminal attach and quit with zero viewers. Later a Linux distribution can provide a CLI entry point. SSH reaches a running owner. Logouts, service managers, process groups, signal forwarding, persistent volumes, PID 1 reaping and resource limits require separate deployment proofs. A destroyed container or VM can preserve durable data only if storage survives. ARM builds and memory on small machines are unverified.
- **Mobile.** Build client-only Rust independently. Keep the API narrow enough for a native or Tauri binding with explicit stream cancellation, byte buffer ownership, suspend/reconnect and lease expiry. No mobile UI stack is selected. Do not compile native agent or server dependencies into a phone viewer. No requirement for an always-running phone process.
- **Restricted accessories.** Allow a read-only projection of explicitly selected fields and bounded updates. No implied network access, execution privileges or identity inheritance. Hardware, USB protocol and app implementation are out of scope.

## Decision gates

Do not accept a Windows release on a cross-compile alone. Require a native installed Windows workspace, real local PTYs, verified descendant termination, bilateral remote creation/control and an update under live work. Record adapter availability explicitly. A passing synthetic terminal cannot establish a CLI's native resume, trust or approval behavior.
