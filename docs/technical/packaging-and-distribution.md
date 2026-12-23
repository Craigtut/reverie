# Packaging and Distribution

How Reverie is built into a distributable desktop app, how the Ghostty terminal
core is shipped without runtime `DYLD_LIBRARY_PATH` hacks, and how releases are
cut. Read this before touching the release pipeline, `tauri.conf.json` bundling,
or anything that links `libghostty-vt`.

## The problem today

Reverie links the Ghostty VT core through `libghostty-vt` / `libghostty-vt-sys`.
The `-sys` build script runs `zig build -Demit-lib-vt`, which produces a shared
library, and then tells Cargo to link it dynamically:

```
cargo:rustc-link-search=native=<OUT_DIR>/ghostty-install/lib
cargo:rustc-link-lib=dylib=ghostty-vt
```

It does **not** emit any rpath. As a result:

- The dylib's install name is `@rpath/libghostty-vt.dylib`.
- The Reverie binary records a load command for `@rpath/libghostty-vt.dylib`
  but carries **no `LC_RPATH`** entries, so `@rpath` resolves to nothing.
- `cargo run` and `cargo test` still work, because Cargo automatically adds the
  `rustc-link-search` native directory to the dynamic loader path for processes
  it launches. This masks the missing rpath during development.
- A binary launched directly (for example `npm run run:release`) or one inside
  a packaged `.app` gets no such help, so it fails to find the dylib. The
  current workaround is to set `DYLD_LIBRARY_PATH` to the hashed build-output
  directory at runtime.

`DYLD_LIBRARY_PATH` at runtime is a development crutch, not an architecture. It
cannot survive packaging (the build-output path is hashed and absent from a
shipped app), and it was the reason app bundling stayed disabled. This has been
fixed (see "How it works" below): `DYLD_LIBRARY_PATH` no longer appears anywhere
in the runtime story, for development or for production bundles.

This is a build-and-link-layer problem. It is **not** an application-level
re-architecture: the domain, runtime, terminal-boundary, and UI layers are
unaffected. Only the native-link and packaging seam needs to change.

## Evidence

From the current release build (`otool`):

- Dylib install name: `@rpath/libghostty-vt.dylib`.
- Binary reference: `@rpath/libghostty-vt.dylib`, with **no `LC_RPATH`**.
- The dylib's only external dependency is `/usr/lib/libSystem.B.dylib`. Zig
  statically folds simdutf, Highway, and compiler-rt into the dylib, so it is
  fully self-contained.

The build also emits a static archive, `libghostty-vt.a`, alongside the dylib.

## How it works (implemented and verified)

The dylib is the clean artifact: it depends only on `libSystem`, so it is copied
into the app bundle and resolved with a normal rpath. No `DYLD_LIBRARY_PATH`
anywhere, in development or production.

**1. Baked rpath (`apps/desktop/src-tauri/build.rs`).** The build script emits,
for macOS bins only:

```
cargo:rustc-link-arg-bins=-Wl,-rpath,@executable_path/../Frameworks
```

That resolves `@rpath/libghostty-vt.dylib` to
`Reverie.app/Contents/Frameworks/libghostty-vt.dylib`. It targets bins only (so
test binaries stay clean) and keys off `CARGO_CFG_TARGET_OS`. Reverie ships
macOS (Apple Silicon) only, so this is the only rpath emitted.

**2. Dylib staging (same `build.rs`).** Staging is done in `build.rs`, *not* in a
`beforeBundleCommand`, on purpose: `tauri_build::build()` validates that the
configured `macOS.frameworks` files exist, and that check runs at **compile**
time, before any bundle phase (a `beforeBundleCommand` would be too late, and a
plain `cargo build` would fail the validation). Our `libghostty-vt-sys`
dependency builds the dylib earlier in the same `cargo` invocation, so by the
time `build.rs` runs the dylib already exists. `build.rs` finds the freshest
`<target>/<profile>/build/libghostty-vt-sys-*/out/ghostty-install/lib/libghostty-vt.dylib`
(derived from `OUT_DIR`, so it stays correct under `--target <triple>`, where the
path becomes `target/<triple>/<profile>/build`), resolves the symlink chain to
real bytes, and copies it to `apps/desktop/src-tauri/frameworks/libghostty-vt.dylib`
(gitignored). The staged file keeps the name `libghostty-vt.dylib` because that
is the dylib's install id (`@rpath/libghostty-vt.dylib`).

