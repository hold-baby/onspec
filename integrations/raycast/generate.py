#!/usr/bin/env python3
"""按 commands.json 生成 Raycast 扩展命令和脚本命令，保证两边一一对应。

    python3 integrations/raycast/generate.py          # 生成 / 更新
    python3 integrations/raycast/generate.py --check  # 只检查生成物是不是最新的，不是就退出码 1

生成：extension/package.json 的 commands、extension/src/<name>.ts、script-commands/onspec-<name>.sh、
README.md 和 extension/README.md 里 <!-- commands:start --> 和 <!-- commands:end --> 之间的命令表。custom 的命令只进 package.json
和 README，代码手写。带生成标记、但表里已经没有的 .ts / .sh 会被删掉；没有标记的手写文件不动。
"""

import json
import sys
import unicodedata
from pathlib import Path

ROOT = Path(__file__).resolve().parent
EXTENSION = ROOT / "extension"
SCRIPTS = ROOT / "script-commands"
README = ROOT / "README.md"
EXTENSION_README = EXTENSION / "README.md"
MARK = "由 integrations/raycast/generate.py 按 commands.json 生成，改那边再重跑。"

TS = """// {mark}
import {{ openOnspec }} from "./onspec";

export default async function Command() {{
  await openOnspec("onspec://{link}");
}}
"""

SH = """#!/bin/bash
# {mark}

# Required parameters:
# @raycast.schemaVersion 1
# @raycast.title {title}
# @raycast.mode silent

# Optional parameters:
# @raycast.icon images/onspec.png
# @raycast.packageName Onspec

# Documentation:
# @raycast.description {description}
# @raycast.author hold-baby
# @raycast.authorURL https://github.com/hold-baby/onspec

# 先看常见安装位置，再问 Spotlight（索引关掉时 mdfind 什么都查不到）
if [[ ! -d /Applications/Onspec.app && ! -d "$HOME/Applications/Onspec.app" ]] \\
  && [[ -z "$(mdfind "kMDItemCFBundleIdentifier == 'io.github.hold-baby.onspec'" 2>/dev/null)" ]]; then
  echo "Onspec is not installed. Download it from https://hold-baby.github.io/onspec/download.html"
  exit 1
fi

open -g "onspec://{link}"
"""


def width(text):
    """显示宽度：中文等全角字符算两格（和 Prettier 对齐表格的算法一致）。"""
    return sum(2 if unicodedata.east_asian_width(ch) in "WF" else 1 for ch in text)


def table(header, body):
    """按列对齐的 Markdown 表格（Prettier 的写法），返回行列表。"""
    cols = [max(width(row[i]) for row in [header, *body]) for i in range(len(header))]
    line = lambda row: "| " + " | ".join(cell + " " * (w - width(cell)) for cell, w in zip(row, cols)) + " |"
    return [line(header), "| " + " | ".join("-" * w for w in cols) + " |", *map(line, body)]


def with_table(path, rows):
    """把 `path` 里两个标记之间换成 `rows` 这张表。"""
    text = path.read_text(encoding="utf-8")
    start, end = "<!-- commands:start -->", "<!-- commands:end -->"
    head, rest = text.split(start, 1)
    _, tail = rest.split(end, 1)
    # 标记和表格之间空一行：Markdown 里 HTML 注释紧贴表格时 Prettier 会补空行
    return f"{head}{start}\n\n" + "\n".join(rows) + f"\n\n{end}{tail}"


def script_name(command):
    return command.get("script", f"onspec-{command['name']}.sh")


def outputs(commands):
    """要写的文件：路径 → 内容。"""
    files = {}
    package = json.loads((EXTENSION / "package.json").read_text(encoding="utf-8"))
    package["commands"] = [
        {
            "name": c["name"],
            "title": c["title"],
            "description": c["description"],
            "keywords": c["keywords"],
            "mode": "no-view",
        }
        for c in commands
    ]
    files[EXTENSION / "package.json"] = json.dumps(package, ensure_ascii=False, indent=2) + "\n"
    for c in commands:
        if c.get("custom"):
            continue
        files[EXTENSION / "src" / f"{c['name']}.ts"] = TS.format(mark=MARK, link=c["link"])
        files[SCRIPTS / script_name(c)] = SH.format(
            mark=MARK, title=c["title"], description=c["description"], link=c["link"]
        )
    body = []
    for c in commands:
        link = f"`onspec://{c['link']}`" if "link" in c else "Finder 选中的图片 → `onspec://overlay?path=…`"
        keywords = "、".join(k for k in c["keywords"] if k != "onspec")
        body.append([c["title"], keywords, link, f"`{script_name(c)}`"])
    files[README] = with_table(README, table(["Raycast 命令", "搜索关键词", "链接", "脚本命令"], body))
    english = table(["Command", "What it does"], [[c["title"], c["description"]] for c in commands])
    files[EXTENSION_README] = with_table(EXTENSION_README, english)
    return files


def stale(commands, files):
    """带生成标记、但这次不再生成的旧文件。"""
    wanted = set(files)
    candidates = list((EXTENSION / "src").glob("*.ts")) + list(SCRIPTS.glob("*.sh"))
    return [p for p in candidates if p not in wanted and MARK in p.read_text(encoding="utf-8")]


def main():
    check = "--check" in sys.argv[1:]
    commands = json.loads((ROOT / "commands.json").read_text(encoding="utf-8"))["commands"]
    names = [c["name"] for c in commands]
    if len(names) != len(set(names)):
        sys.exit("commands.json 里有重复的 name")
    files = outputs(commands)
    old = stale(commands, files)
    changed = [p for p, text in files.items() if not p.exists() or p.read_text(encoding="utf-8") != text]
    if check:
        for p in changed + old:
            print(f"过期：{p.relative_to(ROOT)}")
        sys.exit(1 if changed or old else 0)
    for p in changed:
        p.write_text(files[p], encoding="utf-8")
        if p.suffix == ".sh":
            p.chmod(0o755)
        print(f"写入 {p.relative_to(ROOT)}")
    for p in old:
        p.unlink()
        print(f"删除 {p.relative_to(ROOT)}")
    print(f"共 {len(commands)} 条命令")


if __name__ == "__main__":
    main()
