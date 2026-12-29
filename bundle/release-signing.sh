# 发布签名用的变量和检查，由 release.sh 等脚本 source（要在仓库根目录、bash 里）。
# 私钥在单独的钥匙串里：签名时不弹授权框，也不需要登录密码。口令在登录钥匙串的「Onspec release certificate backup」这一项。
# 设好 SIGN_CERT（证书指纹）和 SIGN_KEYCHAIN，make-app.sh 按它们签。
SIGN_KEYCHAIN="$HOME/Library/Keychains/onspec-release.keychain-db"
SIGN_CERT=$(/usr/bin/openssl x509 -in bundle/release-cert.pem -noout -fingerprint -sha1 | sed 's/.*=//; s/://g')
export SIGN_KEYCHAIN SIGN_CERT

if [ ! -e "$SIGN_KEYCHAIN" ]; then
  echo "这台 Mac 上没有发布证书的私钥：把备份的 .p12 放到 ~/Onspec-release-certificate.p12，运行 make release-cert 导入" >&2
  exit 1
fi
# 重启后钥匙串是锁着的
security unlock-keychain -p "$(security find-generic-password -a onspec -s "Onspec release certificate backup" -w)" "$SIGN_KEYCHAIN"
if ! security find-identity -p codesigning "$SIGN_KEYCHAIN" | grep -qF "$SIGN_CERT"; then
  echo "${SIGN_KEYCHAIN} 里的证书和 bundle/release-cert.pem 不是同一张：用错证书，所有用户都要重新授权屏幕录制" >&2
  exit 1
fi

# 应用 $1 是不是用发布证书签的：macOS 按签名要求里的证书指纹认应用
check_release_signature() {
  codesign --verify --strict -R="identifier \"io.github.hold-baby.onspec\" and certificate leaf = H\"${SIGN_CERT}\"" "$1"
}
