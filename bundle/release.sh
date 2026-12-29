#!/usr/bin/env bash
# 对外发布（开源版，发到 GitHub Releases）：
#   检查 → lint / 测试 / 文案 / 官网链接 → 构建（编进更新检查地址）→ 每种芯片打一个 DMG
#   → 把版本号和安装包的 SHA-256 写进 website/appcast.json 并提交 → 打 tag v<版本> 并推送
#   → gh release create 上传 Onspec-apple-silicon.dmg 和 Onspec-intel.dmg，说明取自 website/changelog.html 里这一版的条目
#   → 推送提交（GitHub Pages 随之更新 appcast，老用户收到更新）。
#
# 发布前先做好并提交：Cargo.toml 升版本号；website/changelog.html 和 website/zh/changelog.html 写好这一版
# （锚点 id="v0-1-0" 这种，日期改成发布当天）；website/appcast.json 的 notes 改成这一版的说明。脚本只改 appcast.json 的 version 和 sha256。
#
# 签名：没有 Developer ID，用自签名的发布证书签（hardened runtime 照开），也不公证。用 website/install.sh 安装的不受影响
# （curl 下载的文件没有隔离标记）；自己下载 DMG 安装的，第一次打开时 macOS 会拦：macOS 15 要到 系统设置 ▸ 隐私与安全性 ▸ 仍要打开；macOS 14 在「应用程序」里右键 Onspec ▸ 打开。
# 每一版都用同一张证书（bundle/make-release-cert.sh 建的），系统按它认应用，升级后屏幕录制授权才能保留。0.1.3 及更早是 ad-hoc 签名，
# 从那些版本升上来要重新授权一次。
#
# 需要：工作区干净；这台 Mac 上有发布证书的私钥；装好 gh 并已登录（gh auth login），origin 指向 GitHub 上的仓库。
# ONSPEC_APPCAST_URL：更新检查地址，默认 https://hold-baby.github.io/onspec/appcast.json，编进 app 以后改不了。
#
# 开工前拦下的情况（都是发出去以后没法补救的）：工作区有没提交的改动、这个版本号已经打在别的提交上、
# changelog 里没有这个版本、appcast.json 的下载页和更新地址不在同一个 https 主机（app 会拒收）、gh 不能用、lint / 测试没过。
set -euo pipefail
cd "$(dirname "$0")/.."

FEED="${ONSPEC_APPCAST_URL:-https://hold-baby.github.io/onspec/appcast.json}"
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
TAG="v${VERSION}"
APPCAST=website/appcast.json
CHANGELOG=website/changelog.html

# 正式包要能对上一个提交：没提交的改动（包括还没加进 git 的新文件）不能进包
if [ -n "$(git status --porcelain)" ]; then
  echo "工作区有没提交的改动，先提交再发布：" >&2
  git status --short >&2
  exit 1
fi
# 同一个版本号只发一次：更新检查按版本号比较，重复的版本号老用户收不到提示
if git rev-parse -q --verify "refs/tags/${TAG}" >/dev/null &&
  [ "$(git rev-parse "refs/tags/${TAG}^{commit}")" != "$(git rev-parse HEAD)" ]; then
  echo "${TAG} 已经打过 tag，而且不是当前提交：先在 Cargo.toml 里升版本号" >&2
  exit 1
fi
anchor="id=\"v${VERSION//./-}\""
for page in "$CHANGELOG" website/zh/changelog.html; do
  if ! grep -qF "$anchor" "$page"; then
    echo "${page} 里没有 ${VERSION} 这一版（找不到 ${anchor}）：先写更新记录" >&2
    exit 1
  fi
done
if ! command -v gh >/dev/null; then
  echo "没有 gh：brew install gh，再 gh auth login" >&2
  exit 1
fi
if ! gh auth status >/dev/null 2>&1; then
  echo "gh 还没登录：先 gh auth login" >&2
  exit 1
fi
# app 只认和更新地址同一个主机、https 的下载页（src/platform/update.rs），对不上时用户永远看不到更新提示
python3 - "$APPCAST" "$FEED" <<'PY'
import json, sys
from urllib.parse import urlsplit

path, feed = sys.argv[1], urlsplit(sys.argv[2])
page = urlsplit(json.load(open(path, encoding="utf-8")).get("url", ""))
if feed.scheme != "https" or not feed.hostname:
    sys.exit(f"更新地址要是 https 地址：{sys.argv[2]}")
if page.scheme != "https" or page.hostname != feed.hostname:
    sys.exit(f"{path} 的 url（{page.geturl()}）和更新地址不在同一个 https 主机（{feed.hostname}）")
PY

# 证书不对就别往下走：发出去以后，所有用户都要重新授权
source bundle/release-signing.sh

WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
NOTES="$WORK/notes.md"
# 把 changelog.html 里这一版的 <article> 转成 Markdown：h2 → ##，h3 → ###，li → 列表项，code / kbd → 反引号
python3 - "$CHANGELOG" "v${VERSION//./-}" >"$NOTES" <<'PY'
import sys
from html.parser import HTMLParser


