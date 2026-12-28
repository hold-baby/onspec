#!/usr/bin/env bash
# 在登录钥匙串里建一张本机自用的自签名代码签名证书，make-app.sh 打包时用它签名。
#
# 为什么要它：ad-hoc 签名每次构建都不一样，系统把每个新版本当成新应用，屏幕录制授权要重新给。
# 用固定证书签名后，系统按「bundle id + 证书」认应用，重新打包、升级都保留授权。
# 证书只在本机用，不需要被系统信任，也不需要 Apple 开发者账号。已经有同名证书时什么都不做：
# 换证书系统就认成另一个应用，屏幕录制要重新授权。
set -euo pipefail

NAME="Onspec Local Code Signing"
KEYCHAIN="$HOME/Library/Keychains/login.keychain-db"

IDENTITIES=$(security find-identity -p codesigning "$KEYCHAIN")
if grep -qF "\"$NAME\"" <<<"$IDENTITIES"; then
  echo "==> 已有证书「${NAME}」，跳过"
  exit 0
fi

# 用系统自带的 LibreSSL：Homebrew 的 OpenSSL 3 默认导出的 p12 加密算法，钥匙串导入不了
OPENSSL=/usr/bin/openssl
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

"$OPENSSL" req -x509 -newkey rsa:2048 -nodes -days 3650 -config "$TMP/cert.cnf" \
  -keyout "$TMP/key.pem" -out "$TMP/cert.pem" 2>/dev/null
# p12 只是导入用的中转文件，口令随机生成、用完随临时目录一起删掉
PASS=$(uuidgen)
"$OPENSSL" pkcs12 -export -inkey "$TMP/key.pem" -in "$TMP/cert.pem" -name "$NAME" \
  -out "$TMP/onspec.p12" -passout "pass:$PASS"
# -T：允许 codesign 直接使用这把私钥，签名时不弹钥匙串授权框
security import "$TMP/onspec.p12" -k "$KEYCHAIN" -P "$PASS" -T /usr/bin/codesign >/dev/null

echo "==> 已在登录钥匙串里建好证书「${NAME}」（10 年有效）"
