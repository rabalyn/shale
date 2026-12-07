// The version switcher of the site (SITE-088). It reads versions.json when the page is viewed, so an old version also
// lists the versions that came after it. The links in the page are the fallback and stay when anything fails.
(function () {
  var nav = document.querySelector("nav.versions");
  if (!nav || !window.fetch) { return; }
  var index = nav.getAttribute("data-index");
  var current = nav.getAttribute("data-version");
  var base = nav.getAttribute("data-base");
  var list = nav.querySelector(".versions-list");
  // the part of this page's path below the root of this version: the note's address in every version
  var here = location.pathname.indexOf(base) === 0 ? location.pathname.slice(base.length) : "";
  fetch(index + "versions.json", { cache: "no-cache" }).then(function (r) {
    if (!r.ok) { throw new Error(r.status); }
    return r.json();
  }).then(function (data) {
    if (!data || !data.versions || !data.versions.length) { return; }
    list.textContent = "";
    data.versions.forEach(function (v) {
      var li = document.createElement("li");
      var a = document.createElement("a");
      var root = index + v.path;
      a.href = root;
      a.textContent = v.version + (v.unreleased ? " (unreleased)" : v.version === data.latest ? " (latest)" : "");
      if (v.version === current) {
        a.setAttribute("aria-current", "true");
      } else {
        // the same note in that version when it exists, else its start page
        a.addEventListener("click", function (e) {
          if (!here || e.ctrlKey || e.metaKey || e.shiftKey || e.button !== 0) { return; }
          e.preventDefault();
          fetch(root + here, { method: "HEAD" }).then(function (r) {
            location.assign(r.ok ? root + here + location.search + location.hash : root);
          }, function () { location.assign(root); });
        });
      }
      li.appendChild(a);
      list.appendChild(li);
    });
    // the keymap page is the site's root, next to the folder of the versions
    var keys = document.createElement("li");
    var link = document.createElement("a");
    link.href = index + "../";
    link.textContent = "Keymap";
    keys.appendChild(link);
    list.appendChild(keys);
  }).catch(function () { /* the fallback links stay */ });
})();
