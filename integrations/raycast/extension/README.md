# Onspec

Control [Onspec](https://github.com/hold-baby/onspec), the free, open-source macOS menu-bar screen ruler for front-end developers and UI designers, from Raycast.

## Requirements

[Download Onspec](https://hold-baby.github.io/onspec/download.html) and install it in your Applications folder. If Onspec isn't installed, the commands show a message with a link to the download page.

## Commands

<!-- commands:start -->

| Command                 | What it does                                                                         |
| ----------------------- | ------------------------------------------------------------------------------------ |
| Capture Area            | Start an Onspec screenshot and select an area.                                       |
| Capture Text            | Select an area and copy the text in it (OCR).                                        |
| Capture Previous Area   | Capture the same area as the last screenshot again.                                  |
| Capture Text and Copy   | Select an area and put the text in it straight on the clipboard (OCR).               |
| Quick Capture           | Save the display under the cursor straight to a file.                                |
| Pointer                 | Switch to the click-through pointer so your apps get the mouse back.                 |
| Vertical Guide          | Switch to the vertical guide tool, then click to place a guide.                      |
| Horizontal Guide        | Switch to the horizontal guide tool, then click to place a guide.                    |
| Box Measure             | Switch to the box tool to measure width and height.                                  |
| Measure                 | Switch to the measure tool to see distances to the nearest edges.                    |
| Annotate                | Switch to the annotate tool to draw on the screen.                                   |
| Design Overlay Tool     | Switch to the overlay tool to move and compare the design mockup.                    |
| Toggle Editing Tool     | Switch between the pointer and the last editing tool.                                |
| Show or Hide Guides     | Show or hide all guides, measurement boxes and annotations.                          |
| Show or Hide Design     | Show or hide the design mockup overlay.                                              |
| Cycle Grid              | Switch to the next grid preset, including off.                                       |
| Cycle Units             | Switch units: pt, px, mm.                                                            |
| Cycle Length Scale      | Switch the length scale: none, @2x, @3x, 75%, 50%.                                   |
| Toggle Magnifier        | Turn the Onspec magnifier on or off.                                                 |
| Attach Guides to Window | Attach guides to the window under the cursor so they follow it; run again to detach. |
| Place Guide at Value    | Type an exact position to place a guide, or move the selected one.                   |
| Duplicate Guide         | Duplicate the selected guide at an offset.                                           |
| Split Between Guides    | Place evenly spaced guides between two parallel guides.                              |
| Guide Sets              | Save, switch or delete named sets of guides.                                         |
| Next Guide Set          | Switch to the next saved set of guides.                                              |
| Overlay Selected Image  | Overlay the PNG or JPEG selected in Finder on the screen as a design mockup.         |
| Overlay Clipboard Image | Overlay the image on the clipboard as the design mockup.                             |
| Open Settings           | Open the Onspec settings window.                                                     |
| Clear All               | Clear all guides, boxes and annotations. Onspec asks first, and ⌘Z undoes it.        |
| Quit Onspec             | Quit Onspec. Guides and settings are saved.                                          |

<!-- commands:end -->

Commands talk to Onspec through its `onspec://` links and keep the app you are working in at the front.

## Tips

- Assign hotkeys to the commands you use most in Raycast Settings → Extensions → Onspec.
- To overlay a design, select the image in Finder, then run **Overlay Selected Image**.
