#!/usr/bin/env python3
"""Serve website/ on 127.0.0.1 the way GitHub Pages does: /download answers with download.html.

Usage:  python3 scripts/serve-site.py [port]        (default 8787)
"""
import functools
import http.server
import os
import sys

ROOT = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "website")


class Handler(http.server.SimpleHTTPRequestHandler):
    def translate_path(self, path):
        target = super().translate_path(path)
        page = target + ".html"
        return page if not os.path.exists(target) and os.path.isfile(page) else target


if __name__ == "__main__":
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 8787
    server = http.server.ThreadingHTTPServer(("127.0.0.1", port), functools.partial(Handler, directory=ROOT))
    print(f"http://127.0.0.1:{port}/")
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
