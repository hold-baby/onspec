#!/usr/bin/env bash
# release.yml 的 sign 任务：给 target/<目标>/release/ 里编好的两个应用签上发布证书，打成 DMG。
# 结果都在 dist/release/：两个 DMG（文件名不带版本号，下载链接是 releases/latest/download/<文件名>）、
# 没去掉函数名的程序（还原崩溃日志用，见 docs/manual.zh-CN.md「数据与日志」）。
set -euo pipefail
cd "$(dirname "$0")/.."
source bundle/release-signing.sh

# DMG 超过这个大小（字节）就不发：多半是依赖带进了用不到的东西
MAX_DMG=5000000
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
OUT=dist/release
rm -rf "$OUT"
mkdir -p "$OUT" dist/symbols

for target in aarch64-apple-darwin x86_64-apple-darwin; do
  app="target/$target/release/Onspec.app"
  codesign --force --options runtime --identifier io.github.hold-baby.onspec --keychain "$SIGN_KEYCHAIN" --sign "$SIGN_CERT" "$app"
  check_release_signature "$app"
  packed=$(plutil -extract CFBundleShortVersionString raw -o - "$app/Contents/Info.plist")
  if [ "$packed" != "$VERSION" ]; then
    echo "${app} 是 ${packed}，不是 ${VERSION}" >&2
    exit 1
  fi
  cp "target/$target/release/onspec" "dist/symbols/${target%%-*}"
done

PACK_ONLY=1 bundle/make-dmg.sh
for chip in apple-silicon intel; do
  dmg="$OUT/Onspec-${chip}.dmg"
  cp "dist/Onspec-${VERSION}-${chip}.dmg" "$dmg"
  size=$(stat -f %z "$dmg")
  if [ "$size" -gt "$MAX_DMG" ]; then
    echo "${dmg} 有 ${size} 字节，超过 ${MAX_DMG}" >&2
    exit 1
  fi
done
tar -czf "$OUT/Onspec-symbols.tar.gz" -C dist/symbols aarch64 x86_64
ls -l "$OUT"
