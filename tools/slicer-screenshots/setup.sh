#!/bin/sh
# The slicers and a virtual display for screenshots (#42), on a reaper
# Ubuntu 26.04 guest, as root: see README.md. Into /root/shots.
set -e
export DEBIAN_FRONTEND=noninteractive
apt-get update -q >/dev/null
apt-get install -y -q prusa-slicer=2.9.4+dfsg-4 xvfb xauth xdotool imagemagick openbox x11-utils \
	fonts-dejavu locales libopengl0 libegl1 libgl1 libglu1-mesa libwebkit2gtk-4.1-0 \
	libgstreamer-plugins-base1.0-0 >/dev/null
# PrusaSlicer refuses to start in English without it.
sed -i "s/^# en_US.UTF-8/en_US.UTF-8/" /etc/locale.gen
locale-gen >/dev/null
mkdir -p /root/shots && cd /root/shots
if ! echo "d13eb0a9cd618ed080ab6b82c64c0a60c4501aac91e88d5ac2c3b526fb141a7c  orca.AppImage" | sha256sum -c --quiet 2>/dev/null; then
	curl -sSfLo orca.AppImage https://github.com/SoftFever/OrcaSlicer/releases/download/v2.5.0/OrcaSlicer_Linux_AppImage_Ubuntu2404_V2.5.0.AppImage
	echo "d13eb0a9cd618ed080ab6b82c64c0a60c4501aac91e88d5ac2c3b526fb141a7c  orca.AppImage" | sha256sum -c --quiet
fi
chmod +x orca.AppImage
[ -d orca ] || (mkdir orca && cd orca && ../orca.AppImage --appimage-extract >/dev/null)
prusa-slicer --help | head -1
ls orca/squashfs-root/AppRun
