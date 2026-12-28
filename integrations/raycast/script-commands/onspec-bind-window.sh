#!/bin/bash
# 由 integrations/raycast/generate.py 按 commands.json 生成，改那边再重跑。

# Required parameters:
# @raycast.schemaVersion 1
# @raycast.title Attach Guides to Window
# @raycast.mode silent

# Optional parameters:
# @raycast.icon images/onspec.png
# @raycast.packageName Onspec

# Documentation:
# @raycast.description Attach guides to the window under the cursor so they follow it; run again to detach.
# @raycast.author hold-baby
# @raycast.authorURL https://github.com/hold-baby/onspec

# 先看常见安装位置，再问 Spotlight（索引关掉时 mdfind 什么都查不到）
if [[ ! -d /Applications/Onspec.app && ! -d "$HOME/Applications/Onspec.app" ]] \
  && [[ -z "$(mdfind "kMDItemCFBundleIdentifier == 'io.github.hold-baby.onspec'" 2>/dev/null)" ]]; then
  echo "Onspec is not installed. Download it from https://hold-baby.github.io/onspec/download.html"
  exit 1
fi

open -g "onspec://bind-window"
