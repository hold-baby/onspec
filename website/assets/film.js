/* Onspec website — the recording: plays while it is on screen, and the four steps under it show how far it is
 * and jump to a part. With reduced motion it waits for you. No dependencies. */
(function () {
  "use strict";

  var figure = document.querySelector("[data-film]");
  if (!figure) return;
  var video = figure.querySelector("video"), list = Array.prototype.slice.call(figure.querySelectorAll("[data-from]")), button = figure.querySelector("[data-play]");
  var from = list.map(function (b) { return +b.dataset.from; }), end = +figure.dataset.film, seen = false, paused = window.matchMedia("(prefers-reduced-motion: reduce)").matches, running = false;

  /* <source media> picks the upright cut on a phone; its still has to be picked here, a poster takes no media query. */
  if (/-tall\.mp4$/.test(video.currentSrc) || (!video.currentSrc && video.querySelector("source[media]") && window.matchMedia(video.querySelector("source[media]").media).matches)) video.poster = video.poster.replace(/\.webp$/, "-tall.webp");
  video.controls = false;
  function show() {
    var t = video.currentTime, now = 0;
    from.forEach(function (s, i) { if (t >= s - 0.02) now = i; });
    list.forEach(function (b, i) {
      var to = i + 1 < from.length ? from[i + 1] : end, p = i < now ? 1 : i > now ? 0 : Math.min(1, Math.max(0, (t - from[i]) / (to - from[i])));
      b.style.setProperty("--p", p.toFixed(4));
      if (i === now) b.setAttribute("aria-current", "step"); else b.removeAttribute("aria-current");
    });
  }
  function tick() { show(); if (video.paused || !seen) { running = false; return; } requestAnimationFrame(tick); }
  function run() { if (!running) { running = true; requestAnimationFrame(tick); } }
  function label() { var off = video.paused; button.setAttribute("aria-label", off ? button.dataset.on : button.dataset.off); button.classList.toggle("is-paused", off); }
  function play() { var p = video.play(); if (p) p.catch(function () { paused = true; label(); }); }

  ["play", "pause"].forEach(function (n) { video.addEventListener(n, function () { label(); run(); }); });
  video.addEventListener("seeked", show);
  function toggle() { paused = !video.paused; if (paused) video.pause(); else play(); }
  button.addEventListener("click", toggle);
  video.addEventListener("click", toggle);
  list.forEach(function (b, i) { b.addEventListener("click", function () { video.currentTime = from[i]; paused = false; play(); show(); }); });
  new IntersectionObserver(function (l) {
    seen = l[l.length - 1].intersectionRatio > 0.35;
    if (!seen) video.pause(); else { if (!paused) play(); run(); }
  }, { threshold: [0, 0.35, 0.36] }).observe(video);
  label();
  show();
})();
