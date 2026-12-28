# Onspec × Raycast

在 Raycast 里调用 Onspec。两种用法，任选其一，也可以都装：

| | Script Commands（`script-commands/`） | 扩展（`extension/`） |
| --- | --- | --- |
| 依赖 | 无，macOS 自带的 bash | Node.js ≥ 22.22.2 + npm（只在开发 / 构建时需要） |
| 安装 | Raycast 里加一个目录 | `npm install && npm run dev` 导入开发模式 |
| 叠加设计稿 | 输入图片的绝对路径 | 直接用 Finder 里选中的图片 |
| 没装 Onspec | 失败提示 | 提示 + 「Open Download Page」按钮 |

两者都只是把下面的 `onspec://` 链接交给 Onspec，命令一律是 `open -g "<链接>"`：`-g` 不把 Onspec 拉到前台，你正在看的应用保持在最前。

## 命令

每个 Onspec 功能一条独立命令，都能在 Raycast 里单独搜到、单独绑热键。扩展命令和脚本命令一一对应，都由 `generate.py` 按 `commands.json` 生成：加命令只改 `commands.json`，再运行 `python3 integrations/raycast/generate.py`（`--check` 只检查生成物有没有过期）。`name` 是 Raycast 认命令的 id，改了会丢掉绑好的热键，只加不改。

<!-- commands:start -->

| Raycast 命令            | 搜索关键词                                            | 链接                                          | 脚本命令                            |
| ----------------------- | ----------------------------------------------------- | --------------------------------------------- | ----------------------------------- |
| Capture Area            | screenshot、capture、截图、截屏、区域截图             | `onspec://capture`                            | `onspec-capture-area.sh`            |
| Capture Text            | ocr、text、识别文字、文字识别、提取文字               | `onspec://capture-text`                       | `onspec-capture-text.sh`            |
| Capture Previous Area   | screenshot、repeat、再截、重复截图、上次区域          | `onspec://capture-previous`                   | `onspec-capture-previous.sh`        |
| Capture Text and Copy   | ocr、text、copy、识别并复制、文字识别、提取文字       | `onspec://capture-text-copy`                  | `onspec-capture-text-copy.sh`       |
| Quick Capture           | screenshot、full screen、快速截图、整屏、全屏截图     | `onspec://quick-capture`                      | `onspec-quick-capture.sh`           |
| Pointer                 | pointer、click-through、指针、穿透                    | `onspec://tool/pointer`                       | `onspec-tool-pointer.sh`            |
| Vertical Guide          | guide、vertical、竖线、放线、参考线                   | `onspec://tool/vertical`                      | `onspec-tool-vertical.sh`           |
| Horizontal Guide        | guide、horizontal、横线、放线、参考线                 | `onspec://tool/horizontal`                    | `onspec-tool-horizontal.sh`         |
| Box Measure             | box、measure、框选、测量框、尺寸                      | `onspec://tool/box`                           | `onspec-tool-box.sh`                |
| Measure                 | measure、distance、测距、距离、间距                   | `onspec://tool/measure`                       | `onspec-tool-measure.sh`            |
| Annotate                | annotate、draw、标注、画、箭头                        | `onspec://tool/annotate`                      | `onspec-tool-annotate.sh`           |
| Design Overlay Tool     | overlay、design、叠加工具、设计稿、对齐               | `onspec://tool/overlay`                       | `onspec-tool-overlay.sh`            |
| Toggle Editing Tool     | edit、toggle、编辑工具、切换、指针                    | `onspec://toggle-edit`                        | `onspec-toggle-edit.sh`             |
| Show or Hide Guides     | guides、hide、show、参考线、显示、隐藏                | `onspec://toggle`                             | `onspec-toggle-markup.sh`           |
| Show or Hide Design     | design、overlay、设计稿、显示、隐藏                   | `onspec://design`                             | `onspec-toggle-design.sh`           |
| Cycle Grid              | grid、网格、栅格                                      | `onspec://grid`                               | `onspec-cycle-grid.sh`              |
| Cycle Units             | units、pt、px、mm、单位                               | `onspec://unit`                               | `onspec-cycle-units.sh`             |
| Cycle Length Scale      | scale、zoom、长度缩放、缩放、倍率                     | `onspec://length-scale`                       | `onspec-cycle-length-scale.sh`      |
| Toggle Magnifier        | magnifier、loupe、zoom、放大镜                        | `onspec://magnifier`                          | `onspec-toggle-magnifier.sh`        |
| Attach Guides to Window | window、attach、贴到窗口、跟随窗口、参考线            | `onspec://bind-window`                        | `onspec-bind-window.sh`             |
| Place Guide at Value    | guide、position、数值放线、精确放线、放线             | `onspec://place`                              | `onspec-place-guide.sh`             |
| Duplicate Guide         | guide、duplicate、复制参考线、偏移、复制              | `onspec://duplicate`                          | `onspec-duplicate-guide.sh`         |
| Split Between Guides    | guide、split、等分、中线、均分                        | `onspec://split`                              | `onspec-split-guides.sh`            |
| Guide Sets              | guide、sets、参考线方案、方案、保存                   | `onspec://schemes`                            | `onspec-guide-sets.sh`              |
| Next Guide Set          | guide、next、下一个方案、切换方案                     | `onspec://next-scheme`                        | `onspec-next-guide-set.sh`          |
| Overlay Selected Image  | overlay、design、finder、设计稿、叠加                 | Finder 选中的图片 → `onspec://overlay?path=…` | `onspec-overlay-image.sh`           |
| Overlay Clipboard Image | overlay、clipboard、paste、粘贴设计稿、剪贴板、设计稿 | `onspec://overlay-clipboard`                  | `onspec-overlay-clipboard-image.sh` |
| Open Settings           | settings、preferences、设置、快捷键                   | `onspec://settings`                           | `onspec-open-settings.sh`           |
| Clear All               | clear、reset、清空、全部清除                          | `onspec://clear`                              | `onspec-clear-all.sh`               |
| Quit Onspec             | quit、退出                                            | `onspec://quit`                               | `onspec-quit-onspec.sh`             |

