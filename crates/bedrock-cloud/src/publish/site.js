// Made by BedRock. The site can be read without this; it adds search, graph, previews,
// stacked pages, pages with a password and the choice between light and dark.
"use strict";
const root = document.body.dataset.root || "./";
const $ = (what, from = document) => from.querySelector(what);
const load = (() => {
  const known = {};
  return (name) => (known[name] ??= fetch(root + name).then((answer) => (answer.ok ? answer.json() : Promise.reject())));
})();
const calm = matchMedia("(prefers-reduced-motion: reduce)").matches;

// ---- Light or dark, menu
const chosen = localStorage.getItem("theme");
if (chosen) document.documentElement.dataset.theme = chosen;
$("#theme")?.addEventListener("click", () => {
  const now = document.documentElement.dataset.theme;
  const isDark = now === "dark" || (now !== "light" && matchMedia("(prefers-color-scheme: dark)").matches);
  localStorage.setItem("theme", (document.documentElement.dataset.theme = isDark ? "light" : "dark"));
  drawGraph?.();
});
$("#menu")?.addEventListener("click", () => document.body.classList.toggle("open"));

// ---- Where we are in the list of pages
for (const link of document.querySelectorAll(".pages a")) {
  if (link.pathname === location.pathname) {
    link.setAttribute("aria-current", "page");
    for (let box = link.closest("details"); box; box = box.parentElement.closest("details")) box.open = true;
  }
}

// ---- Search
const plain = (text) => text.toLowerCase().normalize("NFD").replace(/[\u0300-\u036f]/g, "");
const field = $("#search");
const results = $("#results");
let chosenResult = -1;
async function search() {
  const words = plain(field.value).split(/\s+/).filter(Boolean);
  results.replaceChildren();
  results.hidden = !words.length;
  chosenResult = -1;
  if (!words.length) return;
  const pages = await load("data/search.json");
  const found = [];
  for (const page of pages) {
    const [title, heads, text] = [plain(page.t), plain((page.h || []).join(" ") + " " + (page.g || []).join(" ")), plain(page.x || "")];
    if (!words.every((word) => title.includes(word) || heads.includes(word) || text.includes(word))) continue;
    const score = words.reduce((sum, word) => sum + (title.startsWith(word) ? 8 : title.includes(word) ? 5 : 0) + (heads.includes(word) ? 2 : 0), 0);
    found.push([score, page, text.indexOf(words[0])]);
  }
  found.sort((a, b) => b[0] - a[0]);
  for (const [, page, at] of found.slice(0, 12)) {
    const link = document.createElement("a");
    link.href = root + page.u;
    link.role = "option";
    link.textContent = page.t;
    if (at >= 0) {
      const line = document.createElement("small");
      line.textContent = (at > 40 ? "…" : "") + page.x.slice(Math.max(0, at - 40), at + 80) + "…";
      link.append(line);
    }
    results.append(link);
  }
  if (!found.length) results.textContent = "Nothing found";
}
field?.addEventListener("input", () => search().catch(() => (results.textContent = "The search needs a web server")));
field?.addEventListener("keydown", (event) => {
  const links = results.querySelectorAll("a");
  if (event.key === "Escape") { field.value = ""; search(); }
  if (event.key === "Enter") links[Math.max(0, chosenResult)]?.click();
  if (event.key === "ArrowDown" || event.key === "ArrowUp") {
    event.preventDefault();
    chosenResult = (chosenResult + (event.key === "ArrowDown" ? 1 : -1) + links.length) % links.length;
    links.forEach((link, i) => link.setAttribute("aria-selected", i === chosenResult));
  }
});
addEventListener("keydown", (event) => {
  if (event.key === "/" && !/INPUT|TEXTAREA/.test(document.activeElement.tagName)) { event.preventDefault(); field?.focus(); }
});

