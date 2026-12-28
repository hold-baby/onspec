#!/usr/bin/env python3
"""检查 src/ 里还有没有没翻译的界面文案（make i18n-check）。

含中文的字符串字面量只允许出现在：tr! / trf! / msg! / T::new / same 的参数里，日志宏（log::info! 等）、
expect / panic! / unreachable! / assert*! 里，注释里，以及测试里（文件末尾的 #[cfg(test)] 模块、单独的 tests.rs）。
只进日志或诊断报告、用户界面上看不到的文案（不翻），在同一行或上一行写注释 `i18n: 不翻` 豁免。
其余的都算漏翻，逐条打印 文件:行，有一条就退出码 1。
"""

import pathlib
import re
import sys

HAN = re.compile(r"[一-鿿　-〿＀-￯]")
ALLOWED_CALLS = {
    "tr!", "trf!", "msg!", "T::new", "same",
    "info!", "warn!", "error!", "debug!", "trace!",
    "expect", "panic!", "unreachable!", "assert!", "assert_eq!", "assert_ne!", "debug_assert!",
}
CALL_NAME = re.compile(r"([A-Za-z_][A-Za-z0-9_]*(?:::[A-Za-z_][A-Za-z0-9_]*)*!?)\s*$")


def strip_tests(text):
    """去掉 #[cfg(test)] 之后的测试模块（本仓库约定测试模块放在文件末尾）。"""
    i = text.find("#[cfg(test)]")
    return text if i < 0 else text[:i]


def scan(text):
    """逐字符扫：跳过注释，记录括号栈（每层记下括号前的调用名），遇到字符串字面量判断是否在允许的调用里。"""
    findings = []
    stack = []  # 每层：调用名（不是调用就是 ""）
    i, n, line = 0, len(text), 1
    while i < n:
        c = text[i]
        if c == "\n":
            line += 1
            i += 1
        elif text.startswith("//", i):
            j = text.find("\n", i)
            i = n if j < 0 else j
        elif text.startswith("/*", i):
            j = text.find("*/", i)
            j = n if j < 0 else j + 2
            line += text.count("\n", i, j)
            i = j
        elif c == "'" and i + 2 < n and (text[i + 2] == "'" or (text[i + 1] == "\\" and i + 3 < n and text[i + 3] == "'")):
            # 字符字面量：'：'、'\n'（生命周期 'a 不会命中）
            j = i + (4 if text[i + 1] == "\\" else 3)
            if HAN.search(text[i:j]) and not any(name in ALLOWED_CALLS for name in stack):
                findings.append((line, text[i:j]))
            i = j
        elif c == '"' or (c == "r" and re.match(r'r#*"', text[i:i + 10]) and not re.match(r"[A-Za-z0-9_]", text[i - 1] if i else " ")):
            start, start_line = i, line
            if c == "r":
                hashes = len(re.match(r"r(#*)\"", text[i:]).group(1))
                end = text.find('"' + "#" * hashes, i + 2 + hashes)
                j = (n if end < 0 else end + 1 + hashes)
            else:
                j = i + 1
                while j < n and text[j] != '"':
                    j += 2 if text[j] == "\\" else 1
                j += 1
            literal = text[start:j]
            line += literal.count("\n")
            if HAN.search(literal) and not any(name in ALLOWED_CALLS for name in stack):
                findings.append((start_line, literal.splitlines()[0][:80]))
            i = j
        elif c in "([{":
            m = CALL_NAME.search(text[max(0, i - 80):i]) if c == "(" else None
            stack.append(m.group(1).split("::")[-1] if m and not m.group(1).startswith("T::") else (m.group(1) if m else ""))
            # `crate::tr!(` → "tr!"；`T::new(` 保留全名
            if m and m.group(1).endswith("T::new"):
                stack[-1] = "T::new"
            i += 1
        elif c in ")]}":
            if stack:
                stack.pop()
            i += 1
        else:
            i += 1
    return findings


def main():
    root = pathlib.Path(__file__).resolve().parent.parent / "src"
    total = 0
    for path in sorted(root.rglob("*.rs")):
        if path.name == "tests.rs":
            continue
        text = path.read_text()
        lines = text.splitlines()
        exempt = {i + 1 for i, l in enumerate(lines) if "i18n: 不翻" in l}
        for line, literal in scan(strip_tests(text)):
            if line in exempt or line - 1 in exempt:
                continue
            print(f"{path.relative_to(root.parent)}:{line}: {literal}")
            total += 1
    print(f"漏翻 {total} 处" if total else "OK：没有漏翻的界面文案")
    sys.exit(1 if total else 0)


if __name__ == "__main__":
    main()
