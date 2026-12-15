#!/bin/sh
# dev-sign-run.sh: cargo's runner for the dev channel on macOS.
#
# macOS ties a Keychain item to the code signature of the app that made it. A
# plain debug build is ad-hoc signed, so every rebuild looks like a new app and
# the device key prompts again on each read. Signing the desktop binary with
# this Mac's Apple Development identity and a fixed identifier keeps one
# designated requirement across rebuilds: allow it once and it stays allowed.
# Without such an identity the build runs unsigned, as before.
#
#   REVERIE_DEV_SIGNING_IDENTITY  pick an identity; "-" turns signing off.
binary=$1
if [ "$(basename "$binary")" = reverie-desktop ] && [ "${REVERIE_DEV_SIGNING_IDENTITY:-}" != - ]; then
  identity=${REVERIE_DEV_SIGNING_IDENTITY:-$(security find-identity -v -p codesigning 2>/dev/null |
    sed -n 's/^ *[0-9][0-9]*) \([0-9A-F]\{40\}\) "Apple Development: .*/\1/p' | head -n 1)}
  if [ -n "$identity" ]; then
    codesign --force --sign "$identity" --identifier com.muselab.reverie.dev "$binary" >/dev/null 2>&1 ||
      echo "dev-sign-run: signing failed; the Keychain may prompt on each rebuild" >&2
  fi
fi
exec "$@"
