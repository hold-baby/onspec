#!/usr/bin/env bash
# release.yml 的 publish 任务：建 GitHub Release，把版本号和安装包的 SHA-256 写进 main 上的 appcast.json，部署官网。
# 顺序不能换：appcast 一上线，老用户就会收到更新、点了就下载，那时安装包必须已经在了。
# 中途失败可以在 GitHub 上重跑这个任务：已经发出去的 Release 不会被换掉，只核对是不是同一份。
# 要的环境变量：VERSION、REHEARSAL（true 是演练：草稿建完就删，不推 main）、GH_TOKEN、GITHUB_REF_NAME。
set -euo pipefail
cd "$(dirname "$0")/.."

TAG="$GITHUB_REF_NAME"
FILES=(dist/release/Onspec-apple-silicon.dmg dist/release/Onspec-intel.dmg dist/release/Onspec-symbols.tar.gz)
FEED=https://hold-baby.github.io/onspec/appcast.json

state=$(gh release view "$TAG" --json isDraft -q .isDraft 2>/dev/null || echo none)
if [ "$state" = false ]; then
  mkdir -p dist/published
  gh release download "$TAG" --dir dist/published --clobber
  for file in "${FILES[@]}"; do cmp "$file" "dist/published/${file##*/}"; done
  echo "==> ${TAG} 已经发出去了，安装包一致，接着往下做"
else
  # 上次没传完的草稿
  if [ "$state" = true ]; then gh release delete "$TAG" --yes; fi
  # 先建草稿，附件传齐了再公开
  gh release create "$TAG" "${FILES[@]}" --draft --verify-tag --title "Onspec ${VERSION}" --notes-file dist/notes.md
  if [ "$REHEARSAL" = true ]; then
    gh release delete "$TAG" --yes
  else
    gh release edit "$TAG" --draft=false --latest
  fi
fi

git config user.name "github-actions[bot]"
git config user.email "41898282+github-actions[bot]@users.noreply.github.com"
# 签名等批准的时候 main 可能又有新提交
git pull --quiet --ff-only origin main
python3 - "$VERSION" <<'PY'
import hashlib, json, sys

path = "website/appcast.json"
cast = json.load(open(path, encoding="utf-8"))
sha256 = {
    chip: hashlib.sha256(open(f"dist/release/Onspec-{chip}.dmg", "rb").read()).hexdigest()
    for chip in ("apple-silicon", "intel")
}
# 只留约定的字段
cast = {"version": sys.argv[1], "url": cast["url"], "sha256": sha256, "notes": cast["notes"]}
with open(path, "w", encoding="utf-8") as out:
    json.dump(cast, out, ensure_ascii=False, indent=2)
    out.write("\n")
PY
if ! git diff --quiet -- website/appcast.json; then
  git commit --quiet -m "chore: release v${VERSION}" -- website/appcast.json
fi
git show --stat --format='%h %s' HEAD
if [ "$REHEARSAL" = true ]; then
  git push --dry-run origin HEAD:main
  gh workflow run pages.yml --ref main
  echo "==> 演练完成：什么都没发出去"
  exit 0
fi
git push origin HEAD:main
# 用 GITHUB_TOKEN 推的提交不会触发别的 workflow，官网要自己叫它部署
gh workflow run pages.yml --ref main

for _ in $(seq 60); do
  if curl -fsS "${FEED}?$(date +%s)" 2>/dev/null | cmp -s - website/appcast.json; then
    echo "==> ${TAG} 已发布，更新源已上线：https://github.com/hold-baby/onspec/releases/tag/${TAG}"
    exit 0
  fi
  sleep 10
done
echo "Release 已经发出去了，但 10 分钟了更新源还是旧的：看一下 Deploy website 那次运行" >&2
exit 1
