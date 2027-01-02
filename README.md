<div align="center">

<img src="bundle/icon/AppIcon-1024.png" alt="Onspec app icon" width="112">

# Onspec: a free screen ruler for Mac

**Something looks 2 pixels off? Measure it on the running app, fix the code, and watch the edge turn green.**

[**Install**](#install) · [Website](https://hold-baby.github.io/onspec/)

Free and open source · 4 MB · macOS 14 or later

English | [简体中文](README.zh-CN.md)

<img src="docs/images/demo-en.webp" alt="A guide on a live web page marks one card as 2pt off in orange; after margin-left is set to 0 in the CSS, its edge turns green" width="100%">

</div>

Onspec is a menu-bar app for front-end developers and UI designers. It lays a transparent sheet over your screen, where you place guides, measure pixels and compare the real interface with the mockup. Everything underneath stays live: keep editing, reloading and clicking.

| Measure | Compare with the mockup | Capture and mark up |
|---|---|---|
| <img src="docs/images/measure-en.webp" alt="Live distances in points from the pointer to the nearest edges" width="100%"> | <img src="docs/images/mockup-en.webp" alt="Difference mode: everything is black except a button that is out of place" width="100%"> | <img src="docs/images/capture-en.webp" alt="A captured card with a red box drawn around the price and the annotation toolbar" width="100%"> |
| Point anywhere to see the distance to the nearest edges | Lay the design on top; what matches goes black, what doesn't lights up | Grab an element, draw on it, then copy, save or pin it |

Looking for a free alternative to PixelSnap or xScope? See how Onspec compares with [PixelSnap](https://hold-baby.github.io/onspec/pixelsnap-alternative) and [xScope](https://hold-baby.github.io/onspec/xscope-alternative).

## Install

The quickest way is to paste this in Terminal:

```bash
curl -fsSL https://hold-baby.github.io/onspec/install.sh | bash
```

It downloads the latest release for your Mac's chip, puts Onspec in Applications and opens it ([read the script](website/install.sh)). Requires macOS 14 or later.

Or use Homebrew ([see the cask](https://github.com/hold-baby/homebrew-tap/blob/main/Casks/onspec.rb)), then open Onspec from Applications:

```bash
brew install --cask hold-baby/tap/onspec
```

Then allow Onspec under System Settings ▸ Privacy & Security ▸ Screen Recording (called *Screen & System Audio Recording* on macOS 15) when it asks.

**Update:** when a new version is out, Onspec shows a notice; choose **Update to Onspec x.y.z** in the menu bar icon's menu and it downloads, checks and installs it, then reopens. Before 0.1.3, or if that fails, run the first command again. Guides and settings are kept. Updates keep the Screen Recording permission, except when updating from 0.1.3 or earlier: those builds had no fixed signature, so you allow it once more, and Onspec opens a window for that. Automatic update checks can be turned off in Settings.

For the first command, options go in front of `bash`: `ONSPEC_VERSION=0.1.0` installs that version, `ONSPEC_INSTALL_DIR=~/Applications` installs somewhere else.

### Without Terminal

Download the DMG for [Apple silicon](https://github.com/hold-baby/onspec/releases/latest/download/Onspec-apple-silicon.dmg) or [Intel](https://github.com/hold-baby/onspec/releases/latest/download/Onspec-intel.dmg) (Apple menu ▸ About This Mac shows Chip on Apple silicon and Processor on Intel), open it and drag Onspec into Applications. Onspec isn't signed with an Apple Developer ID, so macOS blocks an app installed this way the first time you open it:

- **macOS 15 or later:** open Onspec once (macOS says it can't be verified), then go to System Settings ▸ Privacy & Security and click **Open Anyway** near the bottom.
- **macOS 14:** right-click Onspec in Applications, choose **Open**, then click **Open** in the dialog.

## Features

- **Live and click-through**: with the pointer tool, clicks go straight to the app underneath. Onspec only takes the mouse with an editing tool selected, while you hold ⌥, or when the cursor is right on a guide.
- **Guides**: place them by hand or at exact values, duplicate or split them, attach them to a window so they move with it, and save named sets.
- **Measure**: distances to the nearest edges, element sizes, boxes and the gaps between them, in pt, px or mm, with a length scale for zoomed content.
- **Alignment check**: select a guide and edges exactly on it turn green; edges a few pixels off turn orange with the difference.
- **Magnifier and color picker**: 8–24×; copy sRGB colors as HEX, `rgb()`, `hsl()`, SwiftUI, UIKit, AppKit or Compose/Flutter, and check WCAG contrast.
- **Design overlay and pins**: drop a PNG on the toolbar, or pin a capture or the clipboard; change its size and opacity, or press `D` to see the difference from the screen. **Recent Pins** in the menu bar icon's menu reopens the last 20.
- **Grids**: 8pt and 4pt squares, 12-column and 44pt row grids; guides snap to them.
- **Capture**: grab an element, window, screen or any region, draw on it, then copy, save or pin it.
- **Clothesline**: your last 8 captures hang from a rope at the top of the screen. Click one to pin it, right-click to copy it. Turn it off in Settings ▸ Capture & Annotate.
- **Text recognition (OCR)**: English and Chinese, on your Mac with Apple's Vision.
- **On-screen annotations**: shapes, arrows, pen, highlighter, pixelation, text and numbered steps. They last until you quit Onspec.
- **Undo and persistence**: guides, boxes and pinned measurements are saved per display and come back after a restart.
- **Automation**: `onspec://` links and a [Raycast extension](integrations/raycast/README.md).
- **Bilingual UI**: English and Simplified Chinese.

Every tool, shortcut and `onspec://` link is in the [reference](docs/reference.md).

## Privacy

- No analytics, telemetry or accounts. Screen pixels and captures are processed on your Mac and never uploaded.
- The only network access is for updates: release builds periodically fetch `https://hold-baby.github.io/onspec/appcast.json` (a version number, a download page URL and checksums; no usage data is sent), and download the new version from GitHub Releases when you choose to update. Turn off **Check for updates automatically** in Settings to fetch it only when you click **Check Now** there. Builds from source never check.
- Onspec needs Screen Recording only. It doesn't need Accessibility or Input Monitoring.
- Data file: `~/Library/Application Support/Onspec/guides.json`; the last 20 pins and last 8 captures are kept next to it in `pins/` and `line/`; log: `~/Library/Logs/Onspec.log`.

## Build from source

Requirements: macOS 14+, Rust stable and the Xcode command line tools.

```bash
make install    # build and install / upgrade /Applications/Onspec.app, then open it
make dev        # run a debug build with hotkey and click logging
make cert       # once: create a local code-signing certificate in your login keychain
make app        # only build target/release/Onspec.app, for this Mac's chip
make dmg        # build local installers, one per chip: dist/Onspec-<version>-apple-silicon.dmg and -intel.dmg
make release    # maintainers: push the version tag; GitHub Actions builds, signs and publishes it
```

- `make install` quits a running Onspec before replacing it; guides and settings live in your data file and survive upgrades. Install somewhere else with `ONSPEC_INSTALL_DIR=~/Applications make install`.
- With the certificate from `make cert`, macOS recognizes rebuilt apps as the same app and keeps the Screen Recording permission; without it, builds are ad-hoc signed and may need the permission again. The certificate is self-signed and only used locally, so Keychain Access showing it as "not trusted" is expected. It is called "Onspec Local Code Signing"; remove it by deleting it in Keychain Access.
- Builds from source don't check for updates and never touch the network.
- The current version is in Settings ▸ About and on the first line of the log, as `version (commit)`; builds from a dirty tree add `-dirty`.

## Development

```bash
make test       # unit tests
make lint       # cargo fmt --check + clippy (-D warnings)
make i18n-check # find UI strings without an English translation
make site       # serve the website locally at http://127.0.0.1:8787/
make site-check # check the website's internal links and anchors
```

| Path | Contents |
|---|---|
| `src/model/` | Data and logic that call no macOS or UI framework API |
| `src/ruler/` | App state and behavior: tools, input, capture, pins, annotations |
| `src/scene/` | What each display should show, as plain data |
| `src/ui/` | NSH interface: overlay, toolbar, Settings and Welcome windows |
| `src/platform/` | macOS features: screen capture, OCR, hotkeys, menu bar, updates |
| `bundle/` | Packaging, signing and release scripts |
| `website/` | Project website, installer and update feed |
| `docs/` | Reference, Chinese manual and the images on this page |
| `integrations/raycast/` | Raycast extension and script commands |

Code comments and logs are in Simplified Chinese. The [Chinese manual](docs/manual.zh-CN.md) has the most detail, including known limitations; the release process is in the [Chinese README](README.zh-CN.md#发布). Onspec is written in Rust with [NSH](https://nsh.dev), using native AppKit windows and text.

## License

Onspec is licensed under the [Apache License 2.0](LICENSE); see [NOTICE](NOTICE). The app bundles third-party components whose notices ship inside it (`Contents/Resources/THIRD-PARTY-LICENSES.txt`, also under Settings ▸ About), and Lucide icons under the ISC license.

Bug reports and suggestions: [GitHub Issues](https://github.com/hold-baby/onspec/issues).
