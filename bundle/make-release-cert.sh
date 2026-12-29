#!/usr/bin/env bash
# 建对外发布用的代码签名证书（自签名）。整个项目只做一次，以后每一版都用同一张签：macOS 按「bundle id + 证书」认应用，
# 证书不变，用户更新后屏幕录制授权就能保留；换了证书，所有用户都要重新授权一次。
# 已经有 bundle/release-cert.pem 时（换了一台 Mac 发布）不新建，从备份导入。
#
# - 私钥：放在单独的钥匙串 ~/Library/Keychains/onspec-release.keychain-db，绝不进仓库。谁拿到它，谁就能签出被 macOS
#   当成 Onspec 的应用。不放登录钥匙串：那里要点授权框或输登录密码，codesign 才能用这把私钥，脚本会卡住。
# - 备份：加密后导出到 ~/Onspec-release-certificate.p12。口令是随机生成的，存在登录钥匙串的「Onspec release certificate
#   backup」这一项里（单独的钥匙串也用这个口令）。把文件和口令都抄到密码管理器，不要只留在这台 Mac 上。
# - bundle/release-cert.pem：公开的那一半，提交进仓库；release-signing.sh 用它核对签名用的是不是这一张。
set -euo pipefail
cd "$(dirname "$0")/.."

NAME="Onspec Release Signing"
ITEM="Onspec release certificate backup"
KEYCHAIN="$HOME/Library/Keychains/onspec-release.keychain-db"
PUBLIC=bundle/release-cert.pem
BACKUP="$HOME/Onspec-release-certificate.p12"
# 用系统自带的 LibreSSL：Homebrew 的 OpenSSL 3 默认导出的 p12 加密算法，钥匙串导入不了
OPENSSL=/usr/bin/openssl

if [ -e "$KEYCHAIN" ]; then
  echo "这台 Mac 上已经有发布证书的钥匙串了：${KEYCHAIN}" >&2
  exit 1
fi

if [ -e "$PUBLIC" ]; then
  if [ ! -e "$BACKUP" ]; then
    echo "发布证书已经建过（${PUBLIC}），不能重新建：把备份的 .p12 放到 ${BACKUP} 再运行" >&2
    exit 1
  fi
  if ! PASS=$(security find-generic-password -a onspec -s "$ITEM" -w 2>/dev/null); then
    read -rsp "备份的口令：" PASS
    echo
  fi
  # 先验口令和证书，再动钥匙串
  want=$("$OPENSSL" x509 -in "$PUBLIC" -noout -fingerprint -sha1)
  got=$(PASS="$PASS" "$OPENSSL" pkcs12 -in "$BACKUP" -nokeys -passin env:PASS | "$OPENSSL" x509 -noout -fingerprint -sha1)
  if [ "$want" != "$got" ]; then
    echo "${BACKUP} 里的证书和 ${PUBLIC} 不是同一张" >&2
    exit 1
  fi
  security add-generic-password -U -a onspec -s "$ITEM" -w "$PASS"
else
  if [ -e "$BACKUP" ]; then
    echo "${BACKUP} 已经存在，先看看是哪来的" >&2
    exit 1
  fi
  umask 077
  TMP=$(mktemp -d)
  trap 'rm -rf "$TMP"' EXIT
  cat > "$TMP/cert.cnf" <<EOF
[req]
distinguished_name = dn
x509_extensions = ext
prompt = no
[dn]
CN = $NAME
[ext]
basicConstraints = critical,CA:false
keyUsage = critical,digitalSignature
extendedKeyUsage = critical,codeSigning
EOF
  "$OPENSSL" req -x509 -newkey rsa:3072 -sha256 -nodes -days 7300 -config "$TMP/cert.cnf" \
    -keyout "$TMP/key.pem" -out "$TMP/cert.pem" 2>/dev/null
  PASS=$("$OPENSSL" rand -hex 24)
  PASS="$PASS" "$OPENSSL" pkcs12 -export -inkey "$TMP/key.pem" -in "$TMP/cert.pem" -name "$NAME" \
    -keypbe PBE-SHA1-3DES -certpbe PBE-SHA1-3DES -out "$TMP/backup.p12" -passout env:PASS
  # 先存口令和备份，再导入：中途失败也不会有一把没有备份的私钥在用
  security add-generic-password -U -a onspec -s "$ITEM" -w "$PASS"
  cp "$TMP/backup.p12" "$BACKUP"
  umask 022
  cp "$TMP/cert.pem" "$PUBLIC"
  chmod 644 "$PUBLIC"
fi

security create-keychain -p "$PASS" "$KEYCHAIN"
# 不带参数：用着的时候不自动上锁
security set-keychain-settings "$KEYCHAIN"
security unlock-keychain -p "$PASS" "$KEYCHAIN"
security import "$BACKUP" -k "$KEYCHAIN" -P "$PASS" -T /usr/bin/codesign >/dev/null
# 只有 -T 不够：还要把 codesign 加进私钥的分区列表，否则照样弹授权框
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$PASS" "$KEYCHAIN" >/dev/null 2>&1
echo "==> 证书「${NAME}」可以用了，私钥在 ${KEYCHAIN}；公开的一半在 ${PUBLIC}，要提交进仓库"
echo "==> 加密备份在 ${BACKUP}；口令在「钥匙串访问」里搜 ${ITEM}。两样都存进密码管理器"