class Notes(HTMLParser):
    def __init__(self, anchor):
        super().__init__()
        self.anchor, self.depth, self.lines, self.buf, self.block = anchor, 0, [], [], None

    def handle_starttag(self, tag, attrs):
        if self.depth == 0:
            if tag == "article" and dict(attrs).get("id") == self.anchor:
                self.depth = 1
            return
        if tag == "article":
            self.depth += 1
        elif tag in ("h2", "h3", "li"):
            self.block, self.buf = tag, []
        elif tag in ("code", "kbd") and self.block:
            self.buf.append("`")

    def handle_endtag(self, tag):
        if self.depth == 0:
            return
        if tag == "article":
            self.depth -= 1
        elif tag in ("code", "kbd") and self.block:
            self.buf.append("`")
        elif tag == self.block:
            text = " ".join("".join(self.buf).split())
            prefix = {"h2": "## ", "h3": "\n### ", "li": "- "}[tag]
            self.lines.append(prefix + text)
            self.block = None

    def handle_data(self, data):
        if self.depth and self.block:
            self.buf.append(data)


parser = Notes(sys.argv[2])
parser.feed(open(sys.argv[1], encoding="utf-8").read())
if not parser.lines:
    sys.exit(f"{sys.argv[1]} 里 {sys.argv[2]} 这一版没有可用的条目")
print("\n".join(parser.lines))
print()
print("---")
print()
print("Install or update by pasting this in Terminal:")
print()
print("```bash")
print("curl -fsSL https://hold-baby.github.io/onspec/install.sh | bash")
print("```")
print()
print("Or download `Onspec-apple-silicon.dmg` for a Mac with Apple silicon or `Onspec-intel.dmg` for an Intel Mac.")
print("Apple menu ▸ About This Mac shows Chip on Apple silicon and Processor on Intel.")
print()
print("Onspec isn't signed with an Apple Developer ID, so macOS blocks a DMG install the first time you open it.")
print("On macOS 15 or later, go to System Settings ▸ Privacy & Security and click Open Anyway; on macOS 14,")
print("right-click Onspec in Applications and choose Open.")
print()
print("Updating from 0.1.3 or earlier? Allow Screen Recording once more. Later updates keep it.")
PY

make lint test i18n-check site-check

ONSPEC_APPCAST_URL="$FEED" bundle/make-dmg.sh
for target in aarch64-apple-darwin x86_64-apple-darwin; do
  check_release_signature "target/$target/release/Onspec.app"
done
# Release 附件的文件名不带版本号：安装脚本、官网和 README 的下载链接是 releases/latest/download/<文件名>
cp "dist/Onspec-${VERSION}-apple-silicon.dmg" dist/Onspec-apple-silicon.dmg
cp "dist/Onspec-${VERSION}-intel.dmg" dist/Onspec-intel.dmg
# 没去掉函数名的程序另存一份：还原用户崩溃日志里的调用栈要用（见 README.zh-CN.md「数据与日志」），target/ 里的下次构建就盖掉了
SYMBOLS="dist/symbols/${VERSION}"
mkdir -p "$SYMBOLS"
cp target/aarch64-apple-darwin/release/onspec "$SYMBOLS/aarch64"
cp target/x86_64-apple-darwin/release/onspec "$SYMBOLS/x86_64"

# 版本号和安装包的校验值写进 appcast.json（app 按它判断有没有新版本、下载的对不对）；只有改了才提交，中途失败后重跑不会卡在空提交上
python3 - "$APPCAST" "$VERSION" <<'PY'
import hashlib, json, sys

path, version = sys.argv[1], sys.argv[2]
cast = json.load(open(path, encoding="utf-8"))
sha256 = {
    chip: hashlib.sha256(open(f"dist/Onspec-{chip}.dmg", "rb").read()).hexdigest() for chip in ("apple-silicon", "intel")
}
# 只留约定的字段
cast = {"version": version, "url": cast["url"], "sha256": sha256, "notes": cast["notes"]}
with open(path, "w", encoding="utf-8") as out:
    json.dump(cast, out, ensure_ascii=False, indent=2)
    out.write("\n")
PY
if [ -n "$(git status --porcelain -- "$APPCAST")" ]; then
  git commit -m "chore: release ${TAG}" -- "$APPCAST"
fi
if ! git rev-parse -q --verify "refs/tags/${TAG}" >/dev/null; then
  git tag "$TAG"
fi
# 先推 tag、建 Release，最后才推提交：Pages 一部署，老用户就会收到更新、点了就下载，那时安装包必须已经在了
git push origin "$TAG"
gh release create "$TAG" dist/Onspec-apple-silicon.dmg dist/Onspec-intel.dmg --title "Onspec ${VERSION}" --notes-file "$NOTES"
# 写明推到 main：在别的分支、工作区里发布时也一样
git push origin HEAD:main
echo "==> ${TAG} 已发布：https://github.com/hold-baby/onspec/releases/tag/${TAG}"
echo "    ${SYMBOLS}/ 别删：这一版的崩溃日志要靠它还原"