<!-- commands:end -->

「Clear All」由 Onspec 先弹确认框再清空（清空后仍可 ⌘Z）；「Place Guide at Value」「Duplicate Guide」「Split Between Guides」「Guide Sets」会弹 Onspec 的输入框；「Attach Guides to Window」作用于光标下的窗口。

`path` 要做百分号编码：空格写 `%20`，`+` 必须写 `%2B`（解析器会把裸 `+` 当成空格），`&` `#` `%` 等也要编码，中文按 UTF-8 编码；`/` 编不编码都行。终端里也能直接试：

```bash
open -g "onspec://capture"
open -g "onspec://overlay?path=%2FUsers%2Fyou%2FDesktop%2Fhome%20v2.png"
```

## 用法一：Script Commands

1. Raycast 设置（⌘,）› Extensions › `+` › **Add Script Directory**，选 `integrations/raycast/script-commands` 这个目录。
2. 在 Raycast 里搜 `Onspec` 就能看到全部命令；在 Extensions 里选中某条命令可以给它绑热键。

说明：

- 脚本之间互不依赖，可以单独拷走（图标是相对路径 `images/onspec.png`，要连 `images/` 一起拷）；开头用 `mdfind "kMDItemCFBundleIdentifier == 'io.github.hold-baby.onspec'"` 检查有没有装 Onspec（关了 Spotlight 索引会误报「没装」）。
- 模式都是 `silent`：成功时不弹任何东西；失败（没装、路径不对）时退出码 1，Raycast 显示失败提示。
- **Overlay Image** 接受绝对路径或 `~/` 开头的路径，只认 `.png` `.jpg` `.jpeg`；路径编码用纯 bash 完成，不依赖 python。

## 用法二：Raycast 扩展（推荐，不用上架）

只需导入一次：

```bash
cd integrations/raycast/extension
nvm use 24    # ray 命令行要求 Node.js ≥ 22.22.2
npm install
npm run dev   # 构建并导入 Raycast 开发模式；看到 ready 后 Ctrl-C，命令会一直留在 Raycast 里
```

之后在 Raycast 里：

- 搜 `截图`、`Capture Area` 或 `onspec`，回车就进入 Onspec 截图模式。每条命令都带中英文关键词（`识别文字`、`再截`、`参考线`、`设计稿`、`设置`…）。
- 绑快捷键或别名：Raycast 设置（⌘,）› Extensions › Onspec › 选中命令 › Hotkey / Alias。
- 从 Raycast 外面用 deeplink（`raycast://extensions/onspec/onspec/capture-area`）调用时，Raycast 会先弹「Request to open …」确认框，这是 Raycast 的保护；在 Raycast 里搜索或按 Raycast 热键执行不会弹。
- 想去掉：Raycast 里选中任一 Onspec 命令 › ⌘K › Remove Extension。

版本：`@raycast/api` 锁在 `^1.104.25`（1.x 线上最新），和 Raycast 1.104 应用配套。2.x 是给新版 Raycast 的，旧版应用上不保证能用；以后要上架商店（商店要求最新 API）时再升。
- 只想检查能不能构建：`npx ray build -e dist -o /tmp/onspec-raycast-build`。注意 `npm run build`（官方模板的 `ray build -e dist`）默认输出到 `~/.config/raycast/extensions/onspec`，也就是装进了本机 Raycast。
- `npm run lint`、`npm run typecheck` 分别跑 Raycast 的 lint（含 ESLint + Prettier + manifest 校验）和 `tsc --noEmit`。
- `node_modules/`、`dist/`、`raycast-env.d.ts`（构建时生成）都在 `.gitignore` 里；`package-lock.json` 要提交，商店构建用它锁版本。

## 上架 Raycast Store（还没做，是单独的一步）

上架是对外发布，需要另外确认后再做。需要准备：

1. **author**：`package.json` 里的 `author` 是占位的 `onspec`，提交前改成你的 Raycast 账号名（`ray lint` 会去 Raycast 查这个账号，查不到报 `Invalid author … 404`）。Raycast 按 author + name 认扩展：改了 author，本地已导入的扩展会变成另一个扩展，原来给命令设的快捷键和别名要重新设。
2. **截图**：`extension/metadata/` 下放 3–6 张 2000×1250 的 PNG。
3. **PR**：把 `extension/` 拷到 fork 的 `raycast/extensions` 仓库 `extensions/onspec/`，`npm run build` 和 `npm run lint` 通过后提 PR（扩展目录里的 `npm run publish` 会用 GitHub 授权自动开这个 PR，同样属于对外动作）。
4. Onspec 发布带 URL scheme 的版本之后再提交，否则审核时命令不起作用。

官方要求见 <https://developers.raycast.com/basics/prepare-an-extension-for-store>。
