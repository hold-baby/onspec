# Onspec reference

Every tool, shortcut and link. For what Onspec is and how to install it, see the [README](../README.md).

## Tools

| Tool | Key | Click |
|---|---|---|
| Pointer (click-through) | `Esc` | Apps underneath get the mouse; hold ⌥ to place a guide, drag a guide when on it. To leave ⌥ to other apps, turn this off in Settings ▸ Measurement (it still works while capturing) |
| Vertical / horizontal guide | `V` / `H` | Place a guide (⇧ for the other direction); keep holding to drag it into place; landing on an existing guide selects it instead of stacking a second one; `Esc` mid-drag puts it back. The distance to the next guide shows where you clicked, so a capture of that spot includes it; drag the number along the guide to move it (hold ⌥ while capturing), click it to copy. Right-click either button to change the color of every guide (also in Settings ▸ Measurement) |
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

`-g` keeps Onspec in the background. Unknown links only show a message. Any web page can open `onspec://` links (after the browser asks), so clearing asks for confirmation inside Onspec, and links only save captures to the folder set in Settings. For Raycast, see [`integrations/raycast/`](../integrations/raycast/README.md): an extension with one command per feature, or dependency-free script commands.
