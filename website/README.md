# Onspec website

Static site for Onspec, published with GitHub Pages at <https://hold-baby.github.io/onspec/> (Chinese: `/onspec/zh/`). Plain HTML + CSS + a little vanilla JS: no dependencies, no build step, no CDN, no analytics, system fonts only.

## Run locally

```bash
make site    # scripts/serve-site.py: like GitHub Pages, /download answers with download.html
# open http://127.0.0.1:8787/        (English)
#      http://127.0.0.1:8787/zh/     (Chinese)
```

`install.sh` is the installer behind the line on the home and download pages, `curl -fsSL https://hold-baby.github.io/onspec/install.sh | bash`. It and the two DMG links point at the latest GitHub Release assets, `https://github.com/hold-baby/onspec/releases/latest/download/Onspec-apple-silicon.dmg` and `https://github.com/hold-baby/onspec/releases/latest/download/Onspec-intel.dmg`; every release must attach its DMGs under exactly those names. The site itself never hosts a DMG.

## Check links

```bash
make site-check    # python3 scripts/check-links.py
```

Parses every `.html` under `website/` and checks that each relative `href` / `src` resolves to an existing file, that `page#id` / `#id` fragments exist, and that no link to our own pages ends in `.html`. External links (`http(s):`, `mailto:`, `tel:`, `data:`) are not checked. Exits 1 on any broken link.

## Deploy

`.github/workflows/pages.yml` uploads `website/` as-is to GitHub Pages on every push to `main` that touches `website/**`, and can be run by hand (Actions ▸ Deploy website ▸ Run workflow). In the repository settings, Pages ▸ Source must be set to "GitHub Actions".

Every page has an absolute `<link rel="canonical">` and `hreflang` alternates (`en`, `zh-Hans`, `x-default`) under the Pages base URL. The Open Graph tags, `sitemap.xml` and the `<base>` in `404.html` use the same base. If the site ever moves, update all of them. A project site can't serve its own `robots.txt`, so submit `sitemap.xml` to search engines by hand.

## Pages

Addresses carry no `.html`: link to `download`, `zh/support`, `./` for the home page. GitHub Pages serves `download.html` at `/download`. The old `.html` addresses keep working (installed copies of Onspec open them), and `site.js` drops the ending from the address bar.

