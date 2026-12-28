/* Onspec website — the shortcut list on the home page: groups and search. */
(function () {
  "use strict";

  /* Shortcuts: one group at a time, or whatever matches the search in every group. */
  var keys = document.querySelector("[data-keys]");
  if (keys) {
    var tabs = Array.prototype.slice.call(keys.querySelectorAll("[role=tab]"));
    var lists = tabs.map(function (b) { return document.getElementById(b.getAttribute("aria-controls")); });
    var input = keys.querySelector("input"), none = keys.querySelector(".keys-none"), current = 0;
    var show = function () {
      var words = input.value.trim().toLowerCase().split(/\s+/).filter(Boolean), found = 0;
      lists.forEach(function (list, i) {
        var hits = 0;
        Array.prototype.forEach.call(list.querySelectorAll("dl > div"), function (row) {
          var text = row.textContent.toLowerCase(), ok = words.every(function (w) { return text.indexOf(w) >= 0; });
          row.hidden = !ok;
          if (ok) hits++;
        });
        list.hidden = words.length ? !hits : i !== current;
        list.classList.toggle("is-found", !!words.length);
        found += hits;
      });
      none.hidden = !!found;
      tabs.forEach(function (b, i) {
        var on = !words.length && i === current;
        b.setAttribute("aria-selected", String(on));
        b.tabIndex = i === current ? 0 : -1;
      });
    };
    tabs.forEach(function (b, i) {
      b.addEventListener("click", function () { current = i; input.value = ""; show(); });
      b.addEventListener("keydown", function (e) {
        var d = { ArrowRight: 1, ArrowLeft: -1 }[e.key];
        if (!d) return;
        e.preventDefault();
        current = (i + d + tabs.length) % tabs.length;
        input.value = "";
        show();
        tabs[current].focus();
      });
    });
    /* On a phone each group starts with its first eight rows. */
    lists.forEach(function (list) {
      var n = list.querySelectorAll("dl > div").length, more = document.createElement("button");
      if (n <= 8) return;
      more.type = "button";
      more.className = "keys-all";
      more.textContent = keys.dataset.all.replace("{n}", n);
      more.addEventListener("click", function () { list.classList.add("is-all"); more.hidden = true; });
      list.appendChild(more);
    });
    input.addEventListener("input", show);
    show();
  }
})();
