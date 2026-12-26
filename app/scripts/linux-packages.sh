#!/bin/sh
#
# Installs what building Kisa needs on Ubuntu 22.04 or later, and on Debian 12 or later, and what its
# checks of message display use.

set -eu

packages="
  build-essential cmake pkg-config
  libasound2-dev libdbus-1-dev libfontconfig-dev libwayland-dev libwebkit2gtk-4.1-dev
  libx11-dev libxkbcommon-dev libxkbcommon-x11-dev
  bubblewrap fonts-dejavu mesa-vulkan-drivers xclip xdg-dbus-proxy xdotool xvfb
"
# Where CI keeps what was downloaded, for the next run on the same system.
folder="${KISA_PACKAGE_FOLDER:-}"

install() {
  # shellcheck disable=SC2086 # The names are words of their own.
  sudo apt-get install --yes --no-install-recommends "$@"
}

if [ -n "$folder" ] && ls "$folder"/*.deb > /dev/null 2>&1; then
  if install "$folder"/*.deb; then
    exit 0
  fi

  echo "The packages kept do not fit this system. Downloading them." >&2
fi

sudo apt-get update

if [ -n "$folder" ]; then
  mkdir -p "$folder/partial"
  install --download-only -o Dir::Cache::archives="$folder" $packages
  sudo rm -rf "$folder/partial" "$folder/lock"
  sudo chown -R "$(id -u)" "$folder"
  install "$folder"/*.deb
else
  install $packages
fi
