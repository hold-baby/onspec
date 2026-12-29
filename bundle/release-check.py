#!/usr/bin/env python3
"""发布前的检查，本机 make release 和 GitHub 上的 release.yml 都用它。

用法：bundle/release-check.py <tag> [--notes <输出路径>]

tag 是 v0.1.5（正式）或 v0.1.5-test.1（演练）。查的都是发出去以后没法补救的事：版本号和 Cargo.toml 一致、比线上的新、
两份更新记录都写了这一版、appcast.json 的下载页和更新地址在同一个 https 主机（不然 app 会拒收）。
通过时打印 version=… 和 rehearsal=…；--notes 把英文更新记录里这一版转成 Markdown，用作 Release 说明。
"""

import argparse
import json
import pathlib
import re
import sys
from html.parser import HTMLParser
from urllib.parse import urlsplit

ROOT = pathlib.Path(__file__).resolve().parent.parent
FEED_HOST = "hold-baby.github.io"
FOOTER = """
---

Install or update by pasting this in Terminal:

```bash
curl -fsSL https://hold-baby.github.io/onspec/install.sh | bash
```

Or download `Onspec-apple-silicon.dmg` for a Mac with Apple silicon or `Onspec-intel.dmg` for an Intel Mac.
Apple menu ▸ About This Mac shows Chip on Apple silicon and Processor on Intel.

Onspec isn't signed with an Apple Developer ID, so macOS blocks a DMG install the first time you open it.
On macOS 15 or later, go to System Settings ▸ Privacy & Security and click Open Anyway; on macOS 14,
right-click Onspec in Applications and choose Open.

Updating from 0.1.3 or earlier? Allow Screen Recording once more. Later updates keep it.
"""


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


def read(path):
    return (ROOT / path).read_text(encoding="utf-8")


def parts(version):
    return [int(n) for n in version.split(".")]


def main():
    args = argparse.ArgumentParser()
    args.add_argument("tag")
    args.add_argument("--notes")
    args = args.parse_args()

    match = re.fullmatch(r"v(\d+\.\d+\.\d+)(-test\.\d+)?", args.tag)
    if not match:
        sys.exit(f"tag 要写成 v0.1.5 或 v0.1.5-test.1：{args.tag}")
    version, rehearsal = match[1], bool(match[2])

    cargo = re.search(r'^version = "(.*)"', read("Cargo.toml"), re.M)[1]
    if cargo != version:
        sys.exit(f"Cargo.toml 里是 {cargo}，tag 是 {args.tag}：先改 Cargo.toml 的版本号并提交")
    cast = json.loads(read("website/appcast.json"))
    # 更新检查按版本号比较，不比线上的新，老用户收不到
    if not rehearsal and parts(version) <= parts(cast["version"]):
        sys.exit(f"{version} 不比线上的 {cast['version']} 新")
    page = urlsplit(cast["url"])
    if page.scheme != "https" or page.hostname != FEED_HOST:
        sys.exit(f"appcast.json 的 url 要在 https://{FEED_HOST} 下：{cast['url']}")

    anchor = f"v{version.replace('.', '-')}"
    for path in ("website/changelog.html", "website/zh/changelog.html"):
        notes = Notes(anchor)
        notes.feed(read(path))
        if not notes.lines:
            sys.exit(f"{path} 里没有 {version} 这一版（id=\"{anchor}\"）：先写更新记录")
        if args.notes and path == "website/changelog.html":
            pathlib.Path(args.notes).write_text("\n".join(notes.lines) + "\n" + FOOTER, encoding="utf-8")

    print(f"version={version}")
    print(f"rehearsal={str(rehearsal).lower()}")


main()
