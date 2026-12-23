#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 gustavohpinheiro
#
# Copies the Homebrew libmpv and every library it needs into the given folder, with load paths
# relative to each other. Run once per architecture (needs `brew install mpv dylibbundler`).
set -euo pipefail
out="$1"
mkdir -p "$out"
cp "$(brew --prefix mpv)/lib/libmpv.2.dylib" "$out/"
chmod u+w "$out/libmpv.2.dylib"
dylibbundler -of -b -x "$out/libmpv.2.dylib" -d "$out" -p @loader_path/
install_name_tool -id @rpath/libmpv.2.dylib "$out/libmpv.2.dylib"
brew list --versions mpv ffmpeg >"$out/VERSIONS.txt"
