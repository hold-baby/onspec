#!/usr/bin/env python3
"""生成随 Onspec.app 分发的第三方许可声明（make-app.sh 写进 Contents/Resources/THIRD-PARTY-LICENSES.txt）。

用法：
  bundle/third-party-licenses.py <输出路径>   写出声明文件
  bundle/third-party-licenses.py              只打印一行汇总（包数、各许可的包数）

做法：对 Apple 芯片和 Intel 两个目标各跑一次 `cargo metadata --locked`，从根包出发只沿普通依赖走
（只被 build / dev 依赖带进来的包不进二进制，不列），每个包照抄它自带的 LICENSE / COPYING / NOTICE 等文件；
包里没带许可文件的，写上作者，标准许可全文放附录。最后附上内嵌图标（assets/icons/LICENSE）的许可。

许可闸门：每个包的 SPDX 表达式里至少要有一条可接受的路（ALLOWED）；没有 license 字段、
或只能按 GPL / AGPL / LGPL / SSPL / BUSL 之类使用的，点名并退出码 1。新依赖带来新许可时，
看过条款再往 ALLOWED（和需要的话 STANDARD_TEXTS）里加，不要绕过。
输出是确定的：不带时间，不带本机路径。
"""

import json
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
TARGETS = ["aarch64-apple-darwin", "x86_64-apple-darwin"]
LICENSE_FILE_PREFIXES = ("license", "licence", "copying", "notice", "unlicense")
ICONS_LICENSE = "assets/icons/LICENSE"
RULE = "=" * 78
THIN_RULE = "-" * 78

# 可接受的许可：当前依赖里实际出现的宽松许可，加上 MPL-2.0（文件级 copyleft：没改它的源码，标明源码出处即可）。
ALLOWED = {
    "MIT",
    "Apache-2.0",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "Zlib",
    "Unicode-3.0",
    "Unlicense",
    "0BSD",
    "CC0-1.0",
    "BSL-1.0",
    "bzip2-1.0.6",
    "MPL-2.0",
}
# 这些许可要求附带对应源码的出处
SOURCE_REQUIRED = {"MPL-2.0"}

# 包里没带许可文件时，附录里用的标准全文。只收实际用得上的短许可；
# Apache-2.0 太长，从某个依赖自带的 LICENSE-APACHE 里取（见 apache_text）。
STANDARD_TEXTS = {
    "MIT": """MIT License

Copyright (c) <year> <copyright holders>

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
""",
    "Zlib": """zlib License

Copyright (c) <year> <copyright holders>

This software is provided 'as-is', without any express or implied
warranty. In no event will the authors be held liable for any damages
arising from the use of this software.

Permission is granted to anyone to use this software for any purpose,
including commercial applications, and to alter it and redistribute it
freely, subject to the following restrictions:

1. The origin of this software must not be misrepresented; you must not
   claim that you wrote the original software. If you use this software
   in a product, an acknowledgment in the product documentation would be
   appreciated but is not required.
2. Altered source versions must be plainly marked as such, and must not be
   misrepresented as being the original software.
3. This notice may not be removed or altered from any source distribution.
""",
}


def metadata(target):
    out = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target],
        cwd=ROOT, check=True, capture_output=True, text=True,
    ).stdout
    return json.loads(out)


def shipped_packages():
    """两个目标上会链进二进制的包（不含根包），按 (名字, 版本) 排序。"""
    found = {}
    for target in TARGETS:
        meta = metadata(target)
        packages = {p["id"]: p for p in meta["packages"]}
        nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
        root = meta["resolve"]["root"]
        seen, todo = {root}, [root]
        while todo:
            for dep in nodes[todo.pop()]["deps"]:
                normal = any(k["kind"] is None for k in dep["dep_kinds"])
                if normal and dep["pkg"] not in seen:
                    seen.add(dep["pkg"])
                    todo.append(dep["pkg"])
        seen.discard(root)
        for pkg_id in seen:
            p = packages[pkg_id]
            found[(p["name"], p["version"])] = p
    return [found[key] for key in sorted(found)]


def identifiers(expression):
    """SPDX 表达式里出现的许可标识（不含 WITH 后面的例外名）。"""
    return [t for t in tokens(expression) if t not in ("(", ")", "AND", "OR")]


def tokens(expression):
    """切成 标识 / AND / OR / 括号；老写法的 `/` 当 OR，`X WITH 例外` 只留 X。"""
    raw = re.findall(r"[()]|[^\s()/]+|/", expression)
    out, skip = [], False
    for t in raw:
        if skip:
            skip = False
        elif t.upper() == "WITH":
            skip = True
        elif t == "/" or t.upper() == "OR":
            out.append("OR")
        elif t.upper() == "AND":
            out.append("AND")
        else:
            out.append(t)
    return out


