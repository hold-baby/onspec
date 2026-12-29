#!/usr/bin/env bash
# 把 release 二进制包成 target/release/Onspec.app。
#
# 为什么要 .app：屏幕录制授权挂在「负责进程」上。`cargo run` 出来的裸二进制继承的是终端的授权，
# 换个终端就没了；.app 有固定的 bundle id，授权一次后跟着应用走。
# LSUIElement：不进 Dock、不进 ⌘Tab。
#
# 签名（都开 hardened runtime，本机构建和对外发布的运行环境一致）：
# - 设了 DEVELOPER_ID（「Developer ID Application: 名字 (TEAMID)」）：用它签，带时间戳。
# - 设了 SIGN_CERT（证书名或指纹）：用这张签，没有就失败；SIGN_KEYCHAIN 指定它在哪个钥匙串里。对外发布用它（release-signing.sh）。
# - 钥匙串里有 `make cert` 建的本机证书：用它签，系统按「bundle id + 证书」认应用，升级保留授权。
# - 都没有：ad-hoc 签名（每次构建都不一样，系统可能要求重新授权屏幕录制）。
# 默认只编本机芯片。TARGETS="aarch64-apple-darwin x86_64-apple-darwin"：每个目标各出一个 target/<目标>/release/Onspec.app
# （make-dmg.sh 用）。不用 lipo 合成 universal：那样每个人都要多下另一种芯片的那一份。
# 许可：项目自己的 LICENSE、NOTICE 复制进 Contents/Resources/；bundle/third-party-licenses.py 生成
# Contents/Resources/THIRD-PARTY-LICENSES.txt（都在签名前写入，一起封进签名）；
# 有依赖的许可不满足分发条件时脚本失败，构建跟着失败。
# ONSPEC_VERSION=0.1.3.1：打测试版时换个版本号，不用改 Cargo.toml。
# ONSPEC_APPCAST_URL=https://…/appcast.json：编进更新检查地址；不设就不检查更新（见 src/platform/update.rs）。
set -euo pipefail
cd "$(dirname "$0")/.."

CERT="${SIGN_CERT:-Onspec Local Code Signing}"
IDENTITIES=$(security find-identity -p codesigning ${SIGN_KEYCHAIN:+"$SIGN_KEYCHAIN"})
if ! grep -qF -e "\"$CERT\"" -e " $CERT " <<<"$IDENTITIES"; then
  if [ -n "${SIGN_CERT:-}" ]; then
    echo "钥匙串里没有证书「${SIGN_CERT}」" >&2
    exit 1
  fi
  CERT=""
fi
BUNDLE_ID=io.github.hold-baby.onspec
VERSION="${ONSPEC_VERSION:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)}"
# 构建号用提交数，只增不减；带上提交号，工作区有未提交改动时标 dirty，装上后在日志和帮助里能认出是哪一版
BUILD=$(git rev-list --count HEAD)
COMMIT=$(git rev-parse --short HEAD)
if [ -n "$(git status --porcelain --untracked-files=no)" ]; then
  COMMIT="$COMMIT-dirty"
fi

# 依赖源码和本仓库的绝对路径会原样编进二进制（panic 位置里的文件名），里面有打包这台机器的用户名：
# 换成不带用户名的前缀。用 CARGO_ENCODED_RUSTFLAGS（\x1f 分隔）：路径里有空格也不会被拆开。
CARGO_DIR="${CARGO_HOME:-$HOME/.cargo}"
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=${CARGO_DIR}=/cargo"$'\x1f'"--remap-path-prefix=${PWD}=/onspec"
# 最低系统和 Info.plist 的 LSMinimumSystemVersion 一致。不设时 x86_64 默认按 10.12 链接：ColorSync 在 10.12 及更早
# 冒充 ApplicationServices（tbd 里的 `$ld$install_name$os10.12$`），之后 Carbon 那条路上的 `UCKeyTranslate`
# （NSH 全局快捷键用）就链接不到了。
export MACOSX_DEPLOYMENT_TARGET=14.0

# 把 $1/onspec 包成 $1/Onspec.app 并签名
package() {
  local dir="$1" app="$1/Onspec.app" signed
  rm -rf "$app"
  mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
  cp "$dir/onspec" "$app/Contents/MacOS/Onspec"
  # 去掉函数名，安装包小一成。崩溃日志里的调用栈因此只有偏移（见 src/main.rs 的 call_stack），
  # 要用没去掉的那份还原，也就是 $dir/onspec；下次构建会盖掉它，发布的版本由 release.sh 另存
  strip "$app/Contents/MacOS/Onspec"
  cp bundle/AppIcon.icns "$app/Contents/Resources/AppIcon.icns"
  cp LICENSE NOTICE "$app/Contents/Resources/"
  python3 bundle/third-party-licenses.py "$app/Contents/Resources/THIRD-PARTY-LICENSES.txt"
  sed -e "s/__VERSION__/${VERSION}/g" -e "s/__BUILD__/${BUILD}/g" -e "s/__BUNDLE_ID__/${BUNDLE_ID}/g" \
    bundle/Info.plist > "$app/Contents/Info.plist"
  plutil -lint "$app/Contents/Info.plist" >/dev/null

  local sign=(codesign --force --options runtime --identifier "$BUNDLE_ID")
  if [ -n "${DEVELOPER_ID:-}" ]; then
    "${sign[@]}" --timestamp --sign "$DEVELOPER_ID" "$app"
    signed="Developer ID「${DEVELOPER_ID}」"
  elif [ -n "$CERT" ]; then
    "${sign[@]}" ${SIGN_KEYCHAIN:+--keychain "$SIGN_KEYCHAIN"} --sign "$CERT" "$app"
    signed="证书「${CERT}」"
  else
    "${sign[@]}" --sign - "$app"
    signed="ad-hoc（升级后可能要重新授权屏幕录制；运行 make cert 建证书可避免）"
  fi
  codesign --verify --strict "$app"
  echo "==> ${app}（v${VERSION} build ${BUILD}，${COMMIT}，$(lipo -archs "$app/Contents/MacOS/Onspec")，签名：${signed}）"
}

export ONSPEC_BUILD="$VERSION ($COMMIT)"
if [ -n "${TARGETS:-}" ]; then
  # 一次编全部目标：最慢的一步（整个程序的链接期优化）是单线程的，这样几份同时做
  FLAGS=()
  for target in $TARGETS; do FLAGS+=(--target "$target"); done
  cargo build --release "${FLAGS[@]}"
  for target in $TARGETS; do package "target/$target/release"; done
else
  cargo build --release
  package target/release
fi