Note: the `libghostty-vt` bindings crate has no build script, so the
`DEP_GHOSTTY_VT_*` metadata that the `-sys` crate exports is not forwarded to
`reverie-desktop`. That is why staging globs the build directory rather than
reading a dependency variable.

**3. Bundling (`tauri.conf.json`).** `bundle.active` is `true` and the staged
dylib is listed under the macOS frameworks:

```jsonc
"bundle": {
  "active": true,
  "macOS": { "frameworks": ["frameworks/libghostty-vt.dylib"] }
}
```

Tauri copies it into `Contents/Frameworks` and signs it (ad-hoc without a
Developer ID, real signing when one is configured).

**Monorepo hook directory.** Tauri runs `beforeBuildCommand` /
`beforeBundleCommand` from the **parent of the `tauri.conf.json` directory**,
which in this repo is `apps/desktop` (not `src-tauri`, and not the repo root).
So `beforeBuildCommand` is `npm --prefix ../.. run build:web` (`../..` from
`apps/desktop` is the repo root). Getting this wrong fails the build with an
`npm ENOENT ... package.json` error pointing at the wrong directory.

**4. No DYLD in the scripts.** `dev:desktop`, `dev:tauri`, and `run:release` use
`cargo run`, which injects the dylib search path for the process it launches, so
none of them set `DYLD_LIBRARY_PATH`. `npm run bundle` produces the `.app` and
`.dmg` through `scripts/tauri-bundle.mjs`. If `TAURI_SIGNING_PRIVATE_KEY` is not
set locally, that wrapper disables updater artifact creation for the local build
only, because Tauri requires a private updater key whenever updater artifacts are
enabled and a public key is configured. `npm run bundle:updater` keeps updater
artifact creation mandatory and fails if the private key is absent.

**Verified.** `npm run bundle` produced `Reverie.app` (with
`Contents/Frameworks/libghostty-vt.dylib`) and `Reverie_0.4.0_aarch64.dmg`. The
bundled binary carries the `@executable_path/../Frameworks` rpath, and launching
it with no `DYLD_*` set produced no `Library not loaded` error (a load-time
linked dylib aborts at startup if unresolved, so this is conclusive). A local
bundle without Apple credentials is ad-hoc signed and is for install smoke tests,
not distribution.

## Bridge helpers

The inter-agent connection bridge hands each agent CLI (Claude Code, Codex,
Cortex) an absolute path to a helper binary (`reverie-bridge`) and lets the CLI
spawn it as a stdio MCP server. A second helper, `reverie-bridge-preturn-hook`,
backs the pre-turn lifecycle hook. A third, `reverie-codex-hook`, is the Codex
command hook: Codex runs it on each lifecycle event, and it forwards the hook
JSON from stdin into the desktop app's localhost hook server at `/hooks/codex`.
All three must exist on disk at the path written into the CLI's config, or the
agent reports `MCP client failed to start: No such file or directory`.

Device links run inside the desktop process. Staging clears stale copies of the old relay from build output. The Mac bundle verifier rejects a leftover relay. The Windows installer retires it on an in-place upgrade of a registered installation.

The load-bearing invariant is **the helper lives next to the desktop binary**.
`resolve_bridge_binaries` (in `connection_commands.rs`) writes
`current_exe().parent()/reverie-bridge`, with a dev-only fallback to the root
workspace target dir. `install_*_bridge` refuses to write a path that does not
exist (`BridgeBinaries::ensure_present`), so a half-built tree fails loudly
instead of poisoning a user's config.

Two facts make staging necessary. First, the helpers are members of the **root**
cargo workspace and build into `<repo>/target`, while the desktop app is its own
nested workspace and builds into `apps/desktop/src-tauri/target`, so they never
land in the same directory on their own. Second, a bundled `.app` needs the
helper inside `Contents/MacOS/`, signed. Both are solved by
`scripts/stage-bridge.mjs`, which builds the helper crate (`cargo build -p
reverie-bridge`, no Zig needed) and copies each binary to:

