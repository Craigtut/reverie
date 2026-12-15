#!/usr/bin/env bash
# Validate the release APK in CI. Only the draft job requests signing.
set -euo pipefail
apk=${1:?expected a release APK}
tools="${ANDROID_HOME:?}/build-tools/36.0.0"
version=$(node -p 'require("./package.json").version')
code=$(node -p 'const [major, minor, patch] = require("./package.json").version.split(".").map(Number); major * 1000000 + minor * 1000 + patch')
badging=$("$tools/aapt" dump badging "$apk")
expected="package: name='com.muselab.reverie.mobile' versionCode='$code' versionName='$version'"
if [[ "$badging" != "$expected"* || "$badging" == *application-debuggable* ]]; then
  echo "Expected a non-debuggable $expected" >&2
  exit 1
fi
grep -Fx "native-code: 'arm64-v8a'" <<< "$badging"
unzip -Z1 "$apk" | grep -Fx 'lib/arm64-v8a/libreverie_mobile_lib.so'
"$tools/zipalign" -c -P 16 4 "$apk"

if [[ $# == 1 ]]; then exit 0; fi
[[ $# == 3 && "$2" == '--sign' ]] || exit 2
: "${ANDROID_KEYSTORE_BASE64:?}" "${ANDROID_KEYSTORE_PASSWORD:?}" "${ANDROID_KEY_ALIAS:?}" "${ANDROID_KEY_PASSWORD:?}"
umask 077
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
printf '%s' "$ANDROID_KEYSTORE_BASE64" | base64 --decode > "$dir/release.jks"
unset ANDROID_KEYSTORE_BASE64
name="Reverie_${version}_arm64.apk"
"$tools/apksigner" sign --ks "$dir/release.jks" --ks-key-alias "$ANDROID_KEY_ALIAS" \
  --ks-pass env:ANDROID_KEYSTORE_PASSWORD --key-pass env:ANDROID_KEY_PASSWORD \
  --v4-signing-enabled false --out "$dir/$name" "$apk"
"$tools/apksigner" verify --verbose "$dir/$name"
mv "$dir/$name" "$3/$name"
(cd "$3" && shasum -a 256 "$name" > "$name.sha256")
