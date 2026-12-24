#!/bin/sh
#
# Packages Kisa for the system this runs on, as rune.toml says, into target/bundle. Options go to
# `rune bundle`. On Windows, run it with the shell that Git brings.
#
# To sign it on macOS, set APPLE_SIGN_IDENTITY. To notarize it, add --notarize and set
# APPLE_NOTARY_PROFILE, a profile made with `xcrun notarytool store-credentials`.
#
# On Linux it needs `appimagetool`, in the PATH or named by APPIMAGETOOL.

set -eu

cd "$(dirname -- "$0")/.."

# The packager looks for what Cargo built in `target` only.
unset CARGO_TARGET_DIR

# The packager is of the same revision as the Rune the app is built with.
REVISION=$(sed -n 's/^rune = .*rev = "\([0-9a-f]*\)".*/\1/p' Cargo.toml)
PACKAGER="target/rune-cli/$REVISION"

if [ ! -x "$PACKAGER/bin/rune" ]; then
  cargo install --locked --git https://github.com/anomalyco/rune --rev "$REVISION" rune-cli --root "$PACKAGER"
fi

bun scripts/licences.ts

case "$(uname -s)" in
Darwin)
  # Delete after 0.3.1: see the README.
  export PATH="$PWD/packaging/electron:$PATH"
  ;;
Linux)
  # Elsewhere line numbers stay outside the program. Here they would make it five times as large.
  export CARGO_PROFILE_RELEASE_STRIP=debuginfo
  # Another program draws the messages, with the system's WebKitGTK.
  cargo build --release --locked -p kisa-message-view
  set -- --format appimage --icon packaging/icon.png --category "Office;Email;" \
    --resource "target/release/kisa-message-view:kisa-message-view" "$@"
  ;;
*)
  set -- --format win-setup,win-zip --icon packaging/icon.ico "$@"
  ;;
esac

"$PACKAGER/bin/rune" bundle "$@"
