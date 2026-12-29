#!/usr/bin/env python3
"""Check that every relative href/src in website/**/*.html points at an existing file.

Links name pages without ".html" (GitHub Pages serves download.html at /download); one that has it is an error.

Also checks that `page#fragment` and in-page `#fragment` links name an id that
exists in the target page. Standard library only.

Usage:  python3 scripts/check-links.py        (exit code 1 when anything is broken)
"""
import os
import sys
from html.parser import HTMLParser
from urllib.parse import unquote, urlsplit

ROOT = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "website")
SITE = "https://hold-baby.github.io/onspec/"
SKIP_SCHEMES = ("http:", "https:", "mailto:", "tel:", "data:", "javascript:")
LINK_ATTRS = {"href", "src"}


class Collector(HTMLParser):
    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.links = []  # (line, attr, value)
        self.ids = set()

    def handle_starttag(self, tag, attrs):
        if tag == "base":  # 404.html 的站点根，不是链接
            return
        for name, value in attrs:
            if name == "id" and value:
                self.ids.add(value)
            if name in LINK_ATTRS and value is not None:
                self.links.append((self.getpos()[0], name, value.strip()))

    handle_startendtag = handle_starttag


def parse(path, cache):
    if path not in cache:
        collector = Collector()
        with open(path, encoding="utf-8") as fh:
            collector.feed(fh.read())
        cache[path] = collector
    return cache[path]


def html_files():
    for dirpath, _dirs, files in os.walk(ROOT):
        for name in sorted(files):
            if name.endswith(".html"):
                yield os.path.join(dirpath, name)


def check():
    cache = {}
    errors = []
    checked = 0
    pages = sorted(html_files())
    for page in pages:
        rel_page = os.path.relpath(page, ROOT)
        for line, attr, value in parse(page, cache).links:
            if urlsplit(value).path.endswith(".html") and (value.startswith(SITE) or not urlsplit(value).scheme):
                errors.append(f"{rel_page}:{line}: {attr}={value!r} should not end in .html")
                continue
            if not value or value.lower().startswith(SKIP_SCHEMES) or value.startswith("//"):
                continue
            parts = urlsplit(value)
            checked += 1
            if parts.path:
                target = os.path.normpath(os.path.join(os.path.dirname(page), unquote(parts.path)))
                if os.path.isdir(target):
                    target = os.path.join(target, "index.html")
                elif not os.path.exists(target) and os.path.isfile(target + ".html"):
                    target += ".html"
            else:
                target = page
            if not target.startswith(ROOT + os.sep) and target != ROOT:
                errors.append(f"{rel_page}:{line}: {attr}={value!r} leaves website/")
                continue
            if not os.path.isfile(target):
                errors.append(f"{rel_page}:{line}: {attr}={value!r} -> missing {os.path.relpath(target, ROOT)}")
                continue
            if parts.fragment and target.endswith(".html"):
                if parts.fragment not in parse(target, cache).ids:
                    errors.append(f"{rel_page}:{line}: {attr}={value!r} -> no id #{parts.fragment}")
    return pages, checked, errors


def main():
    pages, checked, errors = check()
    for err in errors:
        print("BROKEN  " + err)
    status = "FAIL" if errors else "OK"
    print(f"{status}: {len(pages)} pages, {checked} relative links checked, {len(errors)} broken")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
