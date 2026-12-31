# Onspec

English | [简体中文](README.zh-CN.md)

A free, open-source macOS menu-bar screen ruler: guides, measurements, color picking, design overlays and annotated screenshots on top of whatever is on your screen. Written in Rust with [NSH](https://nsh.dev), using native AppKit windows and text.

Onspec puts a transparent, always-on-top overlay across all your displays. Drop horizontal and vertical guides, measure distances, and check whether the UI under them lines up — on the live interface, not a screenshot, so guides stay put while you edit code, hot-reload or drag windows.

## Install

Paste this in Terminal:

```bash
curl -fsSL https://hold-baby.github.io/onspec/install.sh | bash
```

It downloads the latest release for your Mac's chip, puts Onspec in Applications and opens it ([read the script](website/install.sh)). Requires macOS 14 or later.

Then allow Onspec under System Settings ▸ Privacy & Security ▸ Screen Recording (called *Screen & System Audio Recording* on macOS 15) when it asks.

**Update:** when a new version is out, Onspec shows a notice; choose **Update to Onspec x.y.z** in the menu bar icon's menu and it downloads, checks and installs it, then reopens. Before 0.1.3, or if that fails, run the same line again. Guides and settings are kept. Updates keep the Screen Recording permission, except when updating from 0.1.3 or earlier: those builds had no fixed signature, so you allow it once more, and Onspec opens a window for that. Automatic update checks can be turned off in Settings.

Options go in front of `bash`: `ONSPEC_VERSION=0.1.0` installs that version, `ONSPEC_INSTALL_DIR=~/Applications` installs somewhere else.

### Without Terminal

Download the DMG for [Apple silicon](https://github.com/hold-baby/onspec/releases/latest/download/Onspec-apple-silicon.dmg) or [Intel](https://github.com/hold-baby/onspec/releases/latest/download/Onspec-intel.dmg) (Apple menu ▸ About This Mac shows Chip on Apple silicon and Processor on Intel), open it and drag Onspec into Applications. Onspec isn't signed with an Apple Developer ID, so macOS blocks an app installed this way the first time you open it:

- **macOS 15 or later:** open Onspec once (macOS says it can't be verified), then go to System Settings ▸ Privacy & Security and click **Open Anyway** near the bottom.
- **macOS 14:** right-click Onspec in Applications, choose **Open**, then click **Open** in the dialog.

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

## Tools

| Tool | Key | Click |
|---|---|---|
| Pointer (click-through) | `Esc` | Apps underneath get the mouse; hold ⌥ to place a guide, drag a guide when on it. To leave ⌥ to other apps, turn this off in Settings ▸ Measurement (it still works while capturing) |
| Vertical / horizontal guide | `V` / `H` | Place a guide (⇧ for the other direction); keep holding to drag it into place; landing on an existing guide selects it instead of stacking a second one; `Esc` mid-drag puts it back. Right-click either button to change the color of every guide (also in Settings ▸ Measurement) |
| Box | `B` | Drag to measure a box that snaps to pixel edges; drag inside to move, edges or corners to resize; `Esc` mid-drag puts it back; arrow keys keep it on screen |
| Measure | `M` | Live distances; click to pin; ⇧-click for the element box; ⌥-click for guides on its edges (skips edges that already have a guide or sit on the screen border; needs Screen Recording) |
| Annotate | `N` (global ⌃⌥A) | Draw shapes, arrows, text and pixelation on the screen; `1`–`9` pick the kind; scroll changes the weight, ⌥-scroll the opacity, ⇧-scroll the corners of a rectangle; ⌘⌫ clears all annotations |
| Design overlay | `O` | Drag the design, also to another display; hold ⌥ to place a guide; clicks outside it go to the app underneath and return to the pointer; hover the image for its move and ✕ close buttons; arrow keys nudge; scroll zooms, ⌥-scroll or `1`–`9` / `0` set opacity; `D` difference mode; `S` switches @1x/@2x/@3x; ⌘C copies, ⌘S saves, ⌘O recognizes text |

Tool keys and single-key shortcuts only apply while an editing tool is active; switching to another app with ⌘Tab drops back to the pointer so your typing isn't swallowed.

## Shortcuts

Global hotkeys can be changed in Settings ▸ Shortcuts, which also lists every shortcut. On a Mac keyboard the F keys control brightness and volume by default: hold `fn`, use the second key listed, or turn on “Use F1, F2, etc. keys as standard function keys” in System Settings ▸ Keyboard ▸ Keyboard Shortcuts ▸ Function Keys. The second keys work until you rebind the action.

| Keys | Action |
|---|---|
| `⌃⌥L` | Show / hide all guides and annotations |
| `⌃⌥E` | Pointer ↔ last editing tool |
| `⌃⌥A` | Pointer ↔ Annotate |
| `F1` / `⌃⌥S` | Enter / leave capture mode |
| `⇧F1` | Quick capture: save the display under the cursor to a file |
| `⌃⌥⇧S` | Capture the previous region again |
| `F4` / `⌃⌥T` | Recognize text in a region |
| `⇧F4` | Recognize text in a region and copy it |
| `F3` | Pin the image or text on the clipboard |
| `⇧F3` / `⌃⌥O` | Show / hide the pin or design overlay |
| `⌃⌥Z` | Magnifier on / off |
| `⌃⌥G` | Cycle grids |
| `⌃⌥U` / `⌃⌥⇧U` | Cycle units / length scale |
| `⌃⌥W` | Attach guides to the window under the cursor / detach |
| `⌃⌥P` / `⌃⌥R` / `⌃⌥M` | Place a guide at a value / duplicate at an offset / split between guides |
| `⌃⌥N` / `⌃⌥⇧N` | Guide sets / next guide set |
| `⌃⌥⌫` | Clear guides, boxes and annotations (⌘Z undoes; locked guides are kept) |
| `⌃⌥Q` | Quit |
| `Tab` | Cycle editing tools |
| `Z` | Magnifier on / off (editing tools and capture mode) |
| `⌘⌫` | Clear annotations in the Annotate tool; guides, boxes and annotations in the others |
| `⌘C` / `⇧⌘C` | Copy the last measurement / the color under the magnifier |
| `⇧C` / `C` | Switch color format / remember a color for contrast |
| `⌘Z` / `⇧⌘Z` | Undo / redo |
| `⌘L` | Lock / unlock the magnifier |
| Hold `⌘` | Temporarily invert snapping |
| Double-click / right-click | Delete a guide, box or pinned measurement |

In capture mode:

| Keys | Action |
|---|---|
| Scroll / `Tab` | Larger or smaller target under the cursor |
| `Return` / double-click | Confirm: copy, and save as set in Settings (⌥Return for padding); with nothing selected, capture the highlighted target |
| `⌘C` / `⌘S` | Copy only / save a file |
| `⌘T` / middle-click | Pin on screen |
| `⌘O` or `T` / `⇧⌘C` | Recognize text / recognize and copy it |
| `⌘A` / `R` | Select the full screen / the last region |
| `⌘R` | Type the size of the area |
| Arrow keys / `W` `A` `S` `D` | Move the area by one pixel (⇧ 10pt) |
| `1`–`9` | Rectangle, ellipse, line, arrow, pen, highlighter, pixelate, text, number |
| `⌘Z` / `⇧⌘Z` / `⌘⌫` | Undo / redo / clear the drawings |
| `⌥`-click / `⌥`-drag | Click to place a guide (⇧ for a horizontal one); drag to select a region from its center. On an existing guide, drag moves it and double-click deletes it. Guides, boxes and annotations on screen are included; press ⌃⌥L before capturing to leave them out |
| `C` | Copy the color under the cursor (before selecting an area) |
| Right-click | Step back: stop drawing, pick another area, leave |
| `Esc` | Undo the drag in progress, stop drawing, then leave (⌘W / ⌘Q leave at once) |

## Automation

Onspec registers `onspec://` links, so Raycast, Alfred, Shortcuts (Open URL), Keyboard Maestro and Terminal can drive it. Opening a link launches Onspec if it isn't running.

| Link | Action | Shortcut |
|---|---|---|
| `onspec://capture` | Enter capture mode | F1 / ⌃⌥S |
| `onspec://capture-text` | Recognize text | F4 / ⌃⌥T |
| `onspec://capture-text-copy` | Recognize text and copy it | ⇧F4 |
| `onspec://capture-previous` | Capture the previous region again | ⌃⌥⇧S |
| `onspec://quick-capture` | Save the display under the cursor to a file | ⇧F1 |
| `onspec://toggle` | Show / hide all guides and annotations | ⌃⌥L |
| `onspec://tool/<name>` | Switch tool: `pointer` `vertical` `horizontal` `box` `measure` `annotate` `overlay` | Esc / V / H / B / M / N / O |
| `onspec://toggle-edit` | Pointer ↔ last editing tool | ⌃⌥E |
| `onspec://design` | Show / hide the pin or design overlay | ⇧F3 / ⌃⌥O |
| `onspec://magnifier` | Magnifier on / off | ⌃⌥Z |
| `onspec://grid` | Cycle grids | ⌃⌥G |
| `onspec://unit` | Cycle units | ⌃⌥U |
| `onspec://length-scale` | Cycle length scale | ⌃⌥⇧U |
| `onspec://bind-window` | Attach guides to the window under the cursor / detach | ⌃⌥W |
| `onspec://place` | Place a guide at a value (asks for it) | ⌃⌥P |
| `onspec://duplicate` | Duplicate the selected guide at an offset (asks for it) | ⌃⌥R |
| `onspec://split` | Split between two parallel guides (asks for it) | ⌃⌥M |
| `onspec://schemes` | Guide sets | ⌃⌥N |
| `onspec://next-scheme` | Next guide set | ⌃⌥⇧N |
| `onspec://overlay?path=<URL-encoded absolute path>` | Overlay this PNG / JPEG as the design | Drop on the toolbar |
| `onspec://overlay-clipboard` | Pin the image or text on the clipboard | F3 |
| `onspec://settings` | Open Settings | — |
| `onspec://clear` | Clear guides, boxes and annotations, after confirming (⌘Z undoes; locked guides are kept) | ⌃⌥⌫ |
| `onspec://quit` | Quit (saves first); asks first when there are annotations or a capture in progress, since annotations aren't saved | ⌃⌥Q |

```bash
open -g "onspec://capture"
```

`-g` keeps Onspec in the background. Unknown links only show a message. Any web page can open `onspec://` links (after the browser asks), so clearing asks for confirmation inside Onspec, and links only save captures to the folder set in Settings. For Raycast, see [`integrations/raycast/`](integrations/raycast/README.md): an extension with one command per feature, or dependency-free script commands.

## Privacy

- No analytics, telemetry or accounts. Screen pixels and captures are processed on your Mac and never uploaded.
- The only network access is for updates: release builds periodically fetch `https://hold-baby.github.io/onspec/appcast.json` (a version number, a download page URL and checksums; no usage data is sent), and download the new version from GitHub Releases when you choose to update. Turn off **Check for updates automatically** in Settings to fetch it only when you click **Check Now** there. Builds from source never check.
- Onspec needs Screen Recording only. It doesn't need Accessibility or Input Monitoring.
- Data file: `~/Library/Application Support/Onspec/guides.json`; the last 20 pins and last 8 captures are kept next to it in `pins/` and `line/`; log: `~/Library/Logs/Onspec.log`.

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
| `integrations/raycast/` | Raycast extension and script commands |

Code comments and logs are in Simplified Chinese. The [Chinese README](README.zh-CN.md) is the detailed manual, including known limitations and the release process.

## License

Onspec is licensed under the [Apache License 2.0](LICENSE); see [NOTICE](NOTICE). The app bundles third-party components whose notices ship inside it (`Contents/Resources/THIRD-PARTY-LICENSES.txt`, also under Settings ▸ About), and Lucide icons under the ISC license.

Bug reports and suggestions: [GitHub Issues](https://github.com/hold-baby/onspec/issues).
