#!/usr/bin/env bash
# 出安装包，每种芯片一个：dist/Onspec-<版本>-apple-silicon.dmg、dist/Onspec-<版本>-intel.dmg
# （里面是 Onspec.app 和指向「应用程序」的快捷方式）。
# 先跑 make-app.sh 打好两种芯片的应用（同样认 DEVELOPER_ID）；设了 DEVELOPER_ID 时 DMG 也签名。
# PACK_ONLY=1：应用已经在 target/<目标>/release/ 里了，只打包（sign-release.sh 用）。
# 对外下载的 DMG 只由 GitHub 上的 release.yml 上传到 GitHub Releases：本机打的包没编进更新检查地址，不要拿去发。
set -euo pipefail
cd "$(dirname "$0")/.."

if [ -z "${PACK_ONLY:-}" ]; then
  TARGETS="aarch64-apple-darwin x86_64-apple-darwin" bundle/make-app.sh
fi
VERSION="${ONSPEC_VERSION:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)}"

WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
mkdir -p dist

# $1 编译目标，$2 文件名里的芯片名
pack() {
  local app="target/$1/release/Onspec.app" out="dist/Onspec-${VERSION}-$2.dmg" stage="$WORK/$2"
  mkdir "$stage"
  ditto "$app" "$stage/Onspec.app"
  ln -s /Applications "$stage/Applications"

  rm -f "$out"
  # ULMO：LZMA 压缩，比 UDZO（zlib）小四分之一以上；macOS 10.15 起能打开，应用自己要求 14。
  # 分两步：直接 create 成压缩格式时，hdiutil 会在文件里留 1MB 左右的空洞，convert 不会
  hdiutil create -volname "Onspec ${VERSION}" -srcfolder "$stage" -fs HFS+ -format UDRO "$WORK/$2.dmg" >/dev/null
  hdiutil convert "$WORK/$2.dmg" -format ULMO -o "$out" >/dev/null
  if [ -n "${DEVELOPER_ID:-}" ]; then
    codesign --force --timestamp --sign "$DEVELOPER_ID" "$out"
  fi
  hdiutil verify "$out" >/dev/null
  echo "==> ${out}（$(du -h "$out" | cut -f1)，$(lipo -archs "$app/Contents/MacOS/Onspec")）"
}
pack aarch64-apple-darwin apple-silicon
pack x86_64-apple-darwin intel
