#!/usr/bin/env bash
# 发布：查一遍，打 tag 推上去。打包、签名、上传都在 GitHub 上做（.github/workflows/release.yml），哪台电脑都能发，
# 也可以不用这个脚本，直接在 GitHub 上给 main 建 tag。
#   make release            正式发布 v<Cargo.toml 里的版本>
#   make release-rehearsal  演练：走同样的流程，但不发出去
#
# 发布前先做好并推到 main：Cargo.toml 升版本号；website/changelog.html 和 website/zh/changelog.html 写好这一版
# （锚点 id="v0-1-0" 这种，日期改成发布当天）；website/appcast.json 的 notes 改成这一版的说明，version 和 sha256 别动，
# 发布时自动写。
set -euo pipefail
cd "$(dirname "$0")/.."

if [ -n "$(git status --porcelain)" ]; then
  echo "工作区有没提交的改动，先提交并推到 main：" >&2
  git status --short >&2
  exit 1
fi
git fetch --quiet --tags origin
if [ "$(git rev-parse HEAD)" != "$(git rev-parse origin/main)" ]; then
  echo "当前提交不是 origin/main 的最新提交：先推上去，或者先拉下来" >&2
  exit 1
fi

TAG="v$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
if [ "${1:-}" = rehearsal ]; then
  n=1
  while git rev-parse -q --verify "refs/tags/${TAG}-test.${n}" >/dev/null; do n=$((n + 1)); done
  TAG="${TAG}-test.${n}"
elif git rev-parse -q --verify "refs/tags/${TAG}" >/dev/null; then
  echo "${TAG} 已经打过 tag：先在 Cargo.toml 里升版本号" >&2
  exit 1
fi
python3 bundle/release-check.py "$TAG"

git tag "$TAG"
git push origin "refs/tags/${TAG}"
echo "==> ${TAG} 推上去了。检查和打包完成后要你批准签名：https://github.com/hold-baby/onspec/actions/workflows/release.yml"
