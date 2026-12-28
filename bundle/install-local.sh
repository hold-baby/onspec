#!/usr/bin/env bash
# 从源码安装 / 升级（make install）：打包 → 退出正在运行的 Onspec → 覆盖装到 /Applications → 重新打开。
# 装发布版用官网的 website/install.sh。装到别处：ONSPEC_INSTALL_DIR=~/Applications make install
set -euo pipefail
cd "$(dirname "$0")/.."

DIR="${ONSPEC_INSTALL_DIR:-/Applications}"
DEST="$DIR/Onspec.app"

# 先打包再退出正在用的版本：打包要一两分钟，这段时间它照常可用
bundle/make-app.sh

# 收到 SIGTERM 会走正常退出：停掉屏幕采集流、落盘（强杀会在系统录屏服务里留下没人要的流）
if pgrep -x Onspec >/dev/null; then
  echo "==> 退出正在运行的 Onspec"
  pkill -TERM -x Onspec || true
  for _ in $(seq 1 20); do
    pgrep -x Onspec >/dev/null || break
    sleep 0.25
  done
  if pgrep -x Onspec >/dev/null; then
    echo "Onspec 没有退出，请先手动退出（⌃⌥Q）再重试" >&2
    exit 1
  fi
fi

mkdir -p "$DIR"
rm -rf "$DEST"
ditto target/release/Onspec.app "$DEST"
echo "==> 已安装到 $DEST"
open "$DEST"