// ---- Previews and stacked pages
const pages = new Map();
function article(url) {
  const address = new URL(url, location.href);
  address.hash = "";
  if (!pages.has(address.href)) {
    pages.set(address.href, fetch(address).then((answer) => (answer.ok ? answer.text() : Promise.reject())).then((html) => {
      const page = new DOMParser().parseFromString(html, "text/html");
      const inner = $("article", page);
      // Addresses in it count from its own place.
      for (const part of inner.querySelectorAll("[href], [src]")) {
        for (const name of ["href", "src"]) {
          const value = part.getAttribute(name);
          if (value && !value.startsWith("#")) part.setAttribute(name, new URL(value, address).href);
        }
      }
      return inner;
    }));
  }
  return pages.get(address.href).then((inner) => inner.cloneNode(true));
}
const isPage = (link) => link?.origin === location.origin && link.pathname !== location.pathname;
if ("previews" in document.body.dataset && matchMedia("(hover: hover)").matches) {
  let timer, box;
  const close = () => { clearTimeout(timer); box?.remove(); box = null; };
  document.addEventListener("mouseover", (event) => {
    const link = event.target.closest?.("article a.internal, .backlinks a");
    if (!isPage(link)) return;
    close();
    timer = setTimeout(() => article(link.href).then((inner) => {
      const at = link.getBoundingClientRect();
      box = document.createElement("div");
      box.className = "preview";
      box.append(...inner.childNodes);
      box.style.left = Math.max(8, Math.min(at.left, innerWidth - 396)) + "px";
      box.style.top = (at.bottom + 290 < innerHeight ? at.bottom + 6 : Math.max(8, at.top - 286)) + "px";
      document.body.append(box);
    }).catch(() => {}), 350);
  });
  document.addEventListener("mouseout", (event) => { if (event.target.closest?.("a")) close(); });
  addEventListener("scroll", close, { passive: true });
}
if ("stacked" in document.body.dataset && innerWidth > 760) {
  document.body.classList.add("stack");
  const main = $("main");
  main.addEventListener("click", (event) => {
    const link = event.target.closest("a.internal");
    if (!isPage(link) || event.ctrlKey || event.metaKey || event.shiftKey) return;
    event.preventDefault();
    const from = link.closest("main > article");
    article(link.href).then((inner) => {
      while (from.nextElementSibling) from.nextElementSibling.remove();
      inner.style.setProperty("--at", main.children.length);
      main.append(inner);
      unlock(inner);
      inner.scrollIntoView({ behavior: calm ? "auto" : "smooth", inline: "start" });
    }).catch(() => (location.href = link.href));
  });
}

// ---- Pages with a password
function unlock(from) {
  const form = $(".locked", from);
  form?.addEventListener("submit", async (event) => {
    event.preventDefault();
    const say = (text) => ($(".problem", form).textContent = text);
    if (!crypto.subtle) return say("This needs an https:// address.");
    say("Opening…");
    const data = Uint8Array.from(atob(form.dataset.content), (c) => c.charCodeAt(0));
    const word = new TextEncoder().encode($("input", form).value);
    try {
      const base = await crypto.subtle.importKey("raw", word, "PBKDF2", false, ["deriveKey"]);
      const how = { name: "PBKDF2", hash: "SHA-256", salt: data.slice(0, 16), iterations: +form.dataset.rounds };
      const key = await crypto.subtle.deriveKey(how, base, { name: "AES-GCM", length: 256 }, false, ["decrypt"]);
      const text = await crypto.subtle.decrypt({ name: "AES-GCM", iv: data.slice(16, 28) }, key, data.slice(28));
      const page = new DOMParser().parseFromString(new TextDecoder().decode(text), "text/html");
      form.replaceWith(...page.body.childNodes);
    } catch {
      say("This is not the right password.");
    }
  });
}
unlock(document);

