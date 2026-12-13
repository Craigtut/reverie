#!/bin/bash
# Build two disposable, locally signed app versions. Nothing is published.
set -euo pipefail
umask 077
# Tauri rejects a test executable reached through a symlink such as /tmp.
cd -P "$(dirname "$0")/.."
[[ $(uname -s) == Darwin && $(uname -m) == arm64 ]] || {
  echo "Use an Apple Silicon Mac." >&2
  exit 1
}
unset APPLE_SIGNING_IDENTITY APPLE_CERTIFICATE APPLE_CERTIFICATE_PASSWORD APPLE_ID \
  APPLE_PASSWORD APPLE_TEAM_ID APPLE_API_KEY APPLE_API_ISSUER APPLE_API_KEY_PATH \
  TAURI_SIGNING_PRIVATE_KEY TAURI_SIGNING_PRIVATE_KEY_PATH TAURI_SIGNING_PRIVATE_KEY_PASSWORD \
  TAURI_CONFIG CARGO_TARGET_DIR
trial=$(mktemp -d /tmp/reverie-update.XXXXXXXX)
trap 'rm -rf -- "$trial"' EXIT
cli="$PWD/node_modules/@tauri-apps/cli/tauri.js"
zig="$PWD/scripts/run-with-zig.mjs"
desktop="$PWD/apps/desktop/src-tauri"
product="Reverie Update Trial"
export REVERIE_UPDATE_TRIAL="$trial"
npm run build:web
npm run stage:bridge -- --profile debug
node "$cli" signer generate --ci -p '' -w "$trial/key" >/dev/null
for version in 0.0.1 0.0.2; do
  cat > "$trial/config.json" <<CONFIG
{
  "productName": "$product",
  "identifier": "com.muselab.reverie.update-trial.dev",
  "version": "$version",
  "build": { "beforeBuildCommand": "" },
  "bundle": { "createUpdaterArtifacts": false }
}
CONFIG
  (cd "$desktop" && node "$zig" node "$cli" build --ci --debug --bundles app \
    --no-sign --config "$trial/config.json")
  mkdir "$trial/$version"
  app="$trial/$version/$product.app"
  cp -cR "$desktop/target/debug/bundle/macos/$product.app" "$app"
  /usr/bin/codesign --force --deep --sign - "$app"
  scripts/verify-macos-bundle.sh "$app"
done
archive="$trial/next.app.tar.gz"
COPYFILE_DISABLE=1 /usr/bin/tar -czf "$archive" -C "$trial/0.0.2" "$product.app"
node "$cli" signer sign -f "$trial/key" -p '' --app-version 0.0.2 "$archive" >/dev/null
node "$zig" cargo test --locked --manifest-path "$desktop/Cargo.toml" \
  --features update-rehearsal --test session_host macos::signed_replacement -- --exact --ignored | tee "$trial/result"
grep -Fq 'test result: ok. 1 passed;' "$trial/result"
