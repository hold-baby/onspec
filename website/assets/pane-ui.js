/* Onspec website — what lies under the glass: a small lamp shop, drawn at 1280 × 800 on a 12-column grid, plus the two
 * things that go on the sheets themselves, the ruler's etched scale and the hand-drawn notes. Everything is drawn here;
 * the button is drawn where it belongs and the glass shifts it by the two pixels, so the mistake is real and can be closed. */
(function () {
  "use strict";
  var W = 1280, H = 800, COL = 750, L = 64, R = 1216;
  /* the edges the tools can find: x, y, width, height */
  var BOXES = [[0, 0, W, H], [L, 96, 662, 640], [COL, 372, 104, 104], [870, 372, 104, 104], [990, 372, 104, 104], [COL, 508, 466, 64], [COL, 676, 466, 60]];

  function round(c, x, y, w, h, r) { c.beginPath(); if (c.roundRect) c.roundRect(x, y, w, h, r); else c.rect(x, y, w, h); }
  function soft(c, x, y, r0, r1, stops) { var g = c.createRadialGradient(x, y, r0, x, y, r1); stops.forEach(function (s) { g.addColorStop(s[0], s[1]); }); return g; }

  /* A frosted globe on a turned base, on a table, in front of a wall it lights. s is the size of the globe. */
  function lamp(c, x, y, w, h, s, tone) {
    c.save(); round(c, x, y, w, h, w > 200 ? 14 : 8); c.clip();
    var wall = tone.wall, cx = x + w * tone.at, floor = y + h * 0.80, cy = floor - s * 1.42;
    var g = c.createLinearGradient(x, y, x + w * 0.5, floor); g.addColorStop(0, wall[0]); g.addColorStop(1, wall[1]); c.fillStyle = g; c.fillRect(x, y, w, h);
    c.fillStyle = soft(c, cx, cy, s * 0.6, s * 4.6, [[0, tone.glow + ".78)"], [0.3, tone.glow + ".34)"], [0.65, tone.glow + ".10)"], [1, tone.glow + "0)"]]); c.fillRect(x, y, w, h);
    g = c.createLinearGradient(x, floor, x, y + h); g.addColorStop(0, wall[2]); g.addColorStop(1, wall[3]); c.fillStyle = g; c.fillRect(x, floor, w, h);
    c.save(); c.beginPath(); c.rect(x, floor, w, h); c.clip(); c.translate(cx, floor); c.scale(1, 0.24); c.fillStyle = soft(c, 0, s * 0.5, 0, s * 3.4, [[0, tone.glow + ".62)"], [0.45, tone.glow + ".2)"], [1, tone.glow + "0)"]]); c.fillRect(-w, -h, w * 2, h * 8); c.restore();
    /* the shadow of the base, then the base: a short column of pale stone */
    var bw = s * 0.46, by = floor + s * 0.13, bt = cy + s * 0.86;
    c.save(); c.translate(cx, by); c.scale(1, 0.2); c.fillStyle = soft(c, 0, 0, bw * 0.4, bw * 2, [[0, "rgba(30,24,18,.62)"], [0.4, "rgba(30,24,18,.28)"], [1, "rgba(30,24,18,0)"]]); c.fillRect(-w, -h * 3, w * 2, h * 6); c.restore();
    g = c.createLinearGradient(cx - bw, 0, cx + bw, 0); tone.base.forEach(function (k, i) { g.addColorStop(i / (tone.base.length - 1), k); }); c.fillStyle = g;
    c.beginPath(); c.moveTo(cx - bw, bt); c.lineTo(cx - bw, by); c.ellipse(cx, by, bw, bw * 0.2, 0, Math.PI, 0, true); c.lineTo(cx + bw, bt); c.closePath(); c.fill();
    g = c.createLinearGradient(0, bt, 0, by + bw * 0.2); g.addColorStop(0, "rgba(255,246,226,.72)"); g.addColorStop(0.35, "rgba(255,246,226,.12)"); g.addColorStop(1, "rgba(20,16,12,.18)"); c.fillStyle = g; c.fill();
    /* the globe: opal glass, brightest a little below the middle where the bulb is, darker where it turns away */
    c.fillStyle = soft(c, cx, cy + s * 0.08, 0, s * 1.06, [[0, "#fffdf6"], [0.5, "#fffaee"], [0.8, "#fbf1dc"], [0.94, "#f0e2c6"], [1, "#dccbab"]]); c.beginPath(); c.arc(cx, cy, s, 0, 7); c.fill();
    c.fillStyle = soft(c, cx - s * 0.42, cy - s * 0.5, 0, s * 0.6, [[0, "rgba(255,255,255,.85)"], [0.3, "rgba(255,255,255,.3)"], [1, "rgba(255,255,255,0)"]]); c.beginPath(); c.arc(cx, cy, s, 0, 7); c.fill();
    c.restore();
  }
  var DUSK = { at: 0.5, wall: ["#34302c", "#23201e", "#1c1a18", "#100f0e"], glow: "rgba(255,224,170,", base: ["#1b1917", "#4d4740", "#75695d", "#39342f", "#13110f"] };
  var STONE = { at: 0.5, wall: ["#cfcac2", "#b9b3a9", "#a9a298", "#8f887d"], glow: "rgba(255,244,220,", base: ["#8d867b", "#cbc4b8", "#e6e0d5", "#b7b0a4", "#7c756b"] };
  var NIGHT = { at: 0.5, wall: ["#3b3835", "#2b2927", "#201e1c", "#171513"], glow: "rgba(255,226,176,", base: ["#1d1b19", "#4a4541", "#6b655e", "#393531", "#141210"] };
  var CLAY = { at: 0.5, wall: ["#c4b3a6", "#aa978a", "#947f72", "#7b685c"], glow: "rgba(255,236,212,", base: ["#5c4438", "#9d7c6a", "#bd9a86", "#80614f", "#4b372d"] };

  /* The shop. Text comes from the page so it is in the reader's language. */
  function shop(c, t, font, dark) {
    var ink = dark ? "#f1eee8" : "#191817", mute = dark ? "#98928a" : "#77736c", line = dark ? "#3b3835" : "#dedad3";
    function type(s, x, y, size, weight, fill, track, align) { c.font = weight + " " + size + "px " + font; c.textAlign = align || "left"; c.textBaseline = "alphabetic"; if ("letterSpacing" in c) c.letterSpacing = (track || 0) * size + "px"; c.fillStyle = fill || ink; c.fillText(s, x, y); }
    c.fillStyle = dark ? "#151412" : "#faf9f7"; c.fillRect(0, 0, W, H);
    type(t.brand, L, 58, 24, 600, ink, -0.02);
    var x = R; t.nav.slice().reverse().forEach(function (s) { type(s, x, 57, 17, 400, mute, 0, "right"); x -= c.measureText(s).width + 34; });
    lamp(c, L, 96, 662, 640, 158, dark ? DUSK : STONE);
    type(t.kind, COL, 114, 18, 400, mute);
    type(t.name, COL - (t.zh ? 4 : 5), 186, 68, 600, ink, -0.035);
    type(t.price, COL - 1, 240, 30, 400, ink, -0.01);
    t.about.forEach(function (s, i) { type(s, COL, 294 + i * 32, 20, 400, mute); });
    [STONE, NIGHT, CLAY].forEach(function (k, i) { lamp(c, COL + i * 120, 372, 104, 104, 24, k); });
    c.strokeStyle = ink; c.lineWidth = 2; round(c, COL + 1, 373, 102, 102, 7); c.stroke();
    c.strokeStyle = line; c.lineWidth = 2; round(c, COL + 1, 509, 464, 62, 9); c.stroke();
    type(t.size, COL + 22, 547, 19, 500, ink); type(t.much, R - 54, 547, 19, 400, mute, 0, "right");
    c.strokeStyle = mute; c.lineCap = "round"; c.lineJoin = "round"; c.beginPath(); c.moveTo(R - 36, 537); c.lineTo(R - 30, 543); c.lineTo(R - 24, 537); c.stroke();
    c.fillStyle = "#8f9a86"; c.beginPath(); c.arc(COL + 5, 621, 5, 0, 7); c.fill(); type(t.stock, COL + 20, 628, 18, 400, mute);
    c.fillStyle = ink; round(c, COL, 676, 466, 60, 9); c.fill();
    type(t.buy, COL + 233, 713, 20, 500, dark ? "#191817" : "#fff", 0, "center");
  }

  /* The scale etched along the top and the left edge of the sheet. White on nothing: the glass decides how it catches light. */
  function etch(c, P, font) {
    function tick(i, len, w) { c.fillRect(i - w / 2, -P.out + 9, w, len); }
    c.fillStyle = "#fff"; c.textBaseline = "alphabetic"; c.font = "500 13px " + font;
    for (var i = 0; i <= W; i += 10) tick(i, i % 100 ? i % 50 ? 9 : 15 : 23, i % 100 ? 1.2 : 1.6);
    for (i = 0; i <= H; i += 10) { var n = i % 100 ? i % 50 ? 9 : 15 : 23; c.fillRect(-P.out + 9, i - (i % 100 ? 0.6 : 0.8), n, i % 100 ? 1.2 : 1.6); }
    c.textAlign = "left"; for (i = 0; i < W; i += 100) c.fillText(String(i), i + 6, -P.out + 32);
    for (i = 100; i < H; i += 100) { c.save(); c.translate(-P.out + 32, i - 6); c.rotate(-Math.PI / 2); c.fillText(String(i), 0, 0); c.restore(); }
  }

  /* Notes on the notes sheet: a box, an arrow, three numbers and a word. */
  function notes(c, t, font) {
    var red = "#e0322b"; c.strokeStyle = red; c.fillStyle = red; c.lineCap = "round"; c.lineJoin = "round"; c.lineWidth = 5;
    round(c, 734, 116, 300, 142, 14); c.stroke();
    c.beginPath(); c.moveTo(560, 612); c.bezierCurveTo(600, 676, 660, 706, 728, 706); c.stroke(); c.beginPath(); c.moveTo(706, 688); c.lineTo(730, 706); c.lineTo(708, 726); c.stroke();
    [[734, 116, 1], [1110, 424, 2], [560, 586, 3]].forEach(function (n) { c.fillStyle = red; c.beginPath(); c.arc(n[0], n[1], 21, 0, 7); c.fill(); c.fillStyle = "#fff"; c.font = "600 24px " + font; c.textAlign = "center"; c.textBaseline = "middle"; c.fillText(String(n[2]), n[0], n[1] + 1); });
    c.textAlign = "left"; c.textBaseline = "alphabetic"; c.fillStyle = red; c.font = "600 25px " + font; c.fillText(t.note, 592, 595);
  }
  window.OnspecPaneUI = { W: W, H: H, COL: COL, L: L, R: R, BOXES: BOXES, BUTTON: 6, shop: shop, etch: etch, notes: notes };
})();
