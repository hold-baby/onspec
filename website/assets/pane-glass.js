/* Onspec website — the glass. One picture, worked out per point on the graphics chip: a display lying on a table with the
 * lamp shop running on it, and over it up to five sheets of clear glass, one per tool, plus the magnifier, a thick block.
 * Every point follows one line of sight down through the sheets: it bends going in and coming out (index 1.5), picks up
 * what the lamps above reflect, is tinted by how much glass it crosses, and finally lands on the screen, where the sheets
 * and the lines on them throw their soft shadows. All shapes are flat and parallel, so nothing is guessed and edges stay
 * smooth at any size. No library. */
(function () {
  "use strict";
  var VERT = "#version 300 es\nin vec2 a;void main(){gl_Position=vec4(a,0.,1.);}";
  var FRAG = `#version 300 es
precision highp float; precision highp int; precision mediump sampler2DArray;
out vec4 O;
uniform vec2 uRes, uShift; uniform vec3 uCam, uR, uU, uF, uBg, uInk; uniform float uFoc, uFd, uAp, uDark, uSeed, uThick, uOut;
uniform sampler2DArray uT;
const int N = 5;
uniform float uZ[N], uA[N], uDraw[N]; uniform int uKind[N];
uniform vec4 uG;      /* guides: x, y1, y2, how green */
uniform vec4 uM;      /* measure: x, y, and how far the four arms have grown */
uniform vec4 uE;      /* its four ends: left, right, top, bottom */
uniform vec4 uBox;    /* the box around the thing measured */
uniform vec4 uD;      /* mockup: offset x, y, difference, size of the step */
uniform vec4 uL;      /* magnifier: x, y, half its side, times */
uniform vec3 uLz;     /* its underside, its thickness, how much there is of it */
uniform float uOff;   /* how far the button is out, in pixels of the page */
uniform float uGlow, uPool;
uniform vec4 uS[4];   /* edges standing on the guide, or almost: x, from, to, 1 on it / 2 beside it */
uniform vec3 uGr;     /* which grid: 12 columns, 8 pt squares, 44 pt rows */
uniform sampler2D uPen;
const vec2 C = vec2(640., 400.);
const vec2 LS = vec2(.34, .52);   /* the main lamp hangs up and to the left: shadows go right and down */

float rr(vec2 p, vec2 b, float r) { vec2 q = abs(p - C) - b + r; return length(max(q, 0.)) + min(max(q.x, q.y), 0.) - r; }
vec2 rn(vec2 p, vec2 b, float r) { vec2 d = p - C, q = abs(d) - b + r, s = vec2(d.x < 0. ? -1. : 1., d.y < 0. ? -1. : 1.); if (q.x > 0. && q.y > 0.) return normalize(q) * s; return q.x > q.y ? vec2(s.x, 0.) : vec2(0., s.y); }
float hash(vec2 p) { vec3 q = fract(vec3(p.xyx) * .1031); q += dot(q, q.yzx + 33.33); return fract((q.x + q.y) * q.z); }
float bx(float d, float w, float s) { return smoothstep(w + s, w - s, abs(d)); }

/* The studio: a wide lamp overhead, a tall narrow one on the right, dark cards at the sides so that glass has something to show. */
vec3 room(vec3 r) {
  float up = clamp(r.z, 0., 1.); vec2 u = r.xy / max(r.z, .06);
  float big = bx(u.x + .55, .95, .22) * bx(u.y + 1.15, .5, .16), tall = bx(u.x - 1.9, .16, .07) * bx(u.y + .2, 1.8, .4), low = bx(u.y - 1.5, .10, .05) * bx(u.x + .2, 1.6, .5);
  vec3 lamp = vec3(1., .985, .955);
  if (uDark > .5) return vec3(.018, .0175, .017) + lamp * (big * 1.25 + tall * .9 + low * .5) + vec3(.05, .049, .047) * smoothstep(.2, 1., up);
  return mix(vec3(.17, .166, .158), vec3(.60, .592, .575), smoothstep(-.1, .85, up)) + lamp * (big * 1.35 + tall * .85 + low * .5);
}

/* The same lamps seen in a level face: they hang at a real height, so the reflection moves across the glass and has an edge. */
vec3 sky(vec2 p, float z, vec3 r) {
  vec2 q = p + r.xy / max(r.z, .12) * (1500. - z) - vec2(120., -1750.); q = mat2(.94, .34, -.34, .94) * q; vec3 lamp = vec3(1., .985, .955);
  float big = bx(q.x, 950., 420.) * bx(q.y, 430., 330.) * (.72 + .28 * smoothstep(-900., 900., q.x)), bar = bx(q.x - 1900., 60., 50.) * bx(q.y - 200., 1500., 500.);
  return (uDark > .5 ? vec3(.012) : vec3(.10, .098, .094)) + lamp * (big * (uDark > .5 ? .74 : 1.4) + bar * .9);
}

/* what the sheets do to the light that reaches p at height z */
vec3 shade(vec2 p, float z) {
  vec3 m = vec3(1.);
  for (int i = 0; i < N; i++) {
    float a = uA[i], h = uZ[i] - uThick - z; if (a < .004 || h < 0.) continue;
    vec2 q = p - LS * h; float bl = 5. + h * .26, sd = rr(q, C + uOut, 22.), k = 1. / (1. + h * .012);
    float ins = smoothstep(bl, -bl, sd), rim = exp(-pow((sd + bl * .2) / (bl * .7 + 5.), 2.)), hot = exp(-pow((sd - bl * .95) / (bl * .5 + 4.), 2.));
    m *= 1. - a * ((uDark > .5 ? .16 : .07) * ins + (.16 + .22 * k) * rim * (uDark > .5 ? .8 : 1.)); m += a * hot * .12 * k * (uDark > .5 ? .3 : 1.);
    if (uKind[i] == 0) {
      float w = 5. + h * .10, on = uDraw[i] * a * smoothstep(bl, -bl, sd) * min(1., 9. / w); vec3 tint = mix(vec3(.16, .80, .82), vec3(.72, .22, .66), uG.w);
      m *= 1. - on * .8 * (tint * exp(-pow((q.x - uG.x) / w, 2.)) + vec3(.16, .80, .82) * .5 * (exp(-pow((q.y - uG.y) / w, 2.)) + exp(-pow((q.y - uG.z) / w, 2.))));
    }
    if (uKind[i] == 2) { float w = 10. + h * .16, x = mod(q.x - 64. + 12., 98.) - 49.; m *= 1. - vec3(.03, .11, .105) * uGr.x * uDraw[i] * a * smoothstep(37. + w, 37. - w, abs(x - 0.)) * ins; }
  }
  return m;
}

/* the page under the glass; the button stands uOff pixels to the right of where it was drawn */
vec3 page(vec2 p, vec2 jx, vec2 jy) { if (p.x > 738. && p.x < 1240. && p.y > 664. && p.y < 748.) p.x -= uOff; return textureGrad(uT, vec3(p / vec2(1280., 800.), 0.), jx / vec2(1280., 800.), jy / vec2(1280., 800.)).rgb; }

vec4 over(vec4 a, vec3 c, float k) { k = clamp(k, 0., 1.); return vec4(a.rgb + c * k * (1. - a.a), a.a + k * (1. - a.a)); }
float ln(float d, float w, float aa) { w = max(w, aa * .62); return clamp((w - abs(d)) / max(aa, 1e-3) + .5, 0., 1.); }

/* what is drawn on a sheet, at p; premultiplied */
vec4 marks(int kind, vec2 p, vec2 jx, vec2 jy, float coc) {
  vec4 c = vec4(0.); float ax = length(vec2(jx.x, jy.x)) + coc, ay = length(vec2(jx.y, jy.y)) + coc; vec2 g1 = jx, g2 = jy; float f = max(length(jx), length(jy)); if (coc > f) { g1 *= coc / f; g2 *= coc / f; }
  if (kind == 0) {
    vec2 sz = 2. * (C + uOut), q = (p + uOut) / sz; float t = textureGrad(uT, vec3(q, 1.), g1 / sz, g2 / sz).a; c = over(c, uInk, t * (uDark > .5 ? .86 : .80));
    vec3 col = mix(vec3(.84, .035, .022), vec3(.02, .47, .13), uG.w), red = vec3(.84, .035, .022);
    c = over(c, col, ln(p.x - uG.x, .9, ax)); c = over(c, red, .85 * ln(p.y - uG.y, .7, ay)); c = over(c, red, .85 * ln(p.y - uG.z, .7, ay));
    for (int i = 0; i < 4; i++) if (uS[i].w > .5) c = over(c, uS[i].w < 1.5 ? vec3(.02, .47, .13) : vec3(.95, .30, .01), ln(p.x - uS[i].x, 2.4, ax) * smoothstep(-ay, ay, min(p.y - uS[i].y, uS[i].z - p.y)));
    c = over(c, col, uGlow * .20 * exp(-pow((p.x - uG.x) / (7. + ax), 2.)));
  } else if (kind == 1) {
    vec3 t = vec3(.0, .30, .27); vec4 e = vec4(mix(uM.x, uE.x, uM.z), mix(uM.x, uE.y, uM.z), mix(uM.y, uE.z, uM.z), mix(uM.y, uE.w, uM.z));
    float ox = step(e.x, p.x) * step(p.x, e.y), oy = step(e.z, p.y) * step(p.y, e.w);
    vec2 bc = (uBox.xy + uBox.zw) * .5, bh = (uBox.zw - uBox.xy) * .5, q = abs(p - bc) - bh; float bd = max(q.x, q.y);
    c = over(c, t, (uBox.z - uBox.x > 1200. ? .03 : .16) * step(bd, 0.) * uM.w); c = over(c, t, uM.w * ln(bd, 1.1, (ax + ay) * .5));
    c = over(c, t, ox * ln(p.y - uM.y, 1.1, ay)); c = over(c, t, oy * ln(p.x - uM.x, 1.1, ax));
    float tx = step(abs(p.y - uM.y), 11.), ty = step(abs(p.x - uM.x), 11.);
    c = over(c, t, tx * (ln(p.x - e.x, 1.1, ax) + ln(p.x - e.y, 1.1, ax))); c = over(c, t, ty * (ln(p.y - e.z, 1.1, ay) + ln(p.y - e.w, 1.1, ay)));
    float r = length(p - uM.xy); c = vec4(0.) + mix(c, vec4(t, 1.), smoothstep(7. + ax, 7. - ax, r));
  } else if (kind == 2) {
    vec3 red = vec3(.84, .035, .022); float x = mod(p.x - 64. + 12., 98.) - 12., in1 = step(63., p.x) * step(p.x, 1217.), in2 = step(0., p.x) * step(p.x, 1280.) * step(0., p.y) * step(p.y, 800.);
    c = over(c, vec3(.84, .06, .045), uGr.x * in1 * (uDark > .5 ? .045 : .105) * smoothstep(-ax, ax, x) * smoothstep(74. + ax, 74. - ax, x)); c = over(c, red, uGr.x * in1 * .62 * (ln(x, .5, ax) + ln(x - 74., .5, ax)));
    vec2 q = mod(p + 4., 8.) - 4., w = mod(p + 4., 40.) - 4.; c = over(c, red, uGr.y * in2 * .20 * max(ln(q.x, .35, ax), ln(q.y, .35, ay))); c = over(c, red, uGr.y * in2 * .42 * max(ln(w.x, .45, ax), ln(w.y, .45, ay)));
    float y = mod(p.y - 8., 88.); c = over(c, vec3(.84, .06, .045), uGr.z * in2 * (uDark > .5 ? .042 : .10) * smoothstep(-ay, ay, y) * smoothstep(44. + ay, 44. - ay, y)); c = over(c, red, uGr.z * in2 * .5 * max(ln(y, .5, ay), ln(y - 44., .5, ay)));
  } else if (kind == 4) { c = textureGrad(uT, vec3(p / vec2(1280., 800.), 2.), g1 / vec2(1280., 800.), g2 / vec2(1280., 800.)); vec4 i = texture(uPen, p / vec2(1280., 800.)); c = i + c * (1. - i.a); }
  return c;
}

void main() {
  vec2 s = gl_FragCoord.xy - uRes * .5 - uShift; vec3 d = uF * uFoc + uR * s.x + uU * s.y, dn = normalize(d); float grain = hash(gl_FragCoord.xy + uSeed);
  vec3 T = vec3(1.), col = vec3(0.); vec2 off = vec2(0.), sx = (uR.xy - d.xy * uR.z / d.z) / d.z, sy = (uU.xy - d.xy * uU.z / d.z) / d.z;
  #define HIT(h) (uCam.xy + d.xy * (((h) - uCam.z) / d.z) + off)
  float cz = -dn.z, F0 = .04 + .96 * pow(1. - cz, 5.); vec3 g = refract(dn, vec3(0., 0., 1.), 1. / 1.52); vec2 gs = g.xy / -g.z; /* sideways per unit of depth inside the glass */
  float t, coc;

  /* ---- the magnifier: a thick block, polished edges, one page pixel per square ---- */
  if (uLz.z > .003) {
    float zt = uLz.x + uLz.y; t = (zt - uCam.z) / d.z; vec2 jx = sx * (zt - uCam.z), jy = sy * (zt - uCam.z); coc = uAp * abs(t * uFoc - uFd);
    vec2 p = HIT(zt), b = HIT(uLz.x), h = vec2(uL.z), c0 = uL.xy - C; float aa = (length(jx) + length(jy)) * .5 + coc;
    float r = uL.z * .24, st = rr(p - c0, h, r), sb = rr(b - c0, h, r), sm = min(min(st, sb), min(rr(mix(p, b, .33) - c0, h, r), rr(mix(p, b, .66) - c0, h, r)));
    float cov = smoothstep(aa, -aa, sm) * uLz.z, top = smoothstep(aa, -aa, st), be = uL.z * .15, rim = smoothstep(-be, 0., st) * top; vec2 n2 = rn(p - c0, h, r);
    vec3 L, TT = vec3(0.);
    vec2 q = uL.xy + (p + gs * uLz.y * .16 - uL.xy) / uL.w - n2 * rim * rim * be * 1.5 / uL.w * 3., cell = floor(q), f = fract(q); float px = aa / uL.w;
    vec3 m = page(cell + .5, vec2(.8, 0.), vec2(0., .8));
    vec2 gd = min(f, 1. - f); float grid = max(ln(gd.x, .012, px), ln(gd.y, .012, px)); m = mix(m, vec3(dot(m, vec3(.33)) > .3 ? .52 : .26), grid * .42);
    float gap = step(uG.x, cell.x + .5) * step(cell.x + .5, uG.x + uOff) * step(676., cell.y + .5) * step(cell.y + .5, 736.);
    m = mix(m, vec3(.88, .24, .012), gap * .92 * step(.02, uOff)); vec3 gc = mix(vec3(.84, .035, .022), vec3(.02, .47, .13), uG.w); m = mix(m, gc, ln(q.x - uG.x, .10, px));
    vec3 nb = normalize(vec3(n2 * rim * 1.1, 1.)); float fr = .04 + .96 * pow(1. - max(dot(-dn, nb), 0.), 5.); L = m * (1. - rim * .18) + mix(sky(p, zt, reflect(dn, vec3(0., 0., 1.))), room(reflect(dn, nb)), rim) * (fr * 1.6 + rim * .22);
    float zz = clamp((length(p - b) < 1. ? 0. : max(st, 0.) / max(length(p - b), 1.)), 0., 1.); vec2 ne = rn(mix(p, b, .5) - c0, h, r); vec3 rs = reflect(dn, normalize(vec3(ne, .12)));
    vec3 side = mix(room(rs) * vec3(.80, .86, .84), room(normalize(vec3(-ne * .6 + dn.xy, .8))) * vec3(.52, .60, .58), .5) + .8 * exp(-pow(zz / .07, 2.)) + .35 * exp(-pow((zz - 1.) / .06, 2.));
    L = mix(side, L, top); L += exp(-pow((st + 1.5) / (1.4 + aa), 2.)) * .55 * uLz.z;
    col += T * cov * L; T *= 1. - cov;
  }

  /* ---- the sheets, from the top one down ---- */
  for (int i = 0; i < N; i++) {
    float a = uA[i]; if (a < .004) continue; float zt = uZ[i], zb = zt - uThick;
    t = (zt - uCam.z) / d.z; vec2 jx = sx * (zt - uCam.z), jy = sy * (zt - uCam.z); coc = uAp * abs(t * uFoc - uFd);
    vec2 h = C + uOut, p = HIT(zt), b = HIT(zb); float st = rr(p, h, 22.), sb = rr(b, h, 22.), sm = min(min(st, sb), min(rr(mix(p, b, .33), h, 22.), rr(mix(p, b, .66), h, 22.)));
    vec2 n2 = rn(mix(p, b, .5), h, 22.), nt = rn(p, h, 22.); float aa = length(vec2(dot(jx, n2), dot(jy, n2))) * .75 + coc, cov = smoothstep(aa, -aa, sm) * a; if (cov < .002) continue;
    float at = length(vec2(dot(jx, nt), dot(jy, nt))) * .75 + coc, top = smoothstep(at, -at, st);
    /* through the top: in, across, out. Where the line meets a side wall on the way it is thrown back in, which is the bright second edge of real glass */
    vec2 e = p + gs * uThick; float in2 = rr(e, h, 22.), wall = smoothstep(-aa, aa, in2) * top, be = 5., rim = smoothstep(-be, 0., st) * top; vec2 ni = rn(e, h, 22.);
    vec3 refl = mix(sky(p, zt, reflect(dn, vec3(0., 0., 1.))), room(reflect(dn, normalize(vec3(nt * .9, 1.)))), rim), tint = vec3(.965, .982, .976);
    vec3 LT = refl * min(F0 * 2.1, 1.) * (1. + rim * 1.2), TT = tint * (1. - min(F0 * 1.2, .9)) * (1. - rim * .16);
    vec4 m = marks(uKind[i], p, jx, jy, coc) * uDraw[i] * smoothstep(1., -1., st); LT = LT * (1. - m.a * .5) + m.rgb; TT *= 1. - m.a;
    if (uKind[i] == 3 && uDraw[i] > .003) { /* the mockup: the page itself laid on top and subtracted */
      vec2 u = p - uD.xy; float inx = smoothstep(aa, -aa, rr(u, C, 3.)), k = inx * uDraw[i]; vec3 A = textureGrad(uT, vec3(u / vec2(1280., 800.), 0.), jx / vec2(1280., 800.), jy / vec2(1280., 800.)).rgb;
      float zs = zt; vec2 under = p; vec3 B = page(under, jx, jy) * step(0., p.x) * step(p.x, 1280.) * step(0., p.y) * step(p.y, 800.); vec3 df = abs(sqrt(A) - sqrt(B)); df *= df; df = mix(A, df * 1.5, uD.z); k *= mix(.80, 1., uD.z);
      LT = LT * (1. - k * .4) + df * k; TT *= 1. - k;
    }
    vec3 back = room(reflect(g, vec3(-ni, 0.))); vec3 tir = (uDark > .5 ? back * vec3(.55, .66, .62) * .9 + .012 : mix(back, uBg, .35) * vec3(.62, .73, .70)); LT = mix(LT, tir * 1. + refl * F0, wall * .82); TT = mix(TT, vec3(.10, .13, .12), wall * .82);
    /* the side of the sheet: long way through the glass, so it takes on the faint green of real plate glass */
    float zz = clamp(max(st, 0.) / max(length(vec2(dot(p - b, n2), 0.)), .5), 0., 1.); vec3 rs = reflect(dn, vec3(n2, 0.)), rt = refract(dn, vec3(n2, 0.), 1. / 1.52); float fs = .04 + .96 * pow(1. - max(dot(-dn, vec3(n2, 0.)), 0.), 5.);
    vec3 deep = uDark > .5 ? vec3(.020, .034, .031) + room(vec3(rt.xy, -rt.z)) * vec3(.22, .30, .28) : uBg * vec3(.34, .46, .43) + room(vec3(rt.xy, -rt.z)) * vec3(.14, .19, .18);
    deep *= .72 + .55 * smoothstep(0., 1., zz) ; vec3 SL = deep + room(rs) * (fs * 1.2 + .05) + (uDark > .5 ? .55 : .75) * exp(-pow((zz - .06) / .10, 2.)) + (uDark > .5 ? .18 : .30) * exp(-pow((zz - .95) / .08, 2.));
    vec3 L = mix(SL, LT, top), TR = mix(vec3(.06), TT, top); L += exp(-pow((st + .6) / (.8 + at), 2.)) * (uDark > .5 ? .34 : .50) * smoothstep(0., .5, 1. - abs(dot(nt, normalize(vec2(.55, .83)))) * .4);
    col += T * cov * L; T *= mix(vec3(1.), TR, cov); off += (e - b + nt * rim * rim * -7.) * cov * top * (1. - wall);
    if (T.g < .004) break;
  }

  /* ---- the display: glass front, thin dark bezel, metal body ---- */
  {
    vec2 h = C + 20., p = HIT(0.), b = HIT(-44.), jx = sx * -uCam.z, jy = sy * -uCam.z; t = -uCam.z / d.z; coc = uAp * abs(t * uFoc - uFd); vec2 n2 = rn(mix(p, b, .5), h, 34.); float aa = length(vec2(dot(jx, n2), dot(jy, n2))) * .75 + coc;
    float st = rr(p, h, 34.), sb = rr(b, h, 34.), sm = min(min(st, sb), min(rr(mix(p, b, .33), h, 34.), rr(mix(p, b, .66), h, 34.))), cov = smoothstep(aa, -aa, sm), top = smoothstep(aa, -aa, st);
    if (cov > .002) {
      vec2 g1 = jx, g2 = jy; float f = max(length(jx), length(jy)); if (coc * .8 > f) { g1 *= coc * .8 / f; g2 *= coc * .8 / f; }
      vec3 ui = page(p, g1, g2); float scr = smoothstep(aa, -aa, rr(p, C, 14.)); vec3 sh = shade(p, 0.);
      vec3 face = mix(vec3(.012), ui * sh * (uDark > .5 ? .90 : .98), scr); face += sky(p, 0., reflect(dn, vec3(0., 0., 1.))) * F0 * .30; /* a matte screen */
      float zz = clamp(max(st, 0.) / max(abs(dot(p - b, n2)), .5), 0., 1.), brushed = .94 + .12 * hash(vec2(floor(zz * 46.), 3.)); vec3 rs = reflect(dn, vec3(n2, 0.)); vec3 al = uDark > .5 ? vec3(.16, .158, .155) : vec3(.62, .615, .605);
      float lit = .55 + .45 * dot(n2, normalize(vec2(-.55, -.6))); vec3 body = al * brushed * (.52 + .5 * lit) * mix(1.10, .58, smoothstep(.1, 1., zz)) + room(normalize(vec3(rs.xy, abs(rs.z) + .25))) * al * .34 + .5 * al * exp(-pow((zz - .05) / .05, 2.));
      col += T * cov * mix(body, face, top); T *= 1. - cov;
    }
  }

  /* ---- the table: the colour of the web page, with shadows on it and the lamp's pool of light ---- */
  if (T.g > .002) {
    vec2 p = HIT(-44.); vec3 m = shade(p, -44.); float sh = 1.;
    for (int i = 0; i < 4; i++) { float h = 44. * (float(i) + .5) / 4., bl = 9. + h * .7; sh *= 1. - .105 * smoothstep(bl, -bl, rr(p - LS * h * 1.7, C + 20., 34.)); }
    float far = smoothstep(260., -30., rr(p - vec2(26., 70.), C, 80.)); sh *= 1. - .30 * far * far; sh *= 1. - .34 * exp(-max(rr(p, C + 20., 34.), 0.) / 15.);
    float pool = uPool * exp(-dot((p - C - vec2(-200., -260.)) / vec2(1500., 1150.), (p - C - vec2(-200., -260.)) / vec2(1500., 1150.)));
    vec2 v = gl_FragCoord.xy / uRes; float edge = smoothstep(0., .16, v.y) * smoothstep(1., .9, v.y); vec3 k = mix(vec3(1.), m * sh * (1. + pool), edge);
    col += T * uBg * k; 
  }
  col = max(col, 0.); col = mix(col, 1. - exp(-(col - .8) * 5.) * .2, step(.8, col) * step(uBg, vec3(.79))); /* lamps roll off instead of clipping */
  vec3 o = mix(col * 12.92, 1.055 * pow(max(col, vec3(.0031308)), vec3(1. / 2.4)) - .055, step(.0031308, col));
  O = vec4(o + (grain - .5) / 255. * 1.4, 1.);
}`;

  window.OnspecPane = function (canvas, text, opt) {
    var gl = canvas.getContext("webgl2", { alpha: false, antialias: false, depth: false, stencil: false, powerPreference: "high-performance" }), UI = window.OnspecPaneUI; opt = opt || {};
    if (!gl || !UI) return null;
    function make(type, src) { var s = gl.createShader(type); gl.shaderSource(s, src); gl.compileShader(s); return s; }
    var prog = gl.createProgram(), vs = make(gl.VERTEX_SHADER, VERT), fs = make(gl.FRAGMENT_SHADER, FRAG); gl.attachShader(prog, vs); gl.attachShader(prog, fs); gl.bindAttribLocation(prog, 0, "a"); gl.linkProgram(prog);
    if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) { if (window.console && !gl.isContextLost()) console.warn("Onspec glass:", gl.getShaderInfoLog(fs) || gl.getProgramInfoLog(prog)); return null; }
    gl.useProgram(prog); gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer()); gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW); gl.enableVertexAttribArray(0); gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
    var at = {}; function U(n) { return n in at ? at[n] : (at[n] = gl.getUniformLocation(prog, n)); }
    var P = { out: 78, thick: 20 }, k = opt.small ? 1 : 2, w = UI.W * k, h = UI.H * k, FONT = opt.font, tex = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D_ARRAY, tex); gl.texStorage3D(gl.TEXTURE_2D_ARRAY, Math.floor(Math.log2(w)) + 1, gl.SRGB8_ALPHA8, w, h, 3);
    gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, true);
    var night = !!opt.dark; function fill() { [[function (c) { UI.shop(c, text, FONT, night); }, [k, 0, 0, k, 0, 0]], [function (c) { UI.etch(c, P, FONT); }, [w / (UI.W + 2 * P.out), 0, 0, h / (UI.H + 2 * P.out), P.out * w / (UI.W + 2 * P.out), P.out * h / (UI.H + 2 * P.out)]], [function (c) { UI.notes(c, text, FONT); }, [k, 0, 0, k, 0, 0]]].forEach(function (l, i) {
      var cv = document.createElement("canvas"); cv.width = w; cv.height = h; var c = cv.getContext("2d"); c.setTransform.apply(c, l[1]); l[0](c); gl.texSubImage3D(gl.TEXTURE_2D_ARRAY, 0, 0, 0, i, w, h, 1, gl.RGBA, gl.UNSIGNED_BYTE, cv); cv.width = cv.height = 0;
    }); gl.generateMipmap(gl.TEXTURE_2D_ARRAY); } fill();
    gl.texParameteri(gl.TEXTURE_2D_ARRAY, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR); gl.texParameteri(gl.TEXTURE_2D_ARRAY, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE); gl.texParameteri(gl.TEXTURE_2D_ARRAY, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    var an = gl.getExtension("EXT_texture_filter_anisotropic"); if (an) gl.texParameterf(gl.TEXTURE_2D_ARRAY, an.TEXTURE_MAX_ANISOTROPY_EXT, Math.min(8, gl.getParameter(an.MAX_TEXTURE_MAX_ANISOTROPY_EXT)));
    /* what you draw yourself on the notes sheet */
    var pen = document.createElement("canvas"), pc = pen.getContext("2d"), ink = gl.createTexture(), wet = false; pen.width = UI.W; pen.height = UI.H; pc.lineCap = pc.lineJoin = "round"; pc.strokeStyle = "#e0322b"; pc.lineWidth = 5;
    gl.activeTexture(gl.TEXTURE1); gl.bindTexture(gl.TEXTURE_2D, ink); gl.texStorage2D(gl.TEXTURE_2D, 1, gl.SRGB8_ALPHA8, UI.W, UI.H); [["MIN_FILTER", "LINEAR"], ["MAG_FILTER", "LINEAR"], ["WRAP_S", "CLAMP_TO_EDGE"], ["WRAP_T", "CLAMP_TO_EDGE"]].forEach(function (x) { gl.texParameteri(gl.TEXTURE_2D, gl["TEXTURE_" + x[0]], gl[x[1]]); });
    gl.activeTexture(gl.TEXTURE0); gl.uniform1i(U("uT"), 0); gl.uniform1i(U("uPen"), 1);
    function lin(v) { v /= 255; return v <= 0.04045 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4); }

    /* Where the camera stands for a pose: tilt 0 looks straight down on the page, 90 would look along the table. */
    function eye(s) {
      var a = s.tilt * Math.PI / 180, b = s.turn * Math.PI / 180, ca = Math.cos(a), sa = Math.sin(a), cb = Math.cos(b), sb = Math.sin(b), D = s.dist;
      var R = [cb, sb, 0], Dn = [-sb, cb, 0], up = [-Dn[0] * ca, -Dn[1] * ca, sa], f = [-Dn[0] * sa, -Dn[1] * sa, -ca];
      return { R: R, U: up, F: f, cam: [s.at[0] - f[0] * D, s.at[1] - f[1] * D, s.at[2] - f[2] * D], foc: s.foc, D: D };
    }
    var self = {
      P: P,
      /* page point (x, y, height) → css pixel in the canvas */
      fit: function (s, box, top, to) { /* turn the lens until a box on the page, from the table up to height top, just fills a part of the window */
        var e, lo = [1e9, 1e9], hi = [-1e9, -1e9]; s.foc = 1; e = eye(s); [box[0], box[2]].forEach(function (x) { [box[1], box[3]].forEach(function (y) { [-44, top].forEach(function (z) { var v = [x - e.cam[0], y - e.cam[1], z - e.cam[2]], q = function (a) { return a[0] * v[0] + a[1] * v[1] + a[2] * v[2]; }, d = q(e.F), a = [q(e.R) / d, -q(e.U) / d]; [0, 1].forEach(function (i) { lo[i] = Math.min(lo[i], a[i]); hi[i] = Math.max(hi[i], a[i]); }); }); }); });
        var k = Math.min(to[2] * s.W / (hi[0] - lo[0]), to[3] * s.H / (hi[1] - lo[1])); s.foc = k / s.H; s.sx = to[0] - 0.5 - (lo[0] + hi[0]) / 2 * k / s.W; s.sy = 0.5 - to[1] + (lo[1] + hi[1]) / 2 * k / s.H; return s;
      },
      spot: function (s, x, y, z) { var e = eye(s), v = [x - e.cam[0], y - e.cam[1], z - e.cam[2]], q = function (a) { return a[0] * v[0] + a[1] * v[1] + a[2] * v[2]; }, dz = q(e.F), k = e.foc * s.H / dz; return [s.W / 2 + s.sx * s.W + q(e.R) * k, s.H / 2 - s.sy * s.H - q(e.U) * k, k]; },
      /* css pixel → the page point at height z under it */
      under: function (s, px, py, z) { var e = eye(s), f = e.foc * s.H, x = px - s.W / 2 - s.sx * s.W, y = s.H / 2 - s.sy * s.H - py, d = [0, 1, 2].map(function (i) { return e.F[i] * f + e.R[i] * x + e.U[i] * y; }), t = (z - e.cam[2]) / d[2]; return [e.cam[0] + d[0] * t, e.cam[1] + d[1] * t]; },
      draw: function (s) {
        if (!!s.dark !== night) { night = !!s.dark; fill(); }
        var w = Math.round(s.W * s.dpr), h = Math.round(s.H * s.dpr), e = eye(s); if (canvas.width !== w || canvas.height !== h) { canvas.width = w; canvas.height = h; } gl.viewport(0, 0, w, h);
        gl.uniform2f(U("uRes"), w, h); gl.uniform2f(U("uShift"), s.sx * w, s.sy * h); gl.uniform3fv(U("uCam"), e.cam); gl.uniform3fv(U("uR"), e.R); gl.uniform3fv(U("uU"), e.U); gl.uniform3fv(U("uF"), e.F);
        gl.uniform1f(U("uFoc"), e.foc * h); gl.uniform1f(U("uFd"), s.focus || e.D); gl.uniform1f(U("uAp"), s.blur || 0); gl.uniform1f(U("uDark"), s.dark ? 1 : 0); gl.uniform3fv(U("uBg"), s.bg.map(lin)); gl.uniform3fv(U("uInk"), s.dark ? [0.82, 0.81, 0.79] : [0.02, 0.019, 0.018]);
        gl.uniform1f(U("uSeed"), s.seed || 0); gl.uniform1f(U("uThick"), P.thick); gl.uniform1f(U("uOut"), P.out); gl.uniform1f(U("uPool"), s.pool === undefined ? (s.dark ? 1.6 : 0.10) : s.pool); gl.uniform1f(U("uGlow"), s.glow || 0);
        var l = s.sheets.slice().sort(function (a, b) { return b.z - a.z; }); while (l.length < 5) l.push({ kind: 0, z: -999, a: 0, draw: 0 });
        gl.uniform1fv(U("uZ"), l.map(function (x) { return x.z + P.thick; })); gl.uniform1fv(U("uA"), l.map(function (x) { return x.a; })); gl.uniform1fv(U("uDraw"), l.map(function (x) { return x.draw; })); gl.uniform1iv(U("uKind"), l.map(function (x) { return x.kind; }));
        gl.uniform4fv(U("uG"), s.guide); gl.uniform4fv(U("uM"), s.measure); gl.uniform4fv(U("uE"), s.ends); gl.uniform4fv(U("uBox"), s.box); gl.uniform4fv(U("uD"), s.mock); gl.uniform4fv(U("uL"), s.lens); gl.uniform3fv(U("uLz"), s.lensZ); gl.uniform1f(U("uOff"), s.off);
        gl.uniform4fv(U("uS"), s.on || [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]); gl.uniform3fv(U("uGr"), s.grid || [1, 0, 0]);
        if (wet) { wet = false; gl.activeTexture(gl.TEXTURE1); gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, gl.RGBA, gl.UNSIGNED_BYTE, pen); gl.activeTexture(gl.TEXTURE0); }
        gl.drawArrays(gl.TRIANGLES, 0, 3);
      },
      stroke: function (a, b) { pc.beginPath(); pc.moveTo(a[0], a[1]); pc.lineTo(b[0], b[1]); pc.stroke(); wet = true; },
      wipe: function () { pc.clearRect(0, 0, UI.W, UI.H); wet = true; },
      lost: function () { return gl.isContextLost(); }, gl: gl
    };
    return self;
  };
})();
