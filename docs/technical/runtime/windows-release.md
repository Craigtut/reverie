# Windows installer

Windows ships an x64 NSIS installer without Authenticode. Installed copies check the same feed as macOS. The [release workflow](../../../.github/workflows/release.yml) signs the Windows installer with Reverie's Tauri key and writes the signature into the shared manifest. Windows can still display an unknown publisher warning.

Use the latest release installer once if the existing Windows build predates in-app updates. After that, automatic download, Relaunch to update and install on Quit use the same controls as macOS. The in-app updater can replace the messaging bridge while a CLI is using it. Manual setup still waits for installed helpers to exit. A different host protocol or a file lock that prevents replacement can defer a live upgrade.

## Build the installer

Pull requests, pushes to main and version tags use the same production installer job. CI saves an unsigned installer and checksum. The release draft job signs the update separately.

Use the [manual Windows workflow](../../../.github/workflows/windows-installer.yml) with the installer option checked. Choose the `dev` channel for [side-by-side testing](../packaging-and-distribution.md#test-two-installed-dev-builds) or leave `production` selected for the normal package. It builds the selected revision and saves the installer and SHA-256 checksum as a workflow artifact. It has read-only repository access and uses no release credentials. It creates no release. With the option unchecked it runs the disposable trial below and uploads nothing.

On x64 Windows with the toolchain below, run `npm ci` and `npm run bundle`. The installer appears under `apps/desktop/src-tauri/target/release/bundle/nsis/`. Use this build for the normal Reverie installation. The trial packages have a different application identity.

Obtain the installer from a trusted build. Windows can [warn about unsigned apps](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/smartscreen-reputation). A checksum can detect a transfer error. Anyone who can replace both files could also change that checksum.

## Run the trial

Use a clean checkout in a disposable Windows login with the MSVC x64 Rust toolchain, Windows SDK, Node 22, Zig 0.15.2 and WebView2. Run from the repository root in PowerShell.

```powershell
npm ci
./scripts/windows-installer.ps1 -Unsigned
```

The [script](../../../scripts/windows-installer.ps1) generates a unique product name and app identifier ending in `.dev` for each trial. It builds two test versions, 0.0.1 and 0.0.2, without changing the checked-in manifests. It leaves the installers and config overlays under the ignored desktop target directory. Never distribute these installers. Use the disposable login. The trial launches a headless session host. The installed trial desktop runs a [test entry point](../../../apps/desktop/src-tauri/tests/session_host/windows.rs) compiled only with the rehearsal feature and a trial configuration. It uses the real Tauri updater with a temporary signing key and loopback feed. The mock window avoids workspace and CLI setup.

Run the trial in a signed-in Windows desktop session to exercise NSIS relaunch. In service session 0 the script checks replacement with restart disabled. A service session cannot establish whether NSIS can reopen a window for the user.

The first installation must register the expected host protocol and place the x64 desktop, Ghostty DLL, and three agent helpers together. While each file is open for reading, replacement must exit with code 2 and leave all five hashes unchanged. A separate locked legacy relay fixture must block an upgrade. Once unlocked, it must disappear on replacement. The [session host test](../../../apps/desktop/src-tauri/tests/session_host.rs) uses the installed executable and DLL through the production private image launcher. It releases the launcher's marker handle before starting a real ConPTY child. Once the child is ready, the installed MCP helper lists peers through the host. The viewer disconnects with that helper still running. The installed desktop rejects an incorrect version and altered installer bytes, downloads and checks the signed package, then launches NSIS and exits. The new executable records its version when relaunched. The script temporarily changes the trial registry's host protocol to 2 and tries to downgrade to 0.0.1. That attempt and an uninstall with the original protocol restored must both return 2 and preserve every payload hash.

The next viewer checks the host and child PIDs and sends new input. The child invokes the installed Codex hook at the absolute path it received before replacement. A loopback listener checks the token, child PID and input in the POST. The viewer also checks a terminal title reply containing the PID. The same MCP helper must list peers again through the replacement service. The script checks that the retained executable matches the original hash and that the next launch reclaims the file after the helper exits. Stop must leave an exit receipt and an empty Windows job. After stop the script rolls back with the original installer, checks all five hashes against the first install, then installs the update again without requesting a restart. It verifies that the app stayed closed before checking that uninstall removes the installation and its uninstall entry. NSIS can retain the last install location. The script removes that trial key only when it contains just the expected path. On failure the script preserves evidence in the disposable environment.

## Native trial result

The earlier six-file unsigned x64 trial passed on Windows with Zig 0.15.2. Both optimized packages used the same source snapshot with different version overlays. All six individual lock checks preserved every installed payload hash. The original ConPTY child survived the upgrade, the blocked incompatible downgrade and the blocked uninstall. The installed hook delivered the expected POST and the child produced its terminal reply after reconnect. After stop, rollback restored all six original hashes and uninstall removed the trial directory and uninstall entry.

The signed updater trial replaced the desktop in a noninteractive session but could not reopen it there. Repeating the trial in an interactive session verified version 0.0.2 reopened, the original child replied and the new hook worked. The second update stayed closed as requested. This exercised the installed update handoff with a test window and fixture process. The hosted release workflow and production feed remain untested.

A repeat with a long-running installed MCP helper reproduced an executable lock missed by the terminal-only trial. The in-app updater now moves the mapped file aside before setup. With the fix, the same helper PID returned the correct peer list before and after relaunch. The retired file matched the old executable and the next trial launch reclaimed it after the helper exited. The remaining lock, rollback, Quit and uninstall checks also passed.

## Optional future Authenticode trial

Use an approved signing machine and a reviewed checkout. An existing code-signing certificate in the current user's Personal store must have access to its private key. Supply its thumbprint and the provider's HTTPS RFC 3161 timestamp URL. This mode invokes signing and contacts the timestamp service. Keep key material off the command line and out of the repository.

```powershell
./scripts/windows-installer.ps1 -Thumbprint $thumbprint -TimestampUrl $timestampUrl
```

The [Tauri Windows signing configuration](https://v2.tauri.app/distribute/sign/windows/) selects the certificate by thumbprint. The trial requests SHA-256 file digests and [RFC 3161 timestamps](https://learn.microsoft.com/en-us/windows/win32/seccrypto/signtool). It checks the signer, timestamp and Windows trust result on each installer before execution and on every installed payload and uninstaller. Any missing signature fails the trial. There is no automatic fallback to unsigned mode.

## Before enabling distribution

- Use the unsigned installer for an upgrade through an installed desktop workspace with a real agent. The trial uses a fixture and simulates a newer host protocol in the registry. Exercise actual cross-version protocol changes, rollback across data migrations and recovery after a partial write using the [Windows qualification checklist](platforms.md#remaining-qualification).
- Verify the release identity, default install location and installed agent helpers separately. Exercise the production installer on a clean machine, including WebView2 setup and a real user session.
- Verify the published feed against both installed platforms. Windows [bundler settings](../../../apps/desktop/src-tauri/tauri.windows.conf.json) leave automatic artifact generation off because the [draft job](../../../scripts/release-feed.mjs) signs the final installer after naming it. Check the host protocol, release version and both platform aliases in the draft before publication.
