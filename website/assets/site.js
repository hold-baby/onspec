/* Onspec website — theme, mobile nav, language list, header, copy buttons. On every page, no dependencies.
 * Loaded synchronously in <head> so the stored theme applies before first paint;
 * everything that touches the body waits for DOMContentLoaded. */
(function () {
  "use strict";

  var STORAGE_KEY = "onspec-theme";
  var root = document.documentElement;
  root.classList.add("js");

  function readStoredTheme() {
    try {
      var value = window.localStorage.getItem(STORAGE_KEY);
      return value === "light" || value === "dark" ? value : null;
    } catch (err) {
      return null;
    }
  }

  function storeTheme(value) {
    try {
      window.localStorage.setItem(STORAGE_KEY, value);
    } catch (err) {
      /* Private mode or blocked storage: the toggle still works for this page view. */
    }
  }

  /* Pages go by their name alone. Old links and bookmarks with ".html" still open; only the address is tidied. */
  if (/\.html$/.test(location.pathname) && /^http/.test(location.protocol)) {
    history.replaceState(null, "", location.pathname.replace(/(\/)index\.html$|\.html$/, "$1") + location.search + location.hash);
  }

  var stored = readStoredTheme();
  if (stored) {
    root.setAttribute("data-theme", stored);
  }

  function systemPrefersDark() {
    return !!(window.matchMedia && window.matchMedia("(prefers-color-scheme: dark)").matches);
  }

  function effectiveTheme() {
    var explicit = root.getAttribute("data-theme");
    if (explicit === "light" || explicit === "dark") {
      return explicit;
    }
    return systemPrefersDark() ? "dark" : "light";
  }

  function syncToggle(button) {
    var next = effectiveTheme() === "dark" ? "light" : "dark";
    var label = button.getAttribute(next === "dark" ? "data-label-dark" : "data-label-light");
    if (label) {
      button.setAttribute("aria-label", label);
      button.setAttribute("title", label);
    }
  }

  /* Old and new page dissolve into each other as two pictures, so that text, glass and shadows all change together.
   * How long it takes is in layout.css. Where the browser can't, or "reduce motion" is on, the theme just changes. */
  function fade(change) {
    if (!document.startViewTransition || window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
      change();
      return;
    }
    root.classList.add("is-fading");
    var clear = function () { root.classList.remove("is-fading"); };
    /* pressed again halfway: the browser drops the first fade, and the second one owns the class */
    var mine = (fade.last = document.startViewTransition(change));
    mine.finished.then(function () { if (fade.last === mine) { clear(); } }, function () { if (fade.last === mine) { clear(); } });
  }

  function initThemeToggle() {
    var buttons = document.querySelectorAll(".theme-toggle");
    Array.prototype.forEach.call(buttons, function (button) {
      syncToggle(button);
      button.addEventListener("click", function () {
        var next = effectiveTheme() === "dark" ? "light" : "dark";
        storeTheme(next);
        fade(function () {
          root.setAttribute("data-theme", next);
          Array.prototype.forEach.call(buttons, syncToggle);
        });
      });
    });
    if (window.matchMedia) {
      var mq = window.matchMedia("(prefers-color-scheme: dark)");
      var onChange = function () {
        Array.prototype.forEach.call(buttons, syncToggle);
      };
      mq.addEventListener("change", onChange);
    }
  }

  function initNav() {
    var toggle = document.querySelector(".nav-toggle");
    var nav = document.getElementById("site-nav");
    if (!toggle || !nav) {
      return;
    }
    toggle.addEventListener("click", function () {
      var open = toggle.getAttribute("aria-expanded") === "true";
      toggle.setAttribute("aria-expanded", open ? "false" : "true");
      nav.classList.toggle("is-open", !open);
    });
    nav.addEventListener("click", function (event) {
      if (event.target.closest("a")) {
        nav.classList.remove("is-open");
        toggle.setAttribute("aria-expanded", "false");
      }
    });
    document.addEventListener("keydown", function (event) {
      if (event.key === "Escape" && nav.classList.contains("is-open")) {
        nav.classList.remove("is-open");
        toggle.setAttribute("aria-expanded", "false");
        toggle.focus();
      }
    });
  }

  /* The language list closes like a menu, and never lies over the open nav. Without JavaScript it still opens. */
  function initLang() {
    var lang = document.querySelector(".lang");
    if (!lang) {
      return;
    }
    lang.addEventListener("toggle", function () {
      if (lang.open && document.querySelector(".site-nav.is-open")) {
        document.getElementById("site-nav").classList.remove("is-open");
        document.querySelector(".nav-toggle").setAttribute("aria-expanded", "false");
      }
    });
    document.addEventListener("click", function (event) {
      if (!lang.contains(event.target)) {
        lang.open = false;
      }
    });
    /* Tab leads out of the list. Safari moves the focus to nothing on a click, which must not close it. */
    lang.addEventListener("focusout", function (event) {
      if (event.relatedTarget && !lang.contains(event.relatedTarget)) {
        lang.open = false;
      }
    });
    document.addEventListener("keydown", function (event) {
      if (event.key === "Escape" && lang.open) {
        lang.open = false;
        lang.querySelector("summary").focus();
      }
    });
  }

  /* The header gets its frosted ground once something can pass behind it. On the home page, while the
   * glass is on the table, pane.js decides instead. */
  function initHeader() {
    var top = document.querySelector("[data-top]");
    if (!top) {
      return;
    }
    var sync = function () {
      if (!root.classList.contains("has-glass")) {
        top.classList.toggle("is-stuck", window.scrollY > 24);
      }
    };
    window.addEventListener("scroll", sync, { passive: true });
    sync();
  }

  /* An iPhone colors the strip behind its clock after what is fixed to the top edge, and only looks
   * again when something new is fixed there: so a new strip for every new background. */
  function initEdge() {
    var strip = null;
    var color = "";
    var sync = function () {
      var now = getComputedStyle(document.body).getPropertyValue("--bg").trim();
      if (now === color) {
        return;
      }
      color = now;
      if (strip) {
        strip.remove();
      }
      strip = document.createElement("i");
      strip.className = "edge";
      strip.setAttribute("aria-hidden", "true");
      strip.style.backgroundColor = now;
      document.body.appendChild(strip);
    };
    sync();
    new MutationObserver(sync).observe(root, { attributes: true, attributeFilter: ["data-theme"] });
    window.matchMedia("(prefers-color-scheme: dark)").addEventListener("change", sync);
  }

  function initCopy() {
    Array.prototype.forEach.call(document.querySelectorAll("[data-copy]"), function (button) {
      var label = button.textContent;
      button.addEventListener("click", function () {
        if (!navigator.clipboard) {
          return;
        }
        navigator.clipboard.writeText(button.dataset.copy).then(function () {
          button.textContent = button.dataset.done;
          setTimeout(function () { button.textContent = label; }, 1600);
        });
      });
    });
  }

  function init() {
    initThemeToggle();
    initNav();
    initLang();
    initHeader();
    initEdge();
    initCopy();
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", init);
  } else {
    init();
  }
})();
