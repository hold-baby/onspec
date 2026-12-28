/* Onspec website — what the pages around the home page can do for you: name your chip (download), jump to a version
 * (changelog), find your problem (support). Everything stays in the page; without JavaScript it is all still there to read. */
(function () {
  "use strict";
  var $ = function (s, r) { return (r || document).querySelector(s); }, all = function (s, r) { return Array.prototype.slice.call((r || document).querySelectorAll(s)); };

  /* Download: some browsers (Chrome, Edge) can say which chip this Mac has. The matching side is marked. Others say
   * nothing, and the note under the two explains where to look. */
  var chips = $("[data-chips]"), agent = navigator.userAgentData;
  if (chips && agent && agent.platform === "macOS" && agent.getHighEntropyValues) {
    agent.getHighEntropyValues(["architecture"]).then(function (mac) {
      var mine = $('[data-chip="' + mac.architecture + '"]', chips);
      if (mine) all("[data-chip]", chips).forEach(function (c) { $(".here", c).hidden = c !== mine; });
    }, function () {});
  }

  /* Download: a link to one of the questions opens it. */
  function reveal() { var e = location.hash && document.getElementById(location.hash.slice(1)); if (e && e.tagName === "DETAILS") { e.open = true; e.scrollIntoView({ block: "start" }); } }
  window.addEventListener("hashchange", reveal);
  reveal();

  /* Changelog: one long mark on the ruler per release, made from the releases below, once there are two. */
  var marks = $(".marks"), releases = all(".release");
  if (marks && releases.length > 1) {
    var list = document.createElement("ol");
    list.className = "scale";
    list.style.setProperty("--n", releases.length);
    releases.forEach(function (r) {
      var item = document.createElement("li"), link = document.createElement("a"), name = document.createElement("strong");
      link.href = "#" + r.id;
      name.textContent = $(".release-meta strong", r).textContent;
      link.appendChild(name);
      link.appendChild(document.createTextNode($("time", r).textContent));
      item.appendChild(link);
      list.appendChild(item);
    });
    marks.appendChild(list);
    marks.hidden = false;
  }
  /* Chinese has no spaces to break at: keep each phrase of a title in one piece, up to its comma. */
  all(":lang(zh) .release h2").forEach(function (h) {
    var phrases = h.textContent.match(/[^，、]+[，、]?/g);
    h.textContent = "";
    phrases.forEach(function (t) { var s = document.createElement("span"); if (t.length < 13) s.className = "nw"; s.textContent = t; h.appendChild(s); });
  });

  /* Support: every word has to be somewhere in the question or its answer. When one is left, it opens. */
  var form = $(".find");
  if (form) {
    var input = $("input", form), none = $(".none"), asks = all(".help details").map(function (d) { return { box: d, text: d.textContent.toLowerCase() }; }), opened = null;
    form.hidden = false;
    form.addEventListener("submit", function (e) { e.preventDefault(); });
    input.addEventListener("input", function () {
      var words = input.value.trim().toLowerCase().split(/\s+/).filter(Boolean);
      var left = asks.filter(function (a) { var ok = words.every(function (w) { return a.text.indexOf(w) >= 0; }); a.box.hidden = !ok; return ok; });
      none.hidden = !!left.length;
      if (opened) { opened.open = false; opened = null; }
      if (left.length === 1 && !left[0].box.open) { opened = left[0].box; opened.open = true; }
    });
  }
})();
