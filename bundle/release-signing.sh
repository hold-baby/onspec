# 发布签名用的变量和检查，由 sign-release.sh source（要在仓库根目录、bash 里）。设好 SIGN_CERT（证书指纹）和 SIGN_KEYCHAIN。
# - GitHub 上：RELEASE_CERT_P12（备份的 .p12，base64）和 RELEASE_CERT_PASSWORD 是 `release` Environment 的 secret，
#   导进一个临时钥匙串，机器用完就销毁。
# - 本机（GitHub 用不了时应急）：用 make release-cert 导入的钥匙串，口令在登录钥匙串的「Onspec release certificate backup」这一项。
SIGN_CERT=$(/usr/bin/openssl x509 -in bundle/release-cert.pem -noout -fingerprint -sha1 | sed 's/.*=//; s/://g')

if [ -n "${CI:-}" ]; then
  if [ -z "${RELEASE_CERT_P12:-}" ] || [ -z "${RELEASE_CERT_PASSWORD:-}" ]; then
    echo "没有 RELEASE_CERT_P12 或 RELEASE_CERT_PASSWORD：到仓库 Settings ▸ Environments ▸ release 里设" >&2
    exit 1
  fi
  SIGN_KEYCHAIN="$RUNNER_TEMP/onspec-release.keychain-db"
  (umask 077 && base64 --decode <<<"$RELEASE_CERT_P12" > "$RUNNER_TEMP/release.p12")
  security create-keychain -p "$RELEASE_CERT_PASSWORD" "$SIGN_KEYCHAIN"
  security set-keychain-settings "$SIGN_KEYCHAIN"
  security unlock-keychain -p "$RELEASE_CERT_PASSWORD" "$SIGN_KEYCHAIN"
  security import "$RUNNER_TEMP/release.p12" -k "$SIGN_KEYCHAIN" -P "$RELEASE_CERT_PASSWORD" -T /usr/bin/codesign >/dev/null
  rm "$RUNNER_TEMP/release.p12"
  # 不加分区列表，codesign 会等一个没人能点的授权框
  security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$RELEASE_CERT_PASSWORD" "$SIGN_KEYCHAIN" >/dev/null 2>&1
  # macOS 26 的 codesign 只在搜索列表里找证书，光给 --keychain 会报 no identity found
  security list-keychains -d user -s "$SIGN_KEYCHAIN" "$HOME/Library/Keychains/login.keychain-db"
  unset RELEASE_CERT_P12 RELEASE_CERT_PASSWORD
else
  SIGN_KEYCHAIN="$HOME/Library/Keychains/onspec-release.keychain-db"
  if [ ! -e "$SIGN_KEYCHAIN" ]; then
    echo "这台 Mac 上没有发布证书的私钥：把备份的 .p12 放到 ~/Onspec-release-certificate.p12，运行 make release-cert 导入" >&2
    exit 1
  fi
  # 重启后钥匙串是锁着的
  security unlock-keychain -p "$(security find-generic-password -a onspec -s "Onspec release certificate backup" -w)" "$SIGN_KEYCHAIN"
fi
export SIGN_KEYCHAIN SIGN_CERT

if ! security find-identity -p codesigning "$SIGN_KEYCHAIN" | grep -qF "$SIGN_CERT"; then
  echo "${SIGN_KEYCHAIN} 里的证书和 bundle/release-cert.pem 不是同一张：用错证书，所有用户都要重新授权屏幕录制" >&2
  exit 1
fi

# 应用 $1 是不是用发布证书签的：macOS 按签名要求里的证书指纹认应用
check_release_signature() {
  codesign --verify --strict -R="identifier \"io.github.hold-baby.onspec\" and certificate leaf = H\"${SIGN_CERT}\"" "$1"
}
