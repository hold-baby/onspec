#!/usr/bin/env bash
# 重新生成 bundle/AppIcon.icns：画 1024 源图 → sips 缩出各尺寸 → iconutil 打包。改了 make-icon.swift 后跑一次（make icon）。
set -euo pipefail
cd "$(dirname "$0")/../.."

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
swift bundle/icon/make-icon.swift "$TMP/icon_1024.png"
SET="$TMP/AppIcon.iconset"
mkdir "$SET"
for s in 16 32 128 256 512; do
  sips -z $s $s "$TMP/icon_1024.png" --out "$SET/icon_${s}x${s}.png" >/dev/null
  d=$((s * 2))
  sips -z $d $d "$TMP/icon_1024.png" --out "$SET/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$SET" -o bundle/AppIcon.icns
cp "$TMP/icon_1024.png" bundle/icon/AppIcon-1024.png
echo "==> bundle/AppIcon.icns"
