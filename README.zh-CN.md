<div align="center">

<img src="bundle/icon/AppIcon-1024.png" alt="Onspec 应用图标" width="112">

# Onspec：免费的 Mac 屏幕标尺

**界面好像差了 2 像素？直接在运行着的应用上量，改完代码，边马上变绿。**

[**安装**](#安装) · [官网](https://hold-baby.github.io/onspec/zh/)

免费开源 · 4 MB · macOS 14 及以上

[English](README.md) | 简体中文

<img src="docs/images/demo-zh.webp" alt="网页上的参考线用橙色标出一张卡片偏了 2pt，把 CSS 里的 margin-left 改成 0 后，边变成绿色" width="100%">

</div>

Onspec 是给前端和 UI 设计师用的菜单栏应用。它在屏幕上盖一层透明的尺，用来放参考线、量像素、拿设计稿和实现做走查。下面的界面一直是活的，照常改代码、刷新、点击。

| 测距 | 比设计稿 | 截图和标注 |
|---|---|---|
| <img src="docs/images/measure-zh.webp" alt="从光标到四周最近边缘的实时距离" width="100%"> | <img src="docs/images/mockup-zh.webp" alt="差异模式：画面全黑，只有位置不对的按钮亮着" width="100%"> | <img src="docs/images/capture-zh.webp" alt="截下的卡片上用红框圈出价格，下面是标注工具条" width="100%"> |
| 指到哪里，就显示离最近的边有多远 | 把设计稿盖上去，一样的地方变黑，不一样的亮出来 | 截下一个元素，画上标注，复制、保存或钉在屏幕上 |

在找 PixelSnap 或 xScope 的免费替代？看 Onspec 和 [PixelSnap](https://hold-baby.github.io/onspec/zh/pixelsnap-alternative)、[xScope](https://hold-baby.github.io/onspec/zh/xscope-alternative) 的对比。

## 安装

最快的办法是在终端里粘贴这一行：

```bash
curl -fsSL https://hold-baby.github.io/onspec/install.sh | bash
```

它下载这台 Mac 的芯片对应的最新版本，把 Onspec 装进「应用程序」并打开（[脚本内容](website/install.sh)）。需要 macOS 14+。

也可以用 Homebrew 安装（[cask 内容](https://github.com/hold-baby/homebrew-tap/blob/main/Casks/onspec.rb)），装完从「应用程序」打开 Onspec：

```bash
brew install --cask hold-baby/tap/onspec
```

之后按提示在 系统设置 ▸ 隐私与安全性 ▸ 屏幕录制（macOS 15 叫「屏幕与系统录音」）里打开 Onspec。

**升级**：有新版时 Onspec 会弹提示，点菜单栏图标 › 更新到 Onspec x.y.z，它会自己下载、校验、替换并重新打开；0.1.3 之前的版本，或者自动更新不成时，再跑一次第一条命令即可。参考线和设置都保留（设置里可以关掉自动检查更新）。升级会保留屏幕录制授权；只有从 0.1.3 及更早的版本升上来时要重新授权一次（那些版本没有固定签名），Onspec 会打开欢迎窗带你去。用命令升级后没反应时，在系统设置里删掉 Onspec 再重新允许。

第一条命令可以带选项，写在 `bash` 前面：`ONSPEC_VERSION=0.1.0` 装指定版本，`ONSPEC_INSTALL_DIR=~/Applications` 装到别处。

### 不用终端

下载对应芯片的 DMG：[Apple 芯片](https://github.com/hold-baby/onspec/releases/latest/download/Onspec-apple-silicon.dmg) 或 [Intel](https://github.com/hold-baby/onspec/releases/latest/download/Onspec-intel.dmg)（看 苹果菜单 ▸ 关于本机：写着「芯片」的是 Apple 芯片，写着「处理器」的是 Intel），打开后把 Onspec 拖进「应用程序」。安装包没有 Apple Developer ID 签名，这样装的第一次打开会被 macOS 拦下：

- macOS 15 及以上：先双击打开一次（会提示无法验证），再到 系统设置 ▸ 隐私与安全性，在下面点「仍要打开」。
- macOS 14：在「应用程序」里右键 Onspec ▸ 打开，在弹窗里再点「打开」。

## 功能

- **实时、不挡操作**：线下面是活的界面，不是截图。指针工具下点击直接落到下面的应用；只有选了编辑工具、按住 ⌥、或光标贴近已有线时才接管。
- **参考线**：手动放，或按数值放、按偏移复制、等分；能跟着窗口走，也能按名字存成方案。
- **测距**：量到最近边缘的距离、元素宽高、测量框和框之间的间距。单位有 pt / px / mm，量缩放显示的内容时可以按比例换算。
- **对齐检查**：选中一条线，正好对齐的边标绿，差几个像素的标橙并写出差值。
- **放大镜和取色**：8–24 倍；颜色是与 CSS、Figma 一致的 sRGB 值，可复制成 HEX / `rgb()` / `hsl()` / SwiftUI / UIKit / AppKit / Compose（Flutter 同写法），还能看 WCAG 对比度。
- **设计稿叠加和钉图**：把 PNG 拖到工具栏，或把截图、剪贴板内容钉在屏幕上；调大小和透明度，按 `D` 看和实现的差异。菜单栏图标 ›「最近钉图」可以重新打开最近 20 张。
- **网格**：8pt / 4pt 方格、12 列栅格、44pt 行栅格，参考线会吸附。
- **截图**：选元素、窗口、整屏或任意区域，画上标注后复制、保存或钉住。
- **晾衣绳**：最近 8 张截图挂在屏幕顶部的绳上。点一下放大到原尺寸，往下扯可以放到想要的地方，右键复制，悬停点 ✕ 摘掉；拖绳子换位置，右键绳子隐藏，点绳尾的木扣收拢。不想要就在 设置 ▸ 截图与标注 里关掉。
- **识别文字**：用系统自带的 Vision 在本机识别中英文。
- **屏幕标注**：形状、箭头、画笔、马赛克、文字、序号直接画在屏幕上。
- **撤销和存档**：⌘Z / ⇧⌘Z；参考线、测量框、固定标注重启后都还在。
- **自动化**：`onspec://` 链接和 [Raycast 扩展](integrations/raycast/README.md)。

每个工具、快捷键、`onspec://` 链接的详细用法，以及权限说明和已知限制，见[使用手册](docs/manual.zh-CN.md)。

## 隐私

- 没有统计、遥测、账号，屏幕像素和截图只在本机处理，不上传。最近 8 张截图和 20 个钉图留在 `~/Library/Application Support/Onspec/` 的 `line/` 和 `pins/` 里，旧的自动删掉（还钉在屏幕上的除外）。
- 只为更新联网：GitHub Releases 的安装包会定时读 `https://hold-baby.github.io/onspec/appcast.json`（只有版本号、下载页地址和安装包校验值，请求里不带任何使用数据），点了更新才从 GitHub Releases 下载新版；设置里关掉「自动检查更新」后只在点设置里的「检查更新」时读。自己构建的版本不联网。

## 从源码构建

需要 macOS 14+ 和 Rust stable（Xcode 命令行工具）。

```bash
make cert       # 只需一次：在登录钥匙串里建本机代码签名证书
make install    # 打包并安装 / 升级到 /Applications，装完自动打开
make dev        # 调试运行，带快捷键/点击日志
make app        # 只打包 target/release/Onspec.app，不安装（只编本机芯片）
make dmg        # 出本机安装包，每种芯片一个：dist/Onspec-<版本>-apple-silicon.dmg、-intel.dmg
make release    # 维护者发布：打 tag 推上去，GitHub 上打包、签名、发布（见下面「发布」）
```

自己构建的版本不检查更新（不编进更新地址，完全不联网）。

**升级**：拉到新代码后再跑一次 `make install`。它会先打包，再退出正在运行的 Onspec，装到 /Applications/Onspec.app 后重新打开；参考线、设置存在存档里，不受影响。

- 装到别处：`ONSPEC_INSTALL_DIR=~/Applications make install`。
- 当前版本：设置 ▸ 关于，或日志第一行，格式是「版本号 (提交号)」；工作区有未提交改动时打包，提交号后面会带 `-dirty`。
- 签名：有 `make cert` 建的证书时，系统按「bundle id + 证书」认应用，升级后屏幕录制授权保留；没有证书就退回 ad-hoc 签名，每次升级都可能要重新授权。
- 证书是自签名的，只在本机用，钥匙串里显示「不受信任」是正常的，不影响签名。
- 证书叫「Onspec Local Code Signing」。删除证书：在「钥匙串访问」里删掉它。

### 发布

打包、签名、上传都在 GitHub 上做（`.github/workflows/release.yml`），不依赖某一台 Mac：

1. `Cargo.toml` 升版本号，两份 `website/changelog.html` 写好这一版，`website/appcast.json` 的 `notes` 改成这一版的说明，推到 main。
2. 在任意一台电脑上 `make release`，或者在 GitHub 上给 main 建 `v<版本>` tag。
3. 检查和两种芯片的打包都通过后，到这次运行的页面批准 `release`，它才会签名、发布、更新官网。

GitHub 的 macOS 机器紧张时，任务可能排不到机器被取消，会自动重跑，最多 4 次；签名任务重跑后要重新批准。

想先试一遍：`make release-rehearsal` 推一个 `v<版本>-test.<n>` tag，同样打包、签名，但不发出去，安装包在那次运行的 Artifacts 里。

发布证书的私钥是 `release` 这个 Environment 的 secret（`RELEASE_CERT_P12`、`RELEASE_CERT_PASSWORD`），只有 `v*` tag 能用，每次都要批准。GitHub 上存进去就读不出来，所以另外要有一份备份；证书丢了只能换新的，所有用户都要重新授权一次屏幕录制。

## 开发

```bash
make test       # 单元测试
make lint       # fmt + clippy（-D warnings）
make i18n-check # 有没有没翻译的界面文案
make site       # 本地打开官网
make site-check # 官网站内链接
```

| 路径 | 内容 |
|---|---|
| `src/model/` | 不调用 macOS 接口、不碰界面框架的数据与逻辑 |
| `src/ruler/` | 应用状态和行为：工具、输入、截图、钉图、标注 |
| `src/scene/` | 每块屏要画什么，纯数据 |
| `src/ui/` | NSH 界面：覆盖层、工具栏、设置窗、欢迎窗 |
| `src/platform/` | macOS 能力：截屏、识别文字、快捷键、菜单栏、更新 |
| `bundle/` | 打包、签名、发布脚本 |
| `website/` | 官网、安装脚本、更新信息 |
| `docs/` | 使用手册、英文参考和本页的图片 |
| `integrations/raycast/` | Raycast 扩展和脚本命令 |

Onspec 用 Rust 和 [NSH](https://nsh.dev) 编写，窗口和文字都是 AppKit 原生的。

## 许可

[Apache License 2.0](LICENSE)，版权声明见 [NOTICE](NOTICE)。.app 里带着第三方组件的许可声明（`Contents/Resources/THIRD-PARTY-LICENSES.txt`，设置 › 关于）；内嵌的 Lucide 图标为 ISC 许可。

问题和建议请提到 [GitHub Issues](https://github.com/hold-baby/onspec/issues)。
