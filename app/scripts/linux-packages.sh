#!/bin/sh
#
# Installs what building Kisa needs on Ubuntu 22.04 or later, and on Debian 12 or later, and what its
# checks of message display use.

set -eu

sudo apt-get update
sudo apt-get install --yes --no-install-recommends \
  build-essential cmake pkg-config \
  libasound2-dev libdbus-1-dev libfontconfig-dev libwayland-dev libwebkit2gtk-4.1-dev \
  libx11-dev libxkbcommon-dev libxkbcommon-x11-dev \
  bubblewrap fonts-dejavu mesa-vulkan-drivers xclip xdg-dbus-proxy xdotool xvfb