// ---- Graph
let drawGraph;
const canvas = $("#graph");
if (canvas) load("data/graph.json").then(({ nodes, links }) => {
  const here = nodes.findIndex((node) => new URL(root + node.u, location.href).pathname === location.pathname);
  // A page shows its neighbors, the start page everything.
  let shown = new Set(nodes.keys());
  if (here >= 0 && nodes[here].u && nodes.length > 30) {
    shown = new Set([here]);
    for (let step = 0; step < 2; step++) {
      const before = new Set(shown);
      for (const [a, b] of links) { if (before.has(a)) shown.add(b); if (before.has(b)) shown.add(a); }
    }
  }
  const points = [...shown].map((id, i) => ({ id, x: Math.cos(i * 2.4) * Math.sqrt(i + 1) * 16, y: Math.sin(i * 2.4) * Math.sqrt(i + 1) * 16, vx: 0, vy: 0, n: 0 }));
  const by = new Map(points.map((point) => [point.id, point]));
  const lines = links.filter(([a, b]) => by.has(a) && by.has(b)).map(([a, b]) => [by.get(a), by.get(b)]);
  for (const [a, b] of lines) { a.n++; b.n++; }
  let [zoom, left, top, heat, over, drag, isMoved] = [1, 0, 0, 1, null, null, false];
  const view = canvas.getContext("2d");
  const color = (name) => getComputedStyle(document.documentElement).getPropertyValue(name);
  const step = () => {
    for (let i = 0; i < points.length; i++) {
      const a = points[i];
      for (let j = i + 1; j < points.length; j++) {
        const b = points[j];
        const [dx, dy] = [a.x - b.x || 0.1, a.y - b.y];
        const force = Math.min(3, 500 / (dx * dx + dy * dy + 20)) * heat;
        const far = Math.hypot(dx, dy) || 1;
        a.vx += (dx / far) * force; a.vy += (dy / far) * force;
        b.vx -= (dx / far) * force; b.vy -= (dy / far) * force;
      }
      a.vx -= a.x * 0.01 * heat; a.vy -= a.y * 0.01 * heat;
    }
    for (const [a, b] of lines) {
      const [dx, dy] = [b.x - a.x, b.y - a.y];
      const pull = (Math.hypot(dx, dy) - 40) * 0.004 * heat;
      a.vx += dx * pull; a.vy += dy * pull; b.vx -= dx * pull; b.vy -= dy * pull;
    }
    for (const p of points) { p.x += p.vx *= 0.8; p.y += p.vy *= 0.8; }
    heat *= 0.985;
  };
  drawGraph = () => {
    const scale = devicePixelRatio || 1;
    const [w, h] = [canvas.clientWidth, canvas.clientHeight];
    if (canvas.width !== Math.round(w * scale)) { canvas.width = Math.round(w * scale); canvas.height = Math.round(h * scale); }
    // Everything fits until somebody moves or zooms it.
    if (!isMoved && points.length > 1) {
      const [xs, ys] = [points.map((p) => p.x), points.map((p) => p.y)];
      const [x0, x1, y0, y1] = [Math.min(...xs), Math.max(...xs), Math.min(...ys), Math.max(...ys)];
      zoom = Math.min(3, (w - 90) / (x1 - x0 + 1), (h - 60) / (y1 - y0 + 1));
      left = (-(x0 + x1) / 2) * zoom; top = (-(y0 + y1) / 2) * zoom - 6;
    }
    view.setTransform(scale, 0, 0, scale, 0, 0);
    view.clearRect(0, 0, w, h);
    view.translate(w / 2 + left, h / 2 + top);
    view.scale(zoom, zoom);
    view.strokeStyle = color("--line");
    view.lineWidth = 1 / zoom;
    view.beginPath();
    for (const [a, b] of lines) { view.moveTo(a.x, a.y); view.lineTo(b.x, b.y); }
    view.stroke();
    for (const p of points) {
      view.fillStyle = color(p.id === here || p === over ? "--accent" : "--quiet");
      view.beginPath();
      view.arc(p.x, p.y, (3 + Math.min(5, Math.sqrt(p.n))) / Math.sqrt(zoom), 0, 7);
      view.fill();
    }
    view.font = 11 / zoom + "px system-ui";
    view.textAlign = "center";
    view.fillStyle = color("--muted");
    for (const p of points) if (p === over || p.id === here || zoom > 1.6 || points.length < 9) view.fillText(nodes[p.id].t.slice(0, 28), p.x, p.y + 20 / zoom);
  };
  const run = () => { step(); drawGraph(); if (heat > 0.02) requestAnimationFrame(run); };
  if (calm) { while (heat > 0.02) step(); drawGraph(); } else run();
  const at = (event) => {
    const box = canvas.getBoundingClientRect();
    const [x, y] = [(event.clientX - box.left - box.width / 2 - left) / zoom, (event.clientY - box.top - box.height / 2 - top) / zoom];
    return points.find((p) => Math.hypot(p.x - x, p.y - y) < 12 / zoom);
  };
  canvas.addEventListener("pointerdown", (event) => { drag = [event.clientX, event.clientY, 0]; canvas.setPointerCapture(event.pointerId); });
  canvas.addEventListener("pointermove", (event) => {
    if (drag) {
      isMoved = true;
      left += event.clientX - drag[0]; top += event.clientY - drag[1];
      drag = [event.clientX, event.clientY, drag[2] + Math.abs(event.movementX) + Math.abs(event.movementY)];
    } else {
      over = at(event);
      canvas.style.cursor = over ? "pointer" : "grab";
    }
    drawGraph();
  });
  canvas.addEventListener("pointerup", (event) => {
    const point = drag && drag[2] < 5 ? at(event) : null;
    drag = null;
    if (point) location.href = root + nodes[point.id].u;
  });
  canvas.addEventListener("wheel", (event) => {
    event.preventDefault();
    isMoved = true;
    zoom = Math.min(5, Math.max(0.2, zoom * (event.deltaY < 0 ? 1.15 : 0.87)));
    drawGraph();
  }, { passive: false });
}).catch(() => canvas.closest("section").remove());