- `apps/desktop/src-tauri/binaries/<name>-<target-triple>` (gitignored): the
  Tauri `externalBin` staging location. `tauri.conf.json > bundle > externalBin`
  lists `binaries/reverie-bridge`, `binaries/reverie-bridge-preturn-hook`,
  and `binaries/reverie-codex-hook`. The bundler copies them into `Contents/MacOS/`
  (triple suffix stripped) and signs them next to the main binary.
- `apps/desktop/src-tauri/target/<profile>/<name>`: next to the dev/run desktop
  binary, so `current_exe().parent()` resolves in `npm run dev` / `run:release`.

Staging is wired in two ways. The cargo-direct scripts (`dev:desktop`,
`dev:tauri`, `build:desktop`, `run:release`) call `npm run stage:bridge`
themselves; `npm run bundle` and the release CI go through Tauri, so
`beforeBuildCommand` / `beforeDevCommand` stage the helpers (with the fixed
`--triple aarch64-apple-darwin`, matching the bundle target).

`tauri_build::build()` validates configured `externalBin` files at **compile**
time, the same as `frameworks` (a bare `cargo check` of the desktop crate fails
with `resource path binaries/reverie-bridge-<triple> doesn't exist` otherwise).
So `build.rs` also ensures those files exist: for each helper it copies the
freshly built binary from `<root>/target/<profile>/` when present, and otherwise
writes a zero-byte placeholder (logged as a warning). That keeps bare `cargo
check`, rust-analyzer, and `npm run check` green without a prior staging step.
The placeholder is never shipped: `beforeBuildCommand` runs `stage-bridge.mjs`
ahead of the bundle, so by the time the bundler copies `externalBin` the real
signed binary is in place. `build.rs` does **not** build the helper crate
(cargo cannot reentrantly build a sibling crate); `stage-bridge.mjs` owns the
build.

The browser-only terminal debug bridge (`terminal-debug-bridge`) lives under
Cargo `examples/` and is launched only by `npm run dev:terminal-bridge`. It must
not be a Cargo bin target in the Tauri package, because Tauri treats package bins
as app bundle binaries. `scripts/stage-bridge.mjs` still removes stale
release-profile `terminal-debug-bridge` artifacts before bundling so a local or
CI cache cannot leak the dev helper into `Contents/MacOS/`.

## Why not static linking (yet)

It is tempting to link `libghostty-vt.a` and ship a single self-contained
binary with no dylib, no rpath, and no bundling. That is the ideal end state,
but the archive that exists today is not self-contained:

- Its undefined symbols include the C++ runtime (`__cxa_throw`,
  `_Unwind_Resume`, `operator delete`, `std::exception::what`), because simdutf
  and Highway are C++.
- It needs compiler-rt builtins (`__extendxftf2`, `__udivti3`, `__umodti3`),
  UBSan handlers (`__ubsan_handle_*`), and stack-protector symbols
  (`__stack_chk_*`).
- It references simdutf and Highway symbols (`simdutf::...`, `hwy::...`) whose
  object code Zig kept in separate archives and folded into the dylib, but did
  **not** include in `libghostty-vt.a`.

So a working static link would need to: gather all of Zig's component archives
(ghostty-vt + simdutf + highway + compiler-rt), link `libc++`, and declare the
extra system libraries. The `-sys` crate does not expose those today. Making
this clean is a worthwhile upstream contribution to `libghostty-vt-sys` (emit a
complete static bundle, or a `static` feature that lists every required link
input), and would remove the entire dylib/bundling concern on all platforms.
Until then, bundling the self-contained dylib is the lower-risk path.

Tracking item: file an upstream issue/PR on `libghostty-vt-sys` for a complete
static-link option, then revisit.

## Windows

The [Windows installer](runtime/windows-release.md) is an x64 NSIS package without Authenticode. Build it on Windows with `npm run bundle` or select the installer option in the manual workflow. The release workflow signs that same installer with the Tauri update key and adds it to the shared feed. An installed copy with the updater enabled can check, download and apply a release just like the Mac app. Older Windows builds with the updater disabled require one manual upgrade.

