#!/bin/bash
# Use the same payload checks for the disposable upgrade and the release.
set -euo pipefail
app=${1:?Pass the path to the bundled app}
contents="$app/Contents"
/usr/bin/codesign --verify --deep --strict "$app"
if [[ -e "$contents/MacOS/reverie-peer" ]]; then
  echo "Unexpected legacy relay in the application bundle" >&2
  exit 1
fi
for name in reverie-desktop reverie-bridge reverie-bridge-preturn-hook reverie-codex-hook; do
  binary="$contents/MacOS/$name"
  if [[ ! -f "$binary" || ! -x "$binary" ]]; then
    echo "Missing executable $name" >&2
    exit 1
  fi
  /usr/bin/lipo "$binary" -verify_arch arm64
done
/usr/bin/lipo "$contents/Frameworks/libghostty-vt.dylib" -verify_arch arm64
