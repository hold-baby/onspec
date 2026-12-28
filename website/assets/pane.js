/* Onspec website — the clear ruler. Scrolling moves one camera around one table: a sheet of glass comes down on a running
 * page, its guide finds a button two pixels out, the button goes back, and the glass comes apart into five sheets, one per
 * tool, each of which works under your pointer. The picture is made in pane-glass.js. No dependencies. */
(function () {
  "use strict";
  var html = document.documentElement, zh = /^zh/i.test(html.lang), mm = function (q) { return window.matchMedia(q); }, calm = mm("(prefers-reduced-motion: reduce)").matches, touch = mm("(hover: none)").matches;
  function $(s, e) { return (e || document).querySelector(s); }
  function all(s, e) { return Array.prototype.slice.call((e || document).querySelectorAll(s)); }
  function t(a, b) { return zh ? a : b; }
  function clamp(v, a, b) { return Math.max(a, Math.min(b, v)); }
  function ease(x) { x = clamp(x, 0, 1); return x * x * x * (x * (x * 6 - 15) + 10); }
  function part(v, a, b) { return clamp((v - a) / (b - a), 0, 1); }
  function mix(a, b, k) { return typeof a === "number" ? a + (b - a) * k : a.map(function (x, i) { return x + (b[i] - x) * k; }); }
  var UI = window.OnspecPaneUI, root = $("[data-pane]"), stage = $(".pane-stage", root), last = $("[data-land]"), cv = document.createElement("canvas"), body = document.body;
  html.classList.add("live");
  rest();
  cv.className = "pane-view"; cv.setAttribute("aria-hidden", "true"); stage.insertBefore(cv, stage.firstChild);
  function night() { var a = html.getAttribute("data-theme"); return a ? a === "dark" : mm("(prefers-color-scheme: dark)").matches; }
  var text = JSON.parse(root.dataset.shop), glass = null; text.zh = zh;
  try { glass = window.OnspecPane && window.OnspecPane(cv, text, { small: Math.min(screen.width, screen.height) < 700, font: getComputedStyle(body).fontFamily, dark: night() }); } catch (e) { glass = null; }
  if (!glass) { cv.remove(); html.classList.add("no-glass"); return; }
  html.classList.add("has-glass");

  /* ---------- Where the camera stands ---------- */
  var says = all("[data-say]", root), list = $(".kit", root), ALL = [-78, -78, 1358, 878], W = 0, H = 0, tall = false, dpr = 1, best = 1, bg = [232, 229, 224], P = {}, rise = 0, bar = 64, LEN = 5.65, AT = [2.62, 3.24, 3.86, 4.48, 5.1];
  function pose(tilt, turn, dist, at, box, top, to) { return { tilt: tilt, turn: turn, dist: dist, at: at, box: box, top: top, to: to }; }
  function measure() {
    var r = stage.getBoundingClientRect(); W = Math.round(r.width); H = Math.round(stage.offsetHeight); tall = W / H < 0.86 || (W < 760 && H >= 560); var wide = W / H, flat = H < 560;
    best = Math.min(2, window.devicePixelRatio || 1); if (W * H * best * best > 6.2e6) best = Math.sqrt(6.2e6 / (W * H)); dpr = Math.min(dpr === 1 ? best : dpr, best);
    var b = getComputedStyle(body).getPropertyValue("--bg").trim(); if (/^#[0-9a-f]{6}$/i.test(b)) bg = [1, 3, 5].map(function (i) { return parseInt(b.substr(i, 2), 16); });
    /* the glass gets what the words leave free, measured rather than guessed */
    var foot = clamp(H * 0.03, 12, 34), cap = Math.max.apply(null, says.map(function (e) { return e.offsetHeight; })) + $(".says", root).offsetTop; stage.style.setProperty("--foot", foot + "px");
    /* the opening words rise only as far as the header, never behind it */
    for (var h = $("h1", stage), up = 0; h && h !== stage; h = h.offsetParent) up += h.offsetTop; bar = $("[data-top]").offsetHeight; rise = Math.max(0, up - bar);
    function room(y0, y1, x, w, over) { y0 = y0 / H; y1 = y1 / H; return [x, (y0 + y1) / 2, w, (y1 - y0) * (over || 1)]; }
    function under(e) { var n = $(".pane-in", e); return n.offsetTop + n.offsetHeight; }
    if (flat && !tall) {
      P.hero = pose(56, -24, 4300, [640, 400, 90], ALL, 230, room(56, H, 0.76, 0.46)); P.land = pose(58, 22, 4300, [640, 400, 60], ALL, 260, room(56, H, 0.76, 0.46)); P.flat = pose(50, 12, 4300, [640, 400, 20], ALL, 60, room(56, H, 0.76, 0.46));
      P.find = pose(15, 0, 3000, [640, 400, 0], ALL, 20, room(cap + 6, H - 6, 0.5, 0.86)); P.burst = pose(64, -31, 5600, [640, 400, 420], ALL, 960, room(48, H - 6, 0.7, 0.5));
      P.step = function (i) { return pose(47 - i * 1.5, -25 + i * 7, 4000, [640, 400, 30], ALL, 60, room(50, H - 10, 0.71, 0.54)); };
    } else if (!tall) {
      var y0 = under(stage) - H * 0.012; P.hero = pose(58, -20, 4300, [640, 400, 90], ALL, 230, room(y0, H, 0.5, wide > 1.9 ? 0.62 : 0.84));
      P.find = pose(15, 0, 3000, [640, 400, 0], ALL, 20, room(cap + H * 0.022, H * 0.955, 0.5, 0.86));
      P.burst = pose(66, -31, 5600, [640, 400, 420], ALL, 960, [0.675, 0.525, 0.58, 0.85]);
      P.step = function (i) { return pose(47 - i * 1.5, -25 + i * 7, 4000, [640, 400, 30], ALL, 60, [0.68, 0.53, 0.60, 0.74]); };
      y0 = under(last) - H * 0.012; P.land = pose(60, 22, 4300, [640, 400, 60], ALL, 260, room(y0, H, 0.5, 0.84)); P.flat = pose(50, 12, 4300, [640, 400, 20], ALL, 60, room(y0, H * 0.97, 0.5, 0.84));
    } else {
      var open = H - foot - 48 - 178, shut = H - foot - 48 - 40 - $("h2", list).offsetHeight; y0 = under(stage) + 4;
      P.hero = pose(47, -40, 4300, [640, 400, 90], ALL, 230, room(y0, H * 0.985, 0.5, 1.42)); P.find = pose(12, 0, 3000, [900, 540, 0], [656, -78, 1262, 878], 20, room(cap + 12, H * 0.965, 0.5, 0.95));
      P.burst = pose(64, -36, 5600, [640, 400, 420], ALL, 960, room(62, shut - 6, 0.5, 1.0));
      P.step = function (i) { var whole = i === 2 || i === 3; return pose(40, -20 + i * 6, 4000, [860, 420, 30], whole ? [0, 0, 1280, 800] : i === 4 ? [500, 0, 1280, 800] : [560, 0, 1280, 800], 60, room(66, open - 14, 0.5, whole ? 1.12 : 1.04)); };
      y0 = under(last) + 4; P.land = pose(50, 30, 4300, [640, 400, 60], ALL, 260, room(y0, H * 0.98, 0.5, 1.2)); P.flat = pose(46, 22, 4300, [640, 400, 20], ALL, 60, room(y0, H * 0.95, 0.5, 1.16));
    }
  }
  function blend(a, b, k) { var o = {}; Object.keys(a).forEach(function (n) { o[n] = mix(a[n], b[n], k); }); return o; }
  /* the poses in the order the page passes them: from here, to there. Always a copy: opening() leans the result, and leaning P.hero itself would add up frame after frame */
  function stand(q) {
    var l = [[0, 0, P.hero], [0.06, 0.84, P.find], [1.56, 2.14, P.burst]].concat(AT.map(function (a, i) { return [a - (i ? 0.44 : 0.34), a, P.step(i)]; })), o = blend(P.hero, P.hero, 0);
    l.forEach(function (k) { if (q > k[0]) o = blend(o, k[2], ease(part(q, k[0], k[1]))); }); return o;
  }

  /* ---------- What the tools find ---------- */
  var hand = null, press = false, drawn = false, tool = -1, mode = 0, gr = [1, 0, 0], gx = 750, arms = [854, 990, 372, 476], mock = [16, 10], lens = [752, 690], cross = [930, 640], grown = 0, over = false;
  function cast(x, y) {
    var e = [0, UI.W, 0, UI.H], b = [0, 0, UI.W, UI.H]; UI.BOXES.forEach(function (r) {
      if (y > r[1] && y < r[1] + r[3]) [r[0], r[0] + r[2]].forEach(function (v) { if (v <= x && v > e[0]) e[0] = v; if (v > x && v < e[1]) e[1] = v; });
      if (x > r[0] && x < r[0] + r[2]) [r[1], r[1] + r[3]].forEach(function (v) { if (v <= y && v > e[2]) e[2] = v; if (v > y && v < e[3]) e[3] = v; });
      if (x >= r[0] && x <= r[0] + r[2] && y >= r[1] && y <= r[1] + r[3] && r[2] * r[3] < b[2] * b[3]) b = r;
    }); return { e: e, b: [b[0], b[1], b[0] + b[2], b[1] + b[3]] };
  }
  function snap(x) { var b = null, d = 11; UI.BOXES.forEach(function (r) { [r[0], r[0] + r[2]].forEach(function (v) { if (Math.abs(v - x) < d) { d = Math.abs(v - x); b = v; } }); }); return b; }
  /* every edge that stands on the guide, or up to four pixels beside it */
  function touchers(x, off) {
    var o = []; UI.BOXES.forEach(function (r, i) { if (!i) return; var s = i === UI.BUTTON ? off : 0; [r[0] + s, r[0] + r[2] + s].forEach(function (v) { var d = v - x; if (Math.abs(d) <= 4 && o.length < 16) o.push(v, r[1], r[1] + r[3], Math.abs(d) < 0.5 ? 1 : 2); }); });
    while (o.length < 16) o.push(0); return o;
  }

  /* ---------- Labels, standing on the sheet ---------- */
  var box = document.createElement("div"), tags = []; box.className = "tags"; box.setAttribute("aria-hidden", "true"); stage.appendChild(box);
  function tag(i, s, x, y, z, words, tone, side) {
    var e = tags[i]; if (!e) { e = tags[i] = document.createElement("span"); box.appendChild(e); } if (words === null) { if (e.on !== 0) { e.style.opacity = 0; e.on = 0; } return; }
    var p = glass.spot(s, x, y, z), k = words + tone; if (e.key !== k) { e.key = k; e.textContent = words; e.className = tone; e.w = e.offsetWidth; }
    var px = p[0] + (side === "l" ? -e.w - 9 : side === "r" ? 9 : -e.w / 2), py = p[1] + (side === "u" ? -32 : side === "d" ? 10 : -12);
    e.style.transform = "translate(" + clamp(px, 6, W - e.w - 6).toFixed(1) + "px," + clamp(py, bar + 4, H - 30).toFixed(1) + "px)"; if (e.on !== 1) { e.style.opacity = 1; e.on = 1; }
  }
  function none(from) { for (var i = from; i < tags.length; i++) if (tags[i]) tag(i, null, 0, 0, 0, null); }

  /* ---------- One frame ---------- */
  var q = -1, goal = 0, live = null, home = stage, was = "", then = 0, slow = 0, count = 0, clock = 0, lean = [0, 0], born = 0, intro = calm ? 1 : 0, busy = false, state = null, items = all("[data-tool]", root);
  function progress(e) { var r = e.getBoundingClientRect(); return { at: -r.top / window.innerHeight, on: r.top < window.innerHeight && r.bottom > 0, top: r.top }; }
  function frame(now) {
    busy = false; if (html.classList.contains("no-glass")) return; /* asked for before the context was lost, or by a scroll after it */
    var a = progress(root), b = progress(last), here = a.on && (!b.on || b.top > window.innerHeight * 0.98) ? root : b.on ? last : null; if (!here) { live = null; return; }
    var dt = then ? Math.min(100, now - then) : 16; then = now; clock += dt / 1000;
    if (here !== live) { live = here; home = here === root ? stage : $(".land-stage", last); if (cv.parentNode !== home) { home.insertBefore(cv, home.firstChild); home.appendChild(box); } q = -1; was = ""; none(0); }
    goal = here === root ? clamp(a.at, 0, LEN) : clamp(b.at + 1, 0, 1.2); if (calm && here === root) goal = [0, 1.05, 1.5, 2.2].concat(AT).reduce(function (m, v) { return Math.abs(v - goal) < Math.abs(m - goal) ? v : m; });
    q = q < 0 || calm ? goal : q + (goal - q) * (1 - Math.exp(-dt / 85)); if (Math.abs(goal - q) < 0.0004) q = goal;
    if (!born) born = now; intro = calm ? 1 : clamp((now - born) / 1700, 0, 1);
    var w = hand && !touch && !calm ? [hand[0] / W - 0.5, hand[1] / H - 0.5] : [0, 0], f = 1 - Math.exp(-dt / 220); lean = [lean[0] + (w[0] - lean[0]) * f, lean[1] + (w[1] - lean[1]) * f];
    if (here === root) opening(now, dt); else landing(now);
    $("[data-top]").classList.toggle("is-over", here === root && tall && tool >= 0); /* on a narrow screen the glass passes behind the header */
    var key = JSON.stringify(state); if (key !== was) { was = key; state.dpr = dpr; glass.draw(state); }
    /* a graphics chip that cannot keep up gets fewer points to work out */
    count++; if (dt < 90) slow = slow * 0.92 + dt * 0.08; if (count > 40 && slow > 24 && dpr > best * 0.5) { dpr = Math.max(best * 0.5, dpr * 0.82); slow = 15; count = 1; was = ""; }
    if (q !== goal || intro < 1 || (!calm && q > 2.3) || Math.abs(lean[0] - w[0]) + Math.abs(lean[1] - w[1]) > 0.002) ask(); else then = 0;
  }
  function ask() { if (!busy) { busy = true; requestAnimationFrame(frame); } }
  function base(p) { return glass.fit({ W: W, H: H, tilt: p.tilt, turn: p.turn, dist: p.dist, at: p.at, dark: night(), bg: bg, off: 0, guide: [gx, 96, 736, 0], measure: [930, 440, 0, 0], ends: arms, box: [0, 0, 1, 1], mock: [0, 0, 0, 0], lens: [752, 690, 1, 16], lensZ: [26, 60, 0], sheets: [] }, p.box, p.top, p.to); }

  function opening(now, dt) {
    var p = stand(q), away = 1 - ease(part(q, 0, 0.7)), inn = 1 - Math.pow(1 - intro, 4), k = -1, s, i;
    p.turn += lean[0] * (q < 0.9 ? -2 * away : q > 2.3 ? -2.45 : -4.2); p.tilt += lean[1] * (q < 0.9 ? 1.5 * away : 1.75); s = base(p);
    /* which tool the page has reached */
    if (q > 2.36) { k = 0; AT.forEach(function (a, j) { if (q > a - 0.27) k = j; }); }
    if (k !== tool) { tool = k; list.dataset.on = k; items.forEach(function (e, j) { e.classList.toggle("is-on", j === k); var b = $("button", e); if (j === k) b.setAttribute("aria-current", "step"); else b.removeAttribute("aria-current"); }); none(0); grown = 0; stage.dataset.tool = k < 0 ? "" : items[k].dataset.tool; }
    var stepq = AT.reduce(function (m, a, j) { return j ? m + ease(part(q, a - 0.44, a)) : m; }, 0), split = ease(part(q, 1.56, 2.14)) , close = ease(part(q, AT[0] - 0.34, AT[0])), down = ease(part(q, 0.1, 0.86)), up = mix(150 + (1 - inn) * 90, 3, down);
    for (i = 0; i < 5; i++) {
      var d = i - stepq, z, a, m = 1; if (q < 1.56) { z = i ? 3 : up; a = i ? 0 : 1; } else { z = mix(3, 70 + i * 205, split); a = i ? ease(part(q, 1.56 + i * 0.01, 1.66 + i * 0.03)) : 1; }
      if (q > AT[0] - 0.36) { var z1 = d >= 0 ? 34 + d * 300 : 34 + d * 60, a1 = d >= 0 ? clamp(1.12 - d * 1.35, 0, 1) : clamp(1 + d * 1.5, 0, 1); z = mix(z, z1, close); a = mix(a, a1, close); m = d < 0 ? clamp(1 + d * 2.2, 0, 1) : 1; }
      if (a > 0.004) s.sheets.push({ kind: i, z: z, a: a * (i ? 1 : clamp(inn * 1.6, 0, 1)), draw: m });
    }
    /* the two pixels, found and closed */
    var fix = ease(part(q, 1.26, 1.4)), land = part(q, 0.5, 0.86); s.off = 2 * (1 - fix); gx = q < 2.36 ? mix(650, 750, ease(land)) : gx; if (q >= 0.86 && q < 2.36) gx = 750;
    var see = ease(part(q, 0.74, 0.9)) * (1 - ease(part(q, 1.5, 1.62))), lz = ease(part(q, 0.72, 0.98)) * (1 - ease(part(q, 1.44, 1.58)));
    s.guide = [gx, 96, 736, fix * (q < 2.36 ? 1 - ease(part(q, 1.7, 2.1)) : 0)]; s.glow = see;
    if (q < 2.36 && see > 0.02) s.on = touchers(750, s.off);
    if (lz > 0.004) {
      var aim = hand && over && q > 0.9 && q < 1.5 ? glass.under(s, hand[0], hand[1], 30) : [752, 704]; aim = [clamp(aim[0], 0, 1280), clamp(aim[1], 0, 800)]; var f = calm ? 1 : 1 - Math.exp(-dt / 70); lens = [lens[0] + (aim[0] - lens[0]) * f, lens[1] + (aim[1] - lens[1]) * f]; if (Math.abs(aim[0] - lens[0]) + Math.abs(aim[1] - lens[1]) > 0.05) goal = goal + 1e-9;
      s.lens = [lens[0], lens[1], tall ? 82 : 116, tall ? 13 : 20]; s.lensZ = [26 + (1 - lz) * 420, 58, clamp(lz * 1.5, 0, 1)];
    }
    if (tool < 0 && q > 0.86 && q < 1.5) { var g = s.off > 1; tag(0, s, lens[0] + (750 - lens[0]) * s.lens[3] + 20, lens[1] - s.lens[2], 84, g ? "+2px" : s.off > 0.05 ? "+" + Math.ceil(s.off) + "px" : t("对齐", "Aligned"), g || s.off > 0.05 ? "is-off" : "is-ok", "u"); tag(1, s, 750, -44, 8, "x 750", s.off < 0.05 ? "is-ok" : "is-dark", "r"); } else if (tool < 0) none(0);
    /* the words */
    stage.style.setProperty("--in", (1 - ease(part(q, 0.02, 0.34))).toFixed(4)); stage.style.setProperty("--up", (-part(q, 0, 0.34) * rise).toFixed(1) + "px"); stage.classList.toggle("is-past", q > 0.34);
    [[0.62, 0.8, 1.2, 1.28], [1.28, 1.38, 1.52, 1.62]].forEach(function (r, j) { var v = calm ? +(q > r[0] && q < r[3]) : ease(part(q, r[0], r[1])) * (1 - ease(part(q, r[2], r[3]))); says[j].style.opacity = v.toFixed(3); says[j].style.transform = "translateY(" + ((1 - ease(part(q, r[0], r[1]))) * 26 - ease(part(q, r[2], r[3])) * 26).toFixed(1) + "px)"; });
    var kit = calm ? +(q > 1.9) : ease(part(q, 1.8, 2.12)); list.style.opacity = kit.toFixed(3); list.style.transform = "translateY(" + ((1 - kit) * 30).toFixed(1) + "px)"; list.style.pointerEvents = kit > 0.5 ? "auto" : "none"; list.classList.toggle("is-open", tool >= 0);
    if (tool >= 0) work(s, items[tool].dataset.tool, now, dt, AT[tool]); state = s;
  }

  /* Each tool does its job on the page under the glass: by itself at first, under your pointer once it is there. */
  function work(s, k, now, dt, at) {
    var z = 34 + 20, p = hand && over ? glass.under(s, hand[0], hand[1], z) : null, c = clock, f = calm ? 1 : 1 - Math.exp(-dt / 60), still = calm; if (p) p = [clamp(p[0], 0, UI.W), clamp(p[1], 0, UI.H)];
    grown = calm ? 1 : Math.min(1, grown + dt / 520); s.grid = gr; /* with reduced motion there is one frame, so nothing gets to grow */
    if (k === "v") {
      var x = p ? p[0] : still ? 748 : 640 + 320 * Math.sin(c * 0.55), e = snap(x), to = e === null ? x : e; gx = calm ? to : gx + (to - gx) * (e === null ? f : 1 - Math.exp(-dt / 20)); if (Math.abs(to - gx) < 0.6) gx = to;
      var on = e !== null && gx === to; s.guide = [gx, 96, 736, on ? 1 : 0]; s.glow = on ? 1 : 0.4; s.on = touchers(gx, 0); tag(0, s, gx, -46, z, "x " + Math.round(gx) + (on ? t(" · 贴住了", " · snapped") : ""), on ? "is-ok" : "is-dark", "u"); none(1);
    } else if (k === "m") {
      var a = p || (still ? [930, 440] : [700 + 440 * Math.sin(c * 0.42), 440 + 230 * Math.sin(c * 0.66)]); cross = calm ? a : [cross[0] + (a[0] - cross[0]) * f, cross[1] + (a[1] - cross[1]) * f]; var r = cast(cross[0], cross[1]), g = ease(grown); arms = calm ? r.e : mix(arms, r.e, 1 - Math.exp(-dt / 40)); arms = arms.map(function (v, i) { return Math.abs(v - r.e[i]) < 0.4 ? r.e[i] : v; });
      s.measure = [cross[0], cross[1], g, g]; s.ends = arms; s.box = r.b; var d = [cross[0] - r.e[0], r.e[1] - cross[0], cross[1] - r.e[2], r.e[3] - cross[1]].map(Math.round), T = "is-teal";
      var px = glass.spot(s, cross[0], cross[1], z)[2]; /* a label that does not fit between the pointer and the edge goes outside */
      [[0, 1, "l"], [1, 1, "r"], [2, 0, "u"], [3, 0, "d"]].forEach(function (v) { var i = v[0], fits = d[i] * px > (v[1] ? 52 : 40), x = v[1] ? (fits ? (cross[0] + r.e[i]) / 2 : r.e[i]) : cross[0], y = v[1] ? cross[1] : fits ? (cross[1] + r.e[i]) / 2 : r.e[i]; tag(i, s, x, y, z, d[i] ? String(d[i]) : null, T, fits ? "c" : v[2]); });
      tag(4, s, (r.b[0] + r.b[2]) / 2, r.b[3], z, (r.b[2] - r.b[0]) + " × " + (r.b[3] - r.b[1]), "is-dark", "d");
    } else if (k === "g") {
      var m = [[1, 0, 0], [0, 1, 0], [0, 0, 1]], n = p || still ? mode : mode; gr = calm ? m[n] : mix(gr, m[n], 1 - Math.exp(-dt / 90)); s.grid = gr = gr.map(function (v, i) { return Math.abs(v - m[n][i]) < 0.004 ? m[n][i] : v; }); tag(0, s, 1216, 820, z, [t("12 列", "12 columns"), "8 pt", t("44 pt 行", "44 pt rows")][n], "is-dark", "l"); none(1);
    } else if (k === "o") {
      var u = p ? [clamp((p[0] - 640) / 9, -40, 40), clamp((p[1] - 400) / 11, -30, 30)] : still ? [0, 0] : [22 * Math.cos(c * 0.7), 14 * Math.cos(c * 0.7)]; if (Math.abs(u[0]) < 4.500 && Math.abs(u[1]) < 4.500) u = [0, 0]; mock = calm ? u : mix(mock, u, u[0] || u[1] ? f : 1 - Math.exp(-dt / 30)); mock = mock.map(function (v, i) { return Math.abs(v - u[i]) < 0.12 ? u[i] : v; });
      s.mock = [mock[0], mock[1], ease(grown), 0]; var o = Math.round(mock[0]), w = Math.round(mock[1]), same = !mock[0] && !mock[1]; function sg(v) { return (v < 0 ? "\u2212" : "+") + Math.abs(v); } tag(0, s, 640, 830, z, same ? t("对上了，全黑", "Lined up: all black") : sg(o) + ", " + sg(w), same ? "is-ok" : "is-off", "c"); none(1);
    } else none(0);
  }
  function landing() {
    var k = ease(part(q, 0.25, 1)), s = base(blend(P.land, P.flat, k)); s.sheets = [{ kind: 0, z: mix(210, 3, k), a: 1, draw: 1 }]; gx = 750; s.guide = [750, 96, 736, ease(part(q, 0.92, 1))]; s.on = k > 0.9 ? touchers(750, 0) : null; s.glow = ease(part(q, 0.92, 1));
    if (q > 0.97) tag(0, s, 750, -46, 8, t("对齐", "Aligned"), "is-ok", "u"); else none(0); state = s;
  }

  /* ---------- Hands ---------- */
  var pen = null;
  function find(e) { var r = cv.getBoundingClientRect(); hand = [e.clientX - r.left, e.clientY - r.top]; ask(); }
  window.addEventListener("pointermove", function (e) { if (e.pointerType === "touch" || !live) return; over = e.target === cv; find(e); draw(); }, { passive: true });
  cv.addEventListener("pointermove", function (e) { if (e.pointerType === "touch") { over = true; find(e); draw(); } });
  cv.addEventListener("pointerdown", function (e) { over = true; find(e); press = true; pen = null; if (tool >= 0 && items[tool].dataset.tool === "n" && e.pointerType === "mouse") { e.preventDefault(); cv.setPointerCapture(e.pointerId); } draw(); });
  ["pointerup", "pointercancel"].forEach(function (n) { window.addEventListener(n, function () { press = false; pen = null; }); });
  document.documentElement.addEventListener("pointerleave", function (e) { if (e.pointerType === "touch") return; hand = null; over = false; ask(); });
  function draw() {
    if (!press || !state || tool < 0 || items[tool].dataset.tool !== "n" || live !== root) return; var p = glass.under(state, hand[0], hand[1], 54); if (p[0] < -40 || p[0] > UI.W + 40) { pen = null; return; }
    if (pen) { glass.stroke(pen, p); was = ""; if (!drawn) { drawn = true; stage.classList.add("is-drawn"); } } pen = p;
  }
  var wipe = $("[data-wipe]", root); wipe.addEventListener("click", function () { glass.wipe(); drawn = false; stage.classList.remove("is-drawn"); was = ""; ask(); });
  function turn(n) { mode = n === undefined ? (mode + 1) % 3 : n; ask(); }
  cv.addEventListener("click", function () { if (tool >= 0 && items[tool].dataset.tool === "g") turn(); });
  function go(i) { window.scrollTo({ top: window.scrollY + root.getBoundingClientRect().top + AT[i] * window.innerHeight, behavior: calm ? "instant" : "smooth" }); }
  items.forEach(function (e, i) { $("button", e).addEventListener("click", function () { go(i); }); });
  /* arriving with the Tab key: bring what has the focus into view */
  list.addEventListener("focusin", function (e) { if (!e.target.matches(":focus-visible")) return; var i = items.indexOf(e.target.closest("[data-tool]")); if (i >= 0 && i !== tool) go(i); });
  $(".pane-in", stage).addEventListener("focusin", function (e) { if (goal > 0.3 && e.target.matches(":focus-visible")) window.scrollTo({ top: 0, behavior: "instant" }); });
  document.addEventListener("keydown", function (e) {
    if (e.repeat || e.metaKey || e.ctrlKey || e.altKey || live !== root || /^(INPUT|TEXTAREA|SELECT)$/.test(e.target.tagName)) return; var k = e.key.toLowerCase(), i = items.findIndex(function (x) { return x.dataset.tool === k; });
    if (i < 0 || goal > LEN - 0.02 && root.getBoundingClientRect().bottom < window.innerHeight * 0.5) return; if (i === tool && k === "g") turn(); else go(i);
  });

  function again() { measure(); was = ""; ask(); }
  window.addEventListener("scroll", ask, { passive: true }); window.addEventListener("resize", again); new MutationObserver(again).observe(html, { attributes: true, attributeFilter: ["data-theme"] }); mm("(prefers-color-scheme: dark)").addEventListener("change", again);
  document.addEventListener("visibilitychange", function () { then = 0; ask(); });
  /* the browser took the graphics away: leave nothing of the show behind, so the page reads as it does without WebGL */
  cv.addEventListener("webglcontextlost", function (e) {
    e.preventDefault(); html.classList.remove("has-glass"); html.classList.add("no-glass"); cv.remove(); box.remove(); live = null; ask = go = function () {};
    list.removeAttribute("style"); list.classList.remove("is-open"); stage.classList.remove("is-past", "is-drawn"); $("[data-top]").classList.remove("is-over"); items.forEach(function (x) { x.classList.remove("is-on"); $("button", x).removeAttribute("aria-current"); });
  });
  measure(); ask(); if (document.fonts && document.fonts.ready) document.fonts.ready.then(again);

  /* ---------- The rest of the page ---------- */
  function rest() {
    var top = $("[data-top]");
    function head() { top.classList.toggle("is-stuck", html.classList.contains("has-glass") ? (stage.getBoundingClientRect().top < -24 && last.getBoundingClientRect().top > 60) || $("h2", last).getBoundingClientRect().top < 72 : window.scrollY > 24); } window.addEventListener("scroll", head, { passive: true }); head();
    var rows = all("[data-row]");
    rows.forEach(function (r) { var b = $("button", r), p = document.getElementById(b.getAttribute("aria-controls")); b.addEventListener("click", function () { open(r, b.getAttribute("aria-expanded") !== "true"); }); p.hidden = true; });
    function open(r, on) { var b = $("button", r); b.setAttribute("aria-expanded", String(on)); document.getElementById(b.getAttribute("aria-controls")).hidden = !on; r.classList.toggle("is-open", on); }
    function hash() { var id = decodeURIComponent(location.hash.slice(1)), e = id && document.getElementById(id); if (!e) return null; rows.forEach(function (r) { if ($("button", r).getAttribute("aria-controls") === id) open(r, true); }); if (e.tagName === "DETAILS") e.open = true; return e.closest("[data-panel]") ? e.closest("[data-panel]").previousElementSibling || e : e; }
    function follow() { var e = hash(); if (e) requestAnimationFrame(function () { e.scrollIntoView({ block: "start", behavior: "instant" }); }); }
    window.addEventListener("hashchange", follow);
    /* the same link a second time does not change the address */
    document.addEventListener("click", function (e) { var a = e.target.closest('a[href^="#"]'); if (a && a.hash === location.hash) follow(); });
    var goal = hash(), left = 8, timer = goal && setInterval(function () { goal.scrollIntoView({ block: "start", behavior: "instant" }); if (!--left) clearInterval(timer); }, 200);
    if (timer) ["wheel", "touchstart", "keydown", "mousedown"].forEach(function (n) { window.addEventListener(n, function () { clearInterval(timer); }, { once: true, passive: true }); });
    if (!calm) { var see = new IntersectionObserver(function (l) { l.forEach(function (e) { if (e.isIntersecting) { e.target.classList.add("is-in"); see.unobserve(e.target); } }); }, { rootMargin: "0px 0px -8% 0px" }); all("[data-rise]").forEach(function (e) { if (e.getBoundingClientRect().top > window.innerHeight) { e.classList.add("will-rise"); see.observe(e); } }); }
  }
})();