## On-device speech (Swift build, runtime model, microphone)

The `reverie-speech` crate's `asr` feature pulls `fluidaudio-rs`, whose build
script runs `swift build -c release` to compile a Swift `FluidAudioBridge` over
CoreML. Unlike Ghostty this **static-links** into the executable, so there is no
dylib to stage or bundle. Three consequences for packaging:

- **Swift toolchain at build time.** Xcode Command Line Tools must be present
  (`swift` resolves from there; the desktop `build.rs` preflights it). CI macOS
  runners already have it.
- **Swift runtime rpath.** The static bridge references the OS Swift runtime
  (`@rpath/libswift_Concurrency.dylib`, etc.), which lives in `/usr/lib/swift`
  (in the dyld shared cache). Both `reverie-speech`'s and the desktop's build
  scripts bake `-rpath /usr/lib/swift` so the app loads. No Swift runtime ships
  in the bundle (it is part of the OS on macOS 14+).
- **Model downloaded at runtime, not bundled.** The ~500MB Parakeet model is
  fetched by FluidAudio from Hugging Face into its home cache
  (`~/.cache/fluidaudio/...`), provisioned eagerly on first launch. It lives
  **outside the signed `.app` bundle**, so it cannot break the code signature or
  notarization seal, and it is shared across the dev and prod channels (model
  weights, not user data; `npm run dev:reset` does not wipe it). The download is
  native Rust/Swift HTTP, unaffected by the WebView CSP.

Microphone access needs two files next to `tauri.conf.json`, both new:
`Info.plist` (Tauri v2 merges it) carries `NSMicrophoneUsageDescription` (the TCC
prompt string), and `Entitlements.plist` (referenced by `bundle.macOS.entitlements`)
carries `com.apple.security.device.audio-input` for the hardened runtime. The app
is **not** sandboxed (it spawns PTYs and child CLIs), so this is the device
entitlement, not a sandbox exception. **Dev-channel caveat:** `npm run dev` runs a
bare `cargo run` binary with no merged Info.plist/entitlements, so the TCC prompt
may misattribute; live microphone capture must be verified in a built bundle
(`npm run bundle`), while `npm run dev` is fine for provisioning/permission UI
state and the fixture-based transcription test.

## Code signing and notarization

- **macOS**: distribution outside the App Store requires a Developer ID
  certificate, signing the app and the bundled dylib, then notarizing. Tauri
  signs `Contents/Frameworks` contents when a signing identity is configured.
  The release workflow requires these repository secrets and fails before the
  long build if any are absent:
  `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY`,
  `APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID`. A local `npm run bundle` can
  still produce an ad-hoc app/DMG for smoke testing, but it is not a distributable
  release artifact.

### Mac pairing after an update

The existing GitHub release workflow handles Developer ID signing and notarization. The separate [pairing key](../../apps/desktop/src-tauri/src/peers/vault.rs) lives in the user's login Keychain. macOS [controls which applications can read it](https://developer.apple.com/documentation/security/access-control-lists). A temporary build can trigger a prompt even when it uses the same bundle identifier.

