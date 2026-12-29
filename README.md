# Onspec

English | [简体中文](README.zh-CN.md)

A free, open-source macOS menu-bar screen ruler: guides, measurements, color picking, design overlays and annotated screenshots on top of whatever is on your screen. Pure Rust on [NSH](https://crates.io/crates/nsh-core) 0.11.0 (pinned) with its AppKit backend: native windows and text.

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
make release    # maintainers: build both DMGs, bump website/appcast.json, tag and publish to GitHub Releases
```

- `make install` quits a running Onspec before replacing it; guides and settings live in your data file and survive upgrades. Install somewhere else with `ONSPEC_INSTALL_DIR=~/Applications make install`.
- With the certificate from `make cert`, macOS recognizes rebuilt apps as the same app and keeps the Screen Recording permission; without it, builds are ad-hoc signed and may need the permission again. The certificate is self-signed and only used locally, so Keychain Access showing it as "not trusted" is expected. It is called "Onspec Local Code Signing"; remove it by deleting it in Keychain Access.
- Builds from source don't check for updates and never touch the network.
- The current version is in Settings ▸ About and on the first line of the log, as `version (commit)`; builds from a dirty tree add `-dirty`.

## Features

- **Live and click-through**: with the pointer tool, clicks go straight to the app underneath. Onspec only takes the mouse with an editing tool selected, while you hold ⌥, or when the cursor is right on a guide.
- **Floating toolbar**: drag it, flip it horizontal or vertical, collapse it; ✕ hides it (hotkeys and `onspec://` links keep working). Bring it back from the menu bar icon ▸ Show Toolbar or by opening Onspec again.
- **Measure**: distances from the cursor to the nearest edges in all four directions; click to pin a measurement, ⇧-click to measure a whole element, ⌥-click to put guides on its edges; drag boxes to measure width × height; select a box and hover another to see the gap or padding between them.
- **Magnifier**: follows the cursor or docks by the toolbar, 8–24×, shows coordinates and color; `Z` (⌃⌥Z from anywhere) or its toolbar button turns it off and on, right-clicking the button docks it. It hides by itself in the Annotate and Design overlay tools and once a capture area is selected. ⌘L locks it, arrow keys move the cursor by one physical pixel (0.5pt on Retina).
- **Color picker**: sRGB values that match CSS and Figma; copy as HEX, `rgb()`, `hsl()`, SwiftUI, UIKit, AppKit or Compose/Flutter; `C` remembers a color and shows the WCAG contrast ratio against another.
- **Guides that follow windows**: ⌃⌥W attaches guides to the window under the cursor, so they move with it.
- **Exact guides**: ⌃⌥P places a guide at a typed position, ⌃⌥R duplicates the selected guide at an offset, ⌃⌥M splits the space between two guides; ⌃⌥N saves named guide sets.
- **Alignment check**: select a guide and edges exactly on it turn green; edges a few pixels off turn orange with the difference.
- **Units and scale**: pt, px and mm (from the display's reported physical size); a length scale (@2x, @3x, 75%, 50%) reports sizes of zoomed content in its own units.
- **Design overlay**: drop a PNG on the toolbar, pin a capture with ⌘T, or press F3 to pin the image or text on the clipboard; `@2x`/`@3x` file names set the scale; scroll to zoom, ⌥-scroll or the `−` `+` buttons beside the image for opacity, nudge it, and press `D` for difference mode. `Esc`, a double-click or ⌘W closes a pin. Any number of pins can be on screen at once; opening another design file replaces the previous one and leaves pins alone.
- **Grids**: 8pt and 4pt squares, 12-column and 44pt row grids, also inside a selected box; guides snap to grid lines.
- **Capture**: F1 (or ⌃⌥S) freezes the screen and highlights the element, window or screen under the cursor, or drag any region with edge snapping; draw shapes, arrows, pixelation, text and numbered steps with `1`–`9`; copy, save, or pin it as a design overlay. ⇧F1 saves the display under the cursor straight to a file, ⌃⌥⇧S captures the previous region again.
- **Recent Pins**: Open **Recent Pins** from the Onspec menu bar icon to reopen any of the last 20 pins on the current display. They are kept in `~/Library/Application Support/Onspec/pins/`.
- **Clothesline**: every capture (copied, saved or pinned) lifts off the screen as a small print, flies up and is clipped to a rope at the top: the last 8, kept across restarts. Move the cursor along the rope to magnify the prints; the size and time are written on the one you point at. Click one and it grows onto the screen at full size, or pull until the clip pops and drop it where you want, as many as you like; right-click to copy the original; hover for ✕ to take it down. Drag the rope to move it, even to another display (drop it near the top center to put it back); right-click the rope to hide it, and bring it back in Settings ▸ Capture & Annotate. The wooden bead at the end of the rope gathers the prints into a small stack; click the stack to spread them out again. With **Reduce Motion** on in System Settings, nothing flies, swings or magnifies. It hides in capture mode and in editing tools other than Design overlay. Copies live in `~/Library/Application Support/Onspec/line/`; turn off **Hang captures on it** in Settings ▸ Capture & Annotate to stop keeping them.
- **Text recognition (OCR)**: F4 (or ⌃⌥T) recognizes the text in a region with Apple's Vision (English and Chinese), keeping multi-column layouts apart; ⇧F4 copies it right away.
- **On-screen annotations**: the Annotate tool (`N`, ⌃⌥A) draws rectangles, ellipses, lines, arrows, pen, highlighter, pixelation, text and numbered steps right on the screen. ⌘⌫ clears all annotations and leaves guides and boxes alone.
- **Undo and persistence**: ⌘Z / ⇧⌘Z; guides, boxes and pinned measurements are saved per display and come back after a restart.
- **Settings and hotkeys**: every global hotkey can be changed in Settings ▸ Shortcuts; Onspec warns when Rectangle or Magnet uses the same keys.
- **Automation**: `onspec://` links for Raycast, Alfred, Shortcuts and Terminal, plus a Raycast extension and script commands in `integrations/raycast/`.
- **Bilingual UI**: English and Simplified Chinese.

## Tools

| Tool | Key | Click |
|---|---|---|
| Pointer (click-through) | `Esc` | Apps underneath get the mouse; hold ⌥ to place a guide, drag a guide when on it |
| Vertical / horizontal guide | `V` / `H` | Place a guide (⇧ for the other direction); keep holding to drag it into place; landing on an existing guide selects it instead of stacking a second one; `Esc` mid-drag puts it back |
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

Code comments, logs and the [Chinese README](README.zh-CN.md) are in Simplified Chinese; the Chinese README is the detailed manual (every tool, shortcut and known limitation).

| File | Responsibility |
|---|---|
| `src/main.rs` | Startup: logging, app delegate, signal handling |
| `src/platform/mod.rs` | macOS capabilities outside the UI framework (the files under `src/platform/`) |
| `src/model/mod.rs` | Data and logic that call no macOS or UI framework API (the files under `src/model/`) |
| `src/run_loop.rs` | Main-thread tick timer: hands UI events to the model, pushes changed frames to the engines, runs queued window work |
| `src/windows.rs` | Own windows: one overlay panel per display, the toolbar panel, Settings and Welcome windows; rebuild on display changes |
| `src/bridge.rs` | Pipes between the main thread (model) and the NSH engine thread (UI): per-window watch channels, UI event queue |
| `src/model/geom.rs` | UI-framework-independent value types the model uses |
| `src/ruler/mod.rs` | Global state, tool model, main tick, persistence |
| `src/ruler/input.rs` | Cursor polling, hover / preview / snapping, dragging guides, click-through, mouse buttons and scroll |
| `src/ruler/commands.rs` | Hotkey and toolbar commands, arrow keys, copying, toolbar size |
| `src/ruler/capture_state.rs` | Starting and retrying screen capture, alignment analysis, magnifier sampling, brightness sampling |
| `src/ruler/measuring.rs` | Live measurement, pinned measurements, element boxes, box selection |
| `src/ruler/box_edit.rs` | Box editing: hit areas, move, resize, select, nudge, delete (geometry unit-tested) |
| `src/ruler/history.rs` | Undo / redo |
| `src/ruler/focus.rs` | Drop back to the pointer when another app comes to the front |
| `src/ruler/guide_ops.rs` | Attaching guides to windows and following them; native input dialogs |
| `src/ruler/window_track.rs` | Reading windows from CGWindowList; follow and re-find math (unit-tested) |
| `src/ruler/guide_input.rs` | Placing, duplicating and splitting guides by value (parsing and positions unit-tested) |
| `src/ruler/schemes.rs` | Guide sets: save, switch, delete |
| `src/ruler/design_overlay.rs` | Designs and pins: loading, stacking, opacity, scale, dragging, difference refresh |
| `src/ruler/design_bar.rs` | Buttons beside an image: placement, when they show, which image the pointer and keys act on |
| `src/ruler/grid_overlay.rs` | Grid presets, grid areas and snapping |
| `src/ruler/export_job.rs` | Capture flow: annotated captures, pins, OCR |
| `src/ruler/clothesline/mod.rs` | Clothesline: which captures hang, clicks and drags, files, handing prints over to pins |
| `src/ruler/clothesline/stage.rs`, `rope.rs`, `spring.rs` | How the clothesline moves: flights, clips, swinging, magnifying, folding (pure, unit-tested) |
| `src/ruler/clothesline/layout.rs`, `card.rs`, `news.rs` | Where everything rests; thumbnails, paper and clip colors; results from background threads |
| `src/scene/line.rs`, `src/scene/clothesline.rs` | What one frame of the clothesline looks like (plain data); its tooltip on the overlay |
| `src/platform/line_window.rs`, `line_view.rs`, `line_art.rs` | The clothesline's own click-through window per display, its display-synced clock, Core Animation layers and drawings |
| `src/ruler/annotate.rs` | Annotate tool: draw, select, drag, delete, edit text, panel buttons |
| `src/ruler/region_capture/mod.rs` | Capture mode: freezing the screen, hover targets, drag, adjust |
| `src/ruler/region_capture/keys.rs` | Capture mode keys and toolbar buttons |
| `src/ruler/region_geometry.rs` | Capture mode geometry: hover levels and candidates, dragged / clamped / shifted areas (unit-tested) |
| `src/ruler/region_confirm.rs` | Capture mode confirm: hand the area to copy, save, OCR or pin; repeat the last area |
| `src/ruler/color_pick.rs` | Color commands: copy, switch format, contrast color, magnifier readout |
| `src/ruler/shell.rs` | Menu bar commands, opening Settings and returning focus, applying Settings window actions, quitting (closing file panels, timeout fallback) |
| `src/ruler/updater.rs` | Periodic update checks, and installing an update when the user asks |
| `src/ruler/onboarding.rs` | First launch and Screen Recording permission: welcome window, permission re-checks, diagnostics export |
| `src/model/welcome_model.rs` | Welcome window model: permission / capture status, buttons, core shortcuts (unit-tested) |
| `src/platform/diagnostics.rs` | Exports logs, data file, system and display info as a zip on the Desktop |
| `src/model/annotation.rs` | Annotation data and geometry: hit tests, ⇧ constraints, arrow shapes (pure, unit-tested) |
| `src/scene/annotate.rs` | Annotation scene: strokes, numbers and text, selection frame, the panel next to the toolbar |
| `src/platform/ocr.rs` | Text recognition: Vision calls, coordinate flipping, column-aware line joining (unit-tested) |
| `src/platform/text_panel.rs` | Recognized-text panel: editable text, line and character count, Copy All; sized to the text (sizing unit-tested) |
| `src/scene/capture.rs` | Capture mode scene: dimming, selection and handles, size label, hints, toolbar |
| `src/scene/mod.rs` | Per-display scene: plain-data drawing list (lines, labels, magnifier, images) built from the model (unit-tested) |
| `src/model/images.rs` | Runtime images (design, difference, frozen capture): straight RGBA with a content id |
| `src/ui_event.rs` | Input the UI layer hands to the model (overlay mouse, toolbar buttons, file drops); the model decides what was hit |
| `src/host.rs` | Window-level work the model queues for the UI layer (open settings / welcome, native dialogs, toolbar resize) |
| `src/scene/measure.rs` | Measurement scene: dimension lines, boxes, distance labels |
| `src/model/toolbar_model.rs` | Toolbar model: button layout, look and action of each button, window size, tooltips / toasts on the overlay (unit-tested) |
| `src/platform/text_input.rs` | In-place text field for text annotations |
| `src/model/labels.rs` | Label placement avoiding the cursor, safe areas and each other (pure, unit-tested) |
| `src/scene/loupe.rs` | Magnifier placement and scene |
| `src/ui/mod.rs` | UI running in the NSH engine: one root component per window, draws what the main thread sends, sends input back |
| `src/ui/overlay.rs` | Overlay root: draws the display's scene, forwards mouse events |
| `src/ui/paint.rs` | Records scene primitives onto an NSH canvas |
| `src/ui/toolbar.rs` | Toolbar root: buttons from the toolbar model, clicks, hover, file drops, window dragging |
| `src/ui/settings.rs` | Settings window root: settings and shortcuts pages, key recording by physical key |
| `src/ui/welcome.rs` | Welcome window root |
| `src/ui/kit.rs` | Colors and small widgets shared by Settings and Welcome |
| `src/ui/icons.rs` | Embedded Lucide icons as SVG path data |
| `src/model/guides.rs` | Guide model (pure data, unit-tested) |
| `src/model/snap.rs` | Pixel edge detection, measurement scans, alignment check, element regions (pure, unit-tested) |
| `src/model/measure.rs` | Unit conversion, spans, box coordinates (pure, unit-tested) |
| `src/model/grid.rs` | Grid presets, line and column positions (pure, unit-tested), grid fills |
| `src/model/design.rs` | Loading designs, scale from file names, difference image (pure, unit-tested) |
| `src/platform/export.rs` | One-shot screenshots, cropping, PNG encoding (unit-tested) |
| `src/platform/mac.rs` | AppKit / CoreGraphics: window setup, global cursor, cursor warping, safe areas, permissions |
| `src/platform/capture/mod.rs` | On-demand ScreenCaptureKit stream (one, following the cursor's display), pixel reads, frame color space |
| `src/platform/capture/setup.rs` | Building the stream: configuration, content filter, output |
| `src/platform/capture/stream_state.rs` | Stream state: frame verdicts while switching displays, start / stop ordering, stop reasons |
| `src/platform/color.rs` | Color: display color space → sRGB, copy formats, WCAG contrast (pure, unit-tested) |
| `src/model/settings_model.rs` | Settings window model: rows with control and field for each, shortcuts page, key recording (unit-tested) |
| `src/platform/status_item.rs` | Menu bar icon and menu (menu model pure, unit-tested) |
| `src/platform/login_item.rs` | Launch at login (SMAppService) |
| `src/platform/hotkeys.rs` | Global hotkeys: register / unregister, key groups, re-register after changes, pause while recording keys |
| `src/model/shortcuts.rs` | Shortcut table: defaults, stored and displayed forms, conflict checks (pure, unit-tested) |
| `src/model/url_scheme.rs` | `onspec://` links: parsing (unit-tested), queued for the next tick |
| `src/platform/update.rs` | Update check: fetch and validate the appcast, compare versions |
| `src/platform/update_install.rs` | Installing an update: download, verify, swap the app |
| `src/i18n.rs` | Bilingual UI strings (`tr!` / `trf!` / `msg!`) |
| `src/model/store.rs` | Persistence (lenient per-field parsing) |
| `src/log.rs` | Logging to the terminal and the log file |
| `assets/icons/` | Lucide icons (ISC license, see the LICENSE inside) |
| `bundle/` | App bundling, DMG, release, local signing certificate, third-party license notices |
| `scripts/` | Checks for untranslated UI strings and broken website links |
| `website/` | Project website (GitHub Pages), the installer `install.sh` and the update feed `appcast.json` |
| `integrations/raycast/` | Raycast extension and script commands |

## License

Onspec is licensed under the [Apache License 2.0](LICENSE); see [NOTICE](NOTICE). The app bundles third-party components whose notices ship inside it (`Contents/Resources/THIRD-PARTY-LICENSES.txt`, also under Settings ▸ About), and Lucide icons under the ISC license.

Bug reports and suggestions: [GitHub Issues](https://github.com/hold-baby/onspec/issues).
