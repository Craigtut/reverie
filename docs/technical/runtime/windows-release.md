# Windows installer rehearsal

The [manual Windows workflow](../../../.github/workflows/windows-installer.yml) tests optimized x64 NSIS builds on a disposable Windows runner. It has read-only repository access, requests no release credentials and uploads nothing. It runs independently of the macOS tag workflow.

## Run the trial

Use a clean checkout in a disposable Windows login with the MSVC x64 Rust toolchain, Windows SDK, Node 22, Zig 0.15.2 and WebView2. Run from the repository root in PowerShell.

```powershell
npm ci
./scripts/windows-installer.ps1 -Unsigned
```

The [script](../../../scripts/windows-installer.ps1) generates a unique product name and app identifier ending in `.dev` for each trial. It builds two test versions, 0.0.1 and 0.0.2, without changing the checked-in manifests. It leaves the installers and config overlays under the ignored desktop target directory. Never distribute these installers. Use the disposable login even though the trial does not launch the app. Manually launching the test app can access the development CLI scratch home.

The first installation must register the expected host protocol and place the x64 desktop, Ghostty DLL, three agent helpers and peer relay together. While each file is open for reading, replacement must exit with code 2 and leave all six hashes unchanged. With just the host marker open, a compatible update must succeed, replace the executable and refuse uninstall. After the marker closes, uninstall must remove the installation and its registry entry. On failure the script stops and preserves evidence in the disposable environment.

## Native trial result

The unsigned trial passed on Windows x64 with Zig 0.15.2. Both optimized packages built from a repository snapshot with the new script. All six individual lock checks preserved every installed payload hash. The marker allowed the update and blocked uninstall until released. The final uninstall removed the trial installation and registry entry.

This run covered the local script. The GitHub job, signed mode and live-session replacement still need separate verification.

## Rehearse Authenticode signing

Use an approved signing machine and a reviewed checkout. An existing code-signing certificate in the current user's Personal store must have access to its private key. Supply its thumbprint and the provider's HTTPS RFC 3161 timestamp URL. This mode invokes signing and contacts the timestamp service. Keep key material off the command line and out of the repository.

```powershell
./scripts/windows-installer.ps1 -Thumbprint $thumbprint -TimestampUrl $timestampUrl
```

The [Tauri Windows signing configuration](https://v2.tauri.app/distribute/sign/windows/) selects the certificate by thumbprint. The trial requests SHA-256 file digests and [RFC 3161 timestamps](https://learn.microsoft.com/en-us/windows/win32/seccrypto/signtool). It checks the signer, timestamp and Windows trust result on each installer before execution and on every installed payload and uninstaller. Any missing signature fails the trial. There is no automatic fallback to unsigned mode.

## Before enabling distribution

- Run the signed trial and record both installer hashes. Repeat with a real installed workspace and a live ConPTY child. The trial holds the marker with a file handle. It cannot prove continuity of an actual session, helper invocation after replacement or recovery after a partial write. Cover protocol changes, downgrade and rollback using the [Windows qualification checklist](platforms.md#remaining-qualification).
- Verify the release identity, default install location and installed relay separately. Exercise the production installer on a clean machine, including WebView2 setup and a real user session.
- Keep [Windows updater artifacts](../../../apps/desktop/src-tauri/tauri.windows.conf.json) and [in-app updates](../../../apps/desktop/src-tauri/src/updates.rs) disabled. Authenticode and [Tauri update signatures](https://v2.tauri.app/plugin/updater/) serve separate purposes. Before publishing a Windows feed, verify the exact installer bytes, signed version and platform mapping, reject tampering and rehearse the [shutdown and recovery sequence](updates-migration.md) through the installed app. This trial creates no feed or updater keys.