On a test account, pair two machines with the first release build. Upgrade both to the same next version using the normal packages. Reopen Reverie and check that the devices reconnect without another Keychain prompt or pairing code. Different app versions refuse to connect by design. Use the [isolated identity](agent-automation.md#disposable-mac-pairing-trials) for development automation.

## Dev vs production channels

The app ships from one base config (`tauri.conf.json` = production,
`com.muselab.reverie`). To keep a `npm run dev` build from co-mingling its data,
icon, and Dock identity with a real install, the **dev channel** runs under a
separate bundle identifier.

- **Identity.** `scripts/tauri-channel.mjs dev` merges
  `apps/desktop/src-tauri/tauri.dev.conf.json` (`identifier`
  `com.muselab.reverie.dev`, `productName` "Reverie Dev", a badged icon set in
  `icons-dev/`) over the base config. macOS namespaces Application Support,
  Caches, and Preferences by identifier, so the dev build's database and
  diagnostics land in `~/Library/Application Support/com.muselab.reverie.dev/`
  and never touch the production folder. CLI-readable scratch and hook files
  live under `~/.reverie/` for production and `~/.reverie-dev/` for dev. The
  agent CLI homes
  (`~/.claude`, `~/.codex`, `~/.cortex`) are deliberately shared: those sessions
  belong to the CLIs, not to Reverie.

- **Mechanism.** The overlay is passed through the `TAURI_CONFIG` env var, a
  JSON string that `tauri-build` reads at compile time and merge-patches
  (RFC 7396) over the file config. This is the same merge the Tauri CLI's
  `--config` flag performs, but it works through our `cargo run` dev path
  without routing through the Tauri CLI. `tauri-build` emits
  `rerun-if-env-changed=TAURI_CONFIG`, so switching channels recompiles the
  embedded context; dev (debug profile) and prod (release profile) keep separate
  build artifacts, so they never thrash each other.

- **Production stays default.** `npm run build` and `npm run bundle` pass no
  overlay, so a local `npm run build` produces a genuine production app you can
  install and test. Use `npm run dev` for hot reload or `npm run bundle:dev` for an installable Dev build.

- **Runtime adornment.** A `cargo run` dev build is a bare binary with no app
  bundle, so the badged Dock icon is set at runtime (`set_macos_dock_icon` in
  `main.rs`) and the window title gets a " Dev" suffix. Both are gated on
  `commands::is_dev_channel` (identifier ends in `.dev`), as are the terminal
  renderer diagnostics. Both channels keep a bounded `webview-health.jsonl`
  lifecycle log in their Application Support folder. It contains native start,
  heartbeat recovery, and reload decisions only, with no terminal content.

- **Helpers.** `npm run dev:reset` wipes the dev data folder (only ever the
  `.dev` path) for a clean schema slate; `npm run icon:dev` regenerates the
  badged icon from the production master after it changes.

### Test two installed Dev builds

Run `npm run check` for the default build and `npm run test:device-link` for additional loopback tests. Use the same revision on both computers. Run `npm ci` and `npm run bundle:dev` on each. This builds optimized binaries with the Dev name, icon and workspace, bundled web assets and the normal content security policy. Dev ignores the production updater and shares the workspace used by `npm run dev`. Quit an existing Dev process before switching builds.

- On Mac, copy `apps/desktop/src-tauri/target/release/bundle/macos/Reverie Dev.app` to `/Applications/Reverie Dev.app`. The build signs the local bundle ad hoc and verifies its helpers.
- On Windows, run `Reverie Dev_<version>_x64-setup.exe` from `apps/desktop/src-tauri/target/release/bundle/nsis`. Keep the default install location under `%LOCALAPPDATA%\Reverie Dev`. The [manual Windows workflow](runtime/windows-release.md) can build the same package.

Launch Mac Dev from Finder. On macOS, `open` passes the calling shell's environment to the app. For an automated launch from an agent shell, use `env -i HOME="$HOME" USER="$USER" PATH=/usr/bin:/bin:/usr/sbin:/sbin /usr/bin/open -g "/Applications/Reverie Dev.app"`. New terminals drop the launcher's `NO_COLOR` setting unless the session explicitly sets it. Reattached agents keep their original environment. Check colors in a fresh session on the host and its viewers.

Open Reverie Dev on both computers. Use **Settings → Devices → Add a device**.

Choose **Show invitation** on one computer and **Use invitation** on the other. Keep the invitation private. Read the access description and confirm on each computer only if both six-digit numbers match. If one computer cannot accept a connection, check both saved lists before starting a new invitation from the other computer. Older SSH pairings do not transfer.

An unreleased Mac development build that requires the old four-helper archive will reject a three-helper update. Quit that build after saving work and replace its app bundle manually. The tagged 0.8.0 release predates the four-helper validation.

The [installed trial](runtime/device-links-evidence.md#wp5-installed-desktop-trial) used separate development credentials. A change of ad hoc signature [prevented unattended Mac Keychain access](runtime/device-links-evidence.md#mac-update-and-cleanup). Do not approve a test build's login Keychain prompt. Preserve the original app for recovery and use a consistent signing identity for release qualification.

Start a new session in a disposable project. Check that you can open it on the other computer, return to the owner and resume control. Avoid resuming a conversation already in use in production. The CLI homes are shared.

## Release flow

Releases are cut by pushing a version tag, which triggers
`.github/workflows/release.yml`.

1. Make sure `main` is green and `npm run check` passes.
2. **Update `CHANGELOG.md`**: move the `Unreleased` entries into a new
   `## [X.Y.Z]` section, summarizing changes from the commits since the previous
   tag (`git log <prev-tag>..HEAD`). Group by Conventional Commit type
   (Added/Changed/Fixed). Commit as `docs(release): changelog for vX.Y.Z`.
   In the same commit, update the website changelog, docs review and `reviewedFor` as described in [Updating the website for a release](../website/release-updates.md). The preflight checks them.
3. Run `npm run version:set -- X.Y.Z` to update the desktop, viewer and shared crates, including the npm lockfile and all three Cargo lockfiles. Run `npm run version:check`, `npm run check` and `npm run test:unit`. Commit the release changes and wait for CI on that commit. Check the [Android signing setup](mobile-apps.md#phase-8-distribution) if this release includes the viewer.
4. Tag the verified commit and push the tag.

   ```bash
   git tag vX.Y.Z
   git push origin vX.Y.Z
   ```

5. The [release workflow](../../.github/workflows/release.yml) builds the Mac app and Windows installer in parallel. The Mac job signs and notarizes the app and DMG and produces the signed updater archive. The Windows job builds the installer without signing secrets. The draft job signs the Windows update, assembles the shared manifest and uploads the packages before the manifest. It uses the matching changelog section for both the release body and updater notes.
6. Review the draft and both desktop entries in `latest.json` before publishing. If Android is enabled, verify the APK and checksum in the draft and test it with the same desktop version. Android installs use the APK directly. The updater resolves the latest published release. A draft stays invisible to installed clients. Publishing also triggers the [website workflow](../../.github/workflows/website.yml), which deploys runreverie.com from the release tag.

The macOS target is Apple Silicon only. A universal or Intel build would be a
later addition and would require building the Ghostty native library for both
architectures and lipo-ing the dylib.

## Auto-updates

The Rust desktop owns the Tauri v2 updater and the decision to preserve or stop sessions. The WebView requests actions and displays progress. It has no direct installer or restart capability.

### How it works

- The Tauri minisign public key in `tauri.conf.json` verifies updates on both platforms. CI holds the corresponding private key. Apple code signing and notarization apply separately to the Mac app.
- On macOS the updater downloads the signed `.app.tar.gz`. New installations use the DMG. Local packaging without the updater key disables generation of update artifacts.
- On Windows the same installer serves new installations and updates. The Windows runner leaves `createUpdaterArtifacts` off. The draft job names the installer `Reverie_<version>_x64_host<protocol>-setup.exe` before signing it with `tauri signer sign --app-version`. This binds the platform and host protocol to the signed file name. The updater verifies the package and the signed version before reading that name. A changed protocol requires stopping local hosts before installation.
- [release-feed.mjs](../../scripts/release-feed.mjs) produces one `latest.json` containing both download URLs and signatures. The app uses `plugins.updater.endpoints[0]`, which points to `releases/latest/download/latest.json`.
- The same script stages version-free copies of the installers, `Reverie_aarch64.dmg` and `Reverie_x64-setup.exe`. The website's download buttons link to `releases/latest/download/<name>`, so these names must stay fixed. They are copies: the feed and the Windows signature still refer to the versioned files.
- **Channel gating.** Updates run on the production channel only. The dev channel
  (`com.muselab.reverie.dev`) is a bare `cargo run` binary with no installable
  bundle; the frontend reads `updater_status` (which returns `enabled: false`
  when `is_dev_channel`) and never reaches out. The browser harness is disabled
  the same way (no Tauri runtime).

### Check the update payload

Before the DMG step, release CI verifies the app signature, stapled ticket and Apple Silicon support for the desktop, terminal library and three helpers. It extracts the updater archive, checks that copy and compares the files with the signed app. A failure leaves the release in draft. The [local rehearsal](runtime/updates-migration.md#rehearse-a-live-upgrade) checks a live replacement using temporary signatures.

### When an update takes effect

Reverie leaves the relaunch decision to the user. The desktop binary also runs in a private session host mode. Compatible hosts stay in memory while the new desktop starts.

- A delayed first check after boot, then every six hours, plus a manual **Check
  for updates** button in Settings → General (auto-check / auto-download
  toggles live there too; both default on, persisted to `localStorage`).
- A new version downloads silently in the background. When it is staged, a quiet
  informational toast appears and a persistent **Relaunch to update** affordance
  shows just above the Settings item in the rail (`UpdateNavRow`).
- **Relaunch to update** invokes `install_update_and_relaunch`. Rust freezes new launches, verifies live hosts and checks the protocol in the signed bundle. Compatible hosts keep running. If the update cannot preserve running agents, Reverie offers **Stop agents and update** or **Cancel**. Confirming stops local hosts, verifies their exit, installs the staged update and reopens Reverie. Cancel leaves the download staged and agents running.
- **Quit** asks about busy work, stops local hosts and verifies cleanup before installing a staged package. It stays closed.

The updater requires a signed version. When signing a test archive manually, supply `--app-version` matching the bundle and feed. The signed archive must include the three helper executables and Ghostty. Keep `ReverieSessionHostProtocol` in Info.plist aligned with the host, frame and helper contracts. See [update compatibility](runtime/updates-migration.md) and [packaged trial results](runtime/implementation.md#evidence-from-packaged-macos-builds).

[updates.rs](../../apps/desktop/src-tauri/src/updates.rs) owns the verified download and install. [lifecycle.rs](../../apps/desktop/src-tauri/src/lifecycle.rs) coordinates Quit. The frontend uses `services/updateApi.ts`, `hooks/useAutoUpdate.ts` and `store/updateStore.ts` to drive the navigation and Settings controls.

### One-time setup (key custody)

Done once, by whoever owns the release key:

1. Generate the Reverie-specific keypair (this is **app-specific**, never shared
   with another app):

   ```bash
   npx tauri signer generate -w ~/.tauri/reverie-updater.key
   ```

   Choose a password when prompted and store it in the password manager next to
   the key. Keep the private key file out of the repo.
2. Paste the printed **public** key into `tauri.conf.json` →
   `plugins.updater.pubkey` (replacing `REPLACE_WITH_TAURI_SIGNER_PUBLIC_KEY`).
3. Add two repo secrets under Settings → Secrets and variables → Actions:
   - `TAURI_SIGNING_PRIVATE_KEY`: the contents of `~/.tauri/reverie-updater.key`.
   - `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`: the password from step 1.
4. Confirm `plugins.updater.endpoints[0]` points at the real release repo slug.
   The release workflow enforces these two updater secrets before it builds.

Losing the private key means installed apps will reject every future update
(their embedded public key no longer matches), so it needs the same custody care
as the Apple certificate. Rotating it requires shipping a build with the new
public key *before* the old installs can accept anything signed by the new key.

## Status checklist

- [x] `build.rs` bakes `@executable_path/../Frameworks` rpath (macOS).
- [x] Dylib staged to a stable path for bundling.
- [x] `bundle.active = true` with icons and `macOS.frameworks` wired.
- [x] App launches from a clean environment with no `DYLD_*` set.
- [x] `DYLD_LIBRARY_PATH` removed from `npm run` scripts.
- [x] macOS `.app` + `.dmg` produced locally via `npm run bundle`.
- [x] Release workflow fails fast unless Apple signing/notarization secrets are present.
- [x] Rust updater, signed artifacts, desktop controls and install on quit are wired.
- [x] Updater minisign public key pasted into `tauri.conf.json`.
- [x] Release workflow fails fast unless `TAURI_SIGNING_PRIVATE_KEY` + `_PASSWORD` are present.
- [x] `plugins.updater.endpoints[0]` points at the real release repo slug.
- [x] `terminal-debug-bridge` is an example, not a production bundle binary.
- [ ] (Later, optional) upstream `libghostty-vt-sys` static-link option evaluated.
