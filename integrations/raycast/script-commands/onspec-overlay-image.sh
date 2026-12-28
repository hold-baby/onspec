#!/bin/bash

# Required parameters:
# @raycast.schemaVersion 1
# @raycast.title Overlay Image
# @raycast.mode silent

# Optional parameters:
# @raycast.icon images/onspec.png
# @raycast.packageName Onspec
# @raycast.argument1 { "type": "text", "placeholder": "/path/to/design.png" }

# Documentation:
# @raycast.description Overlay a PNG or JPEG file on the screen as a design mockup.
# @raycast.author hold-baby
# @raycast.authorURL https://github.com/hold-baby/onspec

# 按字节编码，除 RFC 3986 非保留字符和 / 以外全部转成 %XX（中文按 UTF-8）。
# & 255：macOS 自带的 bash 3.2 把高位字节当成负数。
urlencode() {
  local LC_ALL=C
  local s="$1" out="" c i
  for ((i = 0; i < ${#s}; i++)); do
    c="${s:i:1}"
    case "$c" in
      [A-Za-z0-9._~/-]) out+="$c" ;;
      *) out+=$(printf '%%%02X' $(($(printf '%d' "'$c") & 255))) ;;
    esac
  done
  printf '%s' "$out"
}

# 先看常见安装位置，再问 Spotlight（索引关掉时 mdfind 什么都查不到）
if [[ ! -d /Applications/Onspec.app && ! -d "$HOME/Applications/Onspec.app" ]] \
  && [[ -z "$(mdfind "kMDItemCFBundleIdentifier == 'io.github.hold-baby.onspec'" 2>/dev/null)" ]]; then
  echo "Onspec is not installed. Download it from https://hold-baby.github.io/onspec/download.html"
  exit 1
fi

path="$1"
if [[ "$path" == \~/* ]]; then
  path="$HOME/${path:2}"
fi
if [[ "$path" != /* ]]; then
  echo "Use an absolute path, like /Users/you/design.png"
  exit 1
fi
if [[ ! -f "$path" ]]; then
  echo "File not found: $path"
  exit 1
fi
shopt -s nocasematch
case "$path" in
  *.png | *.jpg | *.jpeg) ;;
  *)
    echo "Onspec can only overlay PNG or JPEG images"
    exit 1
    ;;
esac

open -g "onspec://overlay?path=$(urlencode "$path")"