| English | Chinese | Contents |
|---|---|---|
| `index.html` | `zh/index.html` | A sheet of glass lands on a running page, finds a button 2 px out and comes apart into five tools you can try; a recording of the app; four numbers; 12 features vs xScope 4 / PixelSnap 2, one row each with details, and the shortcut list; FAQ; download |
| `download.html` | `zh/download.html` | The install line, the Homebrew command (its cask lives in [hold-baby/homebrew-tap](https://github.com/hold-baby/homebrew-tap) and follows `appcast.json` by itself) and the two DMGs on one sheet of glass; under it, folded away: first open of a DMG install, permission, uninstall, build from source |
| `changelog.html` | `zh/changelog.html` | User-facing release notes; the release workflow takes each release's GitHub notes from here (anchor `id="v0-1-0"` style) |
| `privacy.html` | `zh/privacy.html` | Privacy policy |
| `support.html` | `zh/support.html` | GitHub Issues, diagnostics export, troubleshooting FAQ |
| `pixelsnap-alternative.html`, `xscope-alternative.html` | the same names in `zh/` | Onspec next to one other app, for people searching for a free alternative: a table, when the other app is the better choice, and the same jobs in Onspec. Facts come from their sites; check them again and update the date under the table when either app or Onspec changes |
| `404.html` | (same file) | Not-found page; GitHub Pages serves it for any unknown path. In English, or in Chinese under `/zh/` |

The license is Apache-2.0; the footer links to `LICENSE` in the repository instead of a terms page.

Shared files, on every page: `assets/tokens.css` (colors, light / dark via `prefers-color-scheme` + `data-theme`; the page's side margin), `assets/layout.css` (base, header, buttons, the glass slab, the ruler edge, questions, footer), `assets/site.js` (theme toggle stored in `localStorage` under `onspec-theme`, dissolving from one theme to the other with a view transition, mobile menu, language list, header background, copy buttons), `assets/favicon.svg` (the tab icon, and the logo in the header and footer). Change a color, the header or a button there and every page follows.

After those, the home page loads `assets/pane.css`; all other pages load `assets/sections.css` and, except privacy and 404, `assets/pages.js`:

| Page | What `pages.js` adds |
|---|---|
| Download | Browsers that can say which chip the Mac has (Chrome, Edge) get "This Mac" on the matching DMG. Nothing is sent anywhere; other browsers see the note on where to look |
| Changelog | Once there are two releases, the ruler of versions at the top, made from the `<article class="release">` blocks: a new release only needs its article |
| Support | The search over questions and answers |

Without JavaScript these are simply absent and everything stays readable.

The tools in the header are, in order: language, theme, and the GitHub mark, which links to the repository. The header and footer are repeated in every page (no templating). When changing navigation, update all 14 files (`404.html` has neither) and re-run the link checker. Keep each English page and its `zh/` twin paragraph for paragraph in step.

English is the site's own language and the default (`x-default`); Chinese is one translation of it. A page shows no other language, except in the list behind the globe in the header, where English comes first and each language goes by its own name. Another translation gets its own folder, a line in that list on every page, and its `hreflang` links here and in `sitemap.xml`.

## Home page

Only `index.html` and `zh/index.html` load these, after the shared files:

| File | What it does |
|---|---|
| `assets/pane.css` | All home page styles, light and dark. Everything is gray, ink or glass; color is kept for what Onspec draws |
| `assets/pane-ui.js` | Draws what lies under the glass: a small lamp shop, 1280 × 800 on a 12-column grid, plus the etched ruler scale and the notes. Its words come from `data-shop` in the page |
| `assets/pane-glass.js` | The renderer (WebGL 2): the display on the table, up to five sheets of glass and the magnifier, with refraction, reflections and shadows |
| `assets/pane.js` | The scroll story and the five tools (`V` guides, `M` measure, `G` grid, `O` mockup, `N` notes), the comparison rows, links that open a row |
| `assets/home.js` | Shortcut groups and search |
| `assets/film.js` | The recording: plays while on screen, the four steps under it seek (`data-from`, in seconds) |

The button in the lamp shop sits 2 px too far right **on purpose**; the guide finds it and the page then puts it right.

Fallbacks: without JavaScript or WebGL 2, or when the graphics context is lost, `assets/pane-{en,zh}.webp` (`-dark` in the dark theme) stand in for the glass. With "reduce motion" the glass steps between still scenes and the recording waits for Play.

Links from elsewhere: `#guides`, `#measure`, `#magnifier`, `#color`, `#grid`, `#overlay`, `#capture`, `#annotations`, `#pins`, `#ocr` and `#automation` open that row of the comparison; `#keyboard` opens the shortcut list, `#features` and `#compare` go to the section.

## Images


- `assets/film-en.mp4` / `-zh.mp4` (1920 × 1200, H.264, 39 s, no sound, about 5.5 MB each) are recordings of the real app over a live web page, driven by a script; the pointer is drawn in afterwards. `assets/film-en-tall.mp4` / `-zh-tall.mp4` (864 × 1080, about 4 MB each) are the same recordings framed closer for phones. The `.webp` files of the same names are their posters. Retake them when the toolbar or labels change, and update `data-from` in both pages. The images in `docs/images/`, used by the two README files in the root, are cut from the same recordings; cut them again too.
- `assets/settings-shortcuts-en.png` / `-zh.png` are real captures of Settings ▸ Shortcuts (780 × 620, saved at 2×). Retake them when that page changes.
- `assets/og.png` (English pages) and `assets/og-zh.png` (Chinese pages), 1200 × 630 each, are the link preview images, rendered from the `.svg` files of the same names. Those place `assets/pane-{en,zh}.webp` under the headline and redraw the three red guides thicker, so they survive in a small preview. Render both again when the headline or the glass changes:

```bash
for n in og og-zh; do
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" --headless=new --hide-scrollbars \
    --window-size=1200,630 --screenshot="$PWD/website/assets/$n.png" "file://$PWD/website/assets/$n.svg"
done
oxipng -o max -s website/assets/og.png website/assets/og-zh.png   # optional, about a fifth smaller
```

- `assets/apple-touch-icon.png` is `bundle/icon/AppIcon-1024.png` scaled to 180 × 180 with `sips`.
- `assets/favicon.svg` is the app icon as a vector: the numbers from `bundle/icon/make-icon.swift` without the margin and the shadow. It stays identical to the installed app on purpose, even though its thin lines look faint in a tab. `assets/favicon.png` is a copy for Safari before version 26, which can't show an SVG there. `favicon.svg` is also the logo in every header and footer and in the link preview images. When the app icon changes, update its numbers, then export the PNG and the link preview images again:

```bash
sips -s format png -z 96 96 website/assets/favicon.svg --out website/assets/favicon.png
oxipng -o max -s website/assets/favicon.png   # optional
```

## Update feed

`appcast.json` is what the app checks once a day, from `https://hold-baby.github.io/onspec/appcast.json`:

```json
{"version": "0.1.0", "url": "https://hold-baby.github.io/onspec/download", "sha256": {"apple-silicon": "…", "intel": "…"}, "notes": {"zh": "…", "en": "…"}}
```

Before a release, write the version's entries in both changelogs and the `notes` here by hand and push them to `main`. `make release` then pushes the version tag, and `.github/workflows/release.yml` builds and signs both DMGs, creates the GitHub Release, and last commits `version` and the DMGs' `sha256` into this file and redeploys Pages: existing users can then update right away. The app downloads `Onspec-<chip>.dmg` from the release of that version and refuses it when the checksum differs. The `url` must be on the same host as the feed and use https, or the app ignores it; the release stops before building when it isn't. Only builds made with `ONSPEC_APPCAST_URL` set check for updates, so local `make dev` / `make install` builds never hit the network.