def acceptable(expression):
    """表达式有没有一条全由 ALLOWED 组成的路：OR 取其一，AND 都要满足。"""
    toks = tokens(expression)
    pos = 0

    def atom():
        nonlocal pos
        if pos >= len(toks):
            return False
        t = toks[pos]
        pos += 1
        if t == "(":
            value = either()
            if pos < len(toks) and toks[pos] == ")":
                pos += 1
            return value
        return t in ALLOWED

    def both():
        nonlocal pos
        value = atom()
        while pos < len(toks) and toks[pos] == "AND":
            pos += 1
            value = atom() and value
        return value

    def either():
        nonlocal pos
        value = both()
        while pos < len(toks) and toks[pos] == "OR":
            pos += 1
            value = both() or value
        return value

    value = either()
    return value and pos == len(toks)


def gate(packages):
    """不满足许可闸门的包，每个一行说明；空表示全部通过。"""
    problems = []
    for p in packages:
        label = f"{p['name']} {p['version']}"
        if not p.get("license"):
            problems.append(f"{label}：没有 license 字段")
        elif not acceptable(p["license"]):
            problems.append(f"{label}：许可「{p['license']}」里没有可接受的选项")
    return problems


def license_files(package):
    """包根目录里的许可文件：[(文件名, 内容)]，按文件名排序。"""
    root = pathlib.Path(package["manifest_path"]).parent
    files = []
    for path in sorted(root.iterdir(), key=lambda f: f.name):
        if path.is_file() and path.name.lower().startswith(LICENSE_FILE_PREFIXES):
            files.append((path.name, path.read_bytes().decode("utf-8", errors="replace")))
    return files


def apache_text(packages):
    """Apache-2.0 全文：取按名字排序第一个自带 LICENSE-APACHE 的依赖里的那份。"""
    for p in packages:
        for name, text in license_files(p):
            if name == "LICENSE-APACHE" and "Apache License" in text and "END OF TERMS AND CONDITIONS" in text:
                return text
    return None


def block(text):
    return text.replace("\r\n", "\n").strip("\n") + "\n"


def render(packages):
    """整份声明文本；附录缺标准全文时抛 SystemExit。"""
    out = [
        "Onspec — Third-Party Licenses\n",
        "\n",
        "Onspec includes the open-source components listed below. Each is used under the\n",
        "license shown; where a component offers a choice of licenses, Onspec uses it under\n",
        "any one of the offered licenses that permits this distribution.\n",
        "\n",
    ]
    needed = set()
    for p in packages:
        out.append(f"{RULE}\n{p['name']} {p['version']}\n")
        out.append(f"License: {p['license']}\n")
        if p.get("repository"):
            out.append(f"Repository: {p['repository']}\n")
        ids = identifiers(p["license"])
        if SOURCE_REQUIRED.intersection(ids):
            out.append(f"Source: https://crates.io/crates/{p['name']}/{p['version']}\n")
        out.append(f"{RULE}\n\n")
        files = license_files(p)
        if files:
            for name, text in files:
                out.append(f"{THIN_RULE}\n{name}\n{THIN_RULE}\n{block(text)}\n")
        else:
            mine = sorted({i for i in ids if i in ALLOWED})
            needed.update(mine)
            out.append(f"Copyright: {', '.join(p.get('authors') or []) or 'the ' + p['name'] + ' authors'}\n")
            out.append(f"The standard text of {' / '.join(mine)} is in the appendix at the end of this file.\n\n")

    out.append(f"{RULE}\nEmbedded icons (Lucide)\n{RULE}\n\n")
    out.append(block((ROOT / ICONS_LICENSE).read_text(encoding="utf-8")) + "\n")

    if needed:
        texts = dict(STANDARD_TEXTS)
        if "Apache-2.0" in needed:
            apache = apache_text(packages)
            if apache:
                texts["Apache-2.0"] = apache
        missing = sorted(needed - set(texts))
        if missing:
            sys.exit(f"附录缺这些许可的标准全文，请补进 STANDARD_TEXTS：{', '.join(missing)}")
        out.append(f"{RULE}\nAppendix: standard license texts\n{RULE}\n\n")
        for ident in sorted(needed):
            out.append(f"{THIN_RULE}\n{ident}\n{THIN_RULE}\n{block(texts[ident])}\n")
    return "".join(out)


def summary(packages):
    counts = {}
    for p in packages:
        counts[p["license"]] = counts.get(p["license"], 0) + 1
    parts = [f"{name} ×{n}" for name, n in sorted(counts.items(), key=lambda kv: (-kv[1], kv[0]))]
    return f"{len(packages)} 个第三方包：" + "，".join(parts)


def main():
    if len(sys.argv) > 2:
        sys.exit(__doc__)
    packages = shipped_packages()
    problems = gate(packages)
    if problems:
        print("第三方许可不满足分发条件：", file=sys.stderr)
        for line in problems:
            print("  " + line, file=sys.stderr)
        sys.exit(1)
    text = render(packages)
    if len(sys.argv) == 2:
        pathlib.Path(sys.argv[1]).write_text(text, encoding="utf-8")
    else:
        print(summary(packages))


if __name__ == "__main__":
    main()
