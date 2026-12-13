# Windows installer

Windows ships as an unsigned x64 NSIS installer. A Windows code-signing certificate is optional. Upgrades use the full installer and leave compatible sessions running. In-app downloads stay disabled. The [macOS release workflow](../../../.github/workflows/release.yml) still signs and notarizes Mac builds.

## Build the installer

Use the [manual Windows workflow](../../../.github/workflows/windows-installer.yml) with the installer option checked. It builds the selected revision and saves the installer and SHA-256 checksum as a workflow artifact. It has read-only repository access and uses no release credentials. It creates no release. With the option unchecked it runs the disposable trial below and uploads nothing.

On x64 Windows with the toolchain below, run `npm ci` and `npm run bundle`. The installer appears under `apps/desktop/src-tauri/target/release/bundle/nsis/`. Use this build for the normal Reverie installation. The trial packages have a different application identity.

Obtain the installer from a trusted build. Windows can [warn about unsigned apps](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/smartscreen-reputation). A checksum can detect a transfer error. Anyone who can replace both files could also change that checksum.

## Run the trial

Use a clean checkout in a disposable Windows login with the MSVC x64 Rust toolchain, Windows SDK, Node 22, Zig 0.15.2 and WebView2. Run from the repository root in PowerShell.

```powershell
npm ci
./scripts/windows-installer.ps1 -Unsigned
```

The [script](../../../scripts/windows-installer.ps1) generates a unique product name and app identifier ending in `.dev` for each trial. It builds two test versions, 0.0.1 and 0.0.2, without changing the checked-in manifests. It leaves the installers and config overlays under the ignored desktop target directory. Never distribute these installers. Use the disposable login. The trial launches a headless session host. Opening the desktop window manually can access the development CLI scratch home.

The first installation must register the expected host protocol and place the x64 desktop, Ghostty DLL, three agent helpers and peer relay together. While each file is open for reading, replacement must exit with code 2 and leave all six hashes unchanged. The [session host test](../../../apps/desktop/src-tauri/tests/session_host.rs) uses the installed executable and DLL through the production private image launcher. It releases the launcher's marker handle before starting a real ConPTY child. Once the child is ready, the viewer disconnects and the installer replaces the desktop executable in place. The script temporarily changes the trial registry's host protocol to 2 and tries to downgrade to 0.0.1. That attempt and an uninstall with the original protocol restored must both return 2 and preserve every payload hash.

The next viewer checks the host and child PIDs and sends new input. The child invokes the installed Codex hook at the absolute path it received before replacement. A loopback listener checks the token, child PID and input in the POST. The viewer also checks a terminal title reply containing the PID. Stop must leave an exit receipt and an empty Windows job. After stop the script rolls back with the original installer, checks all six hashes against the first install, then verifies uninstall removes the installation and its uninstall entry. NSIS can retain the last install location. The script removes that trial key only when it contains just the expected path. On failure the script preserves evidence in the disposable environment.

## Native trial result

The unsigned x64 trial passed on Windows with Zig 0.15.2. Both optimized packages used the same source snapshot with different version overlays. All six individual lock checks preserved every installed payload hash. The original ConPTY child survived the upgrade, the blocked incompatible downgrade and the blocked uninstall. The installed hook delivered the expected POST and the child produced its terminal reply after reconnect. After stop, rollback restored all six original hashes and uninstall removed the trial directory and uninstall entry.

This run covered the local script. The GitHub job has not been exercised.

## Optional future Authenticode trial

Use an approved signing machine and a reviewed checkout. An existing code-signing certificate in the current user's Personal store must have access to its private key. Supply its thumbprint and the provider's HTTPS RFC 3161 timestamp URL. This mode invokes signing and contacts the timestamp service. Keep key material off the command line and out of the repository.

```powershell
./scripts/windows-installer.ps1 -Thumbprint $thumbprint -TimestampUrl $timestampUrl
```

The [Tauri Windows signing configuration](https://v2.tauri.app/distribute/sign/windows/) selects the certificate by thumbprint. The trial requests SHA-256 file digests and [RFC 3161 timestamps](https://learn.microsoft.com/en-us/windows/win32/seccrypto/signtool). It checks the signer, timestamp and Windows trust result on each installer before execution and on every installed payload and uninstaller. Any missing signature fails the trial. There is no automatic fallback to unsigned mode.

## Before enabling distribution

- Use the unsigned installer for an upgrade through an installed desktop workspace with a real agent. The trial uses a fixture and simulates a newer host protocol in the registry. Exercise actual cross-version protocol changes, rollback across data migrations and recovery after a partial write using the [Windows qualification checklist](platforms.md#remaining-qualification).
- Verify the release identity, default install location and installed relay separately. Exercise the production installer on a clean machine, including WebView2 setup and a real user session.
- Keep [Windows updater artifacts](../../../apps/desktop/src-tauri/tauri.windows.conf.json) and [in-app updates](../../../apps/desktop/src-tauri/src/updates.rs) disabled. Authenticode and [Tauri update signatures](https://v2.tauri.app/plugin/updater/) serve separate purposes. Before publishing a Windows feed, verify the exact installer bytes, signed version and platform mapping, reject tampering and rehearse the [shutdown and recovery sequence](updates-migration.md) through the installed app. This trial creates no feed or updater keys.
