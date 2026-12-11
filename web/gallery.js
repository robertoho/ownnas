// The Gallery: every photo and video by the day it was taken, nested virtual albums, and tags.
// Albums only list library paths; photos stay where they are and are never changed.
// Loaded on demand by app.js.

const PAGE = 200;

function el(tag, attrs = {}, ...children) {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(attrs)) {
    if (value === false || value === undefined || value === null) continue;
    if (key === "class") node.className = value;
    // Through the CSSOM: the page's security policy blocks style attributes.
    else if (key === "style") node.style.cssText = value;
    else if (key.startsWith("on")) node.addEventListener(key.slice(2), value);
    else node.setAttribute(key, value === true ? "" : value);
  }
  for (const child of children.flat(Infinity)) {
    if (child === null || child === undefined || child === false) continue;
    node.append(child instanceof Node ? child : String(child));
  }
  return node;
}

const number = (n) => Number(n).toLocaleString();
/// Photos the server can make smaller (not GIFs, HEIC, or videos).
const resizable = (path) => /\.(jpe?g|png|webp|bmp|tiff?)$/i.test(path);
const nameOf = (path) => path.split("/").pop();
/// Photos and videos can have their dates set by hand (not drawings).
const datable = (item) => !item.missing && (item.kind === "image" || item.kind === "video");
const plural = (n, one, many = `${one}s`) => `${number(n)} ${n === 1 ? one : many}`;

/// Camera dates have no time zone (stored as UTC); file dates are real instants.
const WALL_CLOCK = new Set(["exif", "name", "manual"]);
function dateParts(item) {
  if (item.takenAt === null || item.takenAt === undefined) return null;
  const date = new Date(item.takenAt * 1000);
  // "exif", "name" (from the file name), "manual" (set by hand): a local time with no zone, kept
  // as UTC. "utc" and "file": real instants.
  const timeZone = WALL_CLOCK.has(item.dateSource) ? "UTC" : undefined;
  const pick = (options) => new Intl.DateTimeFormat(undefined, { ...options, timeZone }).format(date);
  const key = (options) => new Intl.DateTimeFormat("en-CA", { ...options, timeZone }).format(date);
  return {
    day: key({ year: "numeric", month: "2-digit", day: "2-digit" }),
    month: key({ year: "numeric", month: "2-digit" }),
    dayLabel: pick({ weekday: "short", day: "numeric", month: "short", year: "numeric" }),
    monthLabel: pick({ month: "long", year: "numeric" }),
    full: pick({ dateStyle: "medium", timeStyle: "short" }),
  };
}

function utc(ms, options) {
  return new Intl.DateTimeFormat(undefined, { ...options, timeZone: "UTC" }).format(new Date(ms));
}

/// "2024-07-15" as "Mon, 15 Jul 2024".
function dayLabel(day) {
  return utc(Date.parse(`${day}T00:00:00Z`), { weekday: "short", day: "numeric", month: "short", year: "numeric" });
}

const SIZE_KEY = "ownnas-gallery-size";
const WORKSPACE_KEY = "ownnas-gallery-workspace";
/// Not a workspace: the photos in no workspace yet, to sort them (real ids start at 1).
const UNSORTED = 0;
const VIEW_KEY = "ownnas-gallery-view";
const GAP = 4; // between photos, as in the CSS

/// How photos are laid out: square crops, rows that keep each photo's shape, columns of
/// different heights, or a list with the details.
const VIEWS = [
  { id: "grid", label: "Squares", icon: '<rect x="1" y="1" width="6" height="6" rx="1"/><rect x="9" y="1" width="6" height="6" rx="1"/><rect x="1" y="9" width="6" height="6" rx="1"/><rect x="9" y="9" width="6" height="6" rx="1"/>' },
  { id: "justified", label: "Rows", icon: '<rect x="1" y="1" width="8" height="6" rx="1"/><rect x="11" y="1" width="4" height="6" rx="1"/><rect x="1" y="9" width="4" height="6" rx="1"/><rect x="7" y="9" width="8" height="6" rx="1"/>' },
  { id: "masonry", label: "Masonry", icon: '<rect x="1" y="1" width="6" height="8" rx="1"/><rect x="9" y="1" width="6" height="4" rx="1"/><rect x="9" y="7" width="6" height="8" rx="1"/><rect x="1" y="11" width="6" height="4" rx="1"/>' },
  { id: "list", label: "Details", icon: '<rect x="1" y="1.5" width="4" height="3.5" rx="0.8"/><rect x="1" y="6.25" width="4" height="3.5" rx="0.8"/><rect x="1" y="11" width="4" height="3.5" rx="0.8"/><path d="M7.5 3.25h7M7.5 8h7M7.5 12.75h7" stroke-linecap="round"/>' },
];

function storedView() {
  try {
    const value = localStorage.getItem(VIEW_KEY);
    if (VIEWS.some((view) => view.id === value)) return value;
  } catch {}
  return "grid";
}

/// Width over height, as the photo shows; until it is known, a guess (thumbnails correct it).
function aspectOf(item) {
  if (item.aspect) return item.aspect;
  if (item.width && item.height) return Math.min(4, Math.max(0.25, item.width / item.height));
  return item.kind === "video" ? 16 / 9 : 1;
}

function sizeText(bytes) {
  if (!Number.isFinite(bytes)) return "";
  const units = ["bytes", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1000;
    unit++;
  }
  return `${unit ? value.toFixed(value < 10 ? 1 : 0) : value} ${units[unit]}`;
}

function thumbUrl(item) {
  return `/api/thumb?path=${encodeURIComponent(item.path)}&v=${item.takenAt || 0}-${item.size || 0}-2`;
}

export function mountGallery(root, ctx) {
  /// "Loading…" with a spinner where a view's content is on its way (after a moment).
  const loading = (label) => ctx.loadingStatus(label);
  let route = { tab: "photos" };
  let items = []; // the album's or tag's photos (the timeline loads month by month)
  let byPath = new Map(); // path -> item, for every tile shown
  let months = []; // the timeline's months, newest first
  let monthObserver = null;
  let selected = new Set();
  let anchor = ""; // the path a Shift-click selects from
  let focusPath = ""; // the photo the arrow keys move from
  let hiddenCount = 0; // photos left out of the timeline
  let lowCount = 0; // photos marked as low quality
  let statusTimer = 0;
  let generation = 0;
  let current = null; // the album shown, if any
  let cardAlbums = new Map(); // id -> the albums shown as cards
  let menu = null;
  let placesMap = null; // the Places map, while it shows
  let workspace = null; // the workspace shown (its id), UNSORTED, or null for every photo
  let workspaces = []; // every workspace: {id, name, folders, photos, picked}
  let unsortedCount = 0; // photos in no workspace yet
  let workspacesLoaded = null; // a promise, while the list loads

  /// Gallery requests carry the workspace shown, so the server sends only its photos and albums.
  const SCOPED = /^\/api\/(gallery\/|albums|tags\/all|people)/;
  function api(url, options) {
    if (workspace === null || !SCOPED.test(url)) return ctx.api(url, options);
    return ctx.api(`${url}${url.includes("?") ? "&" : "?"}workspace=${workspace}`, options);
  }

  /// The address of the Gallery in the workspace shown: every link keeps it.
  const home = () => `#gallery/${workspace === null ? "all" : workspace === UNSORTED ? "none" : `w${workspace}`}`;
  const workspaceName = (id) => (workspaces.find((entry) => entry.id === id) || {}).name || "";
  const UNSORTED_NAME = "Not in any workspace";

  const tabs = el("nav", { class: "gallery-tabs", "aria-label": "Gallery sections" });
  for (const [tab, label] of [["photos", "Photos"], ["albums", "Albums"], ["people", "People"], ["places", "Places"], ["tags", "Tags"]]) {
    tabs.append(el("a", { href: `#gallery${tab === "photos" ? "" : `/${tab}`}`, "data-tab": tab, hidden: tab === "people" }, label));
  }
  const searchBox = el("input", { type: "search", class: "gallery-search", placeholder: "Search photos: “dog on the beach”…", "aria-label": "Search photos by what they show", hidden: true, title: "Search in words, or drop a picture here to find photos like it" });
  let smart = null; // what /api/ml says
  let sample = null; // a picture dropped in, to find photos like it
  let people = [];
  let currentPerson = null;
  const status = el("span", { class: "gallery-status" });
  const actions = el("div", { class: "gallery-actions" });
  const size = el("input", { type: "range", class: "gallery-size", min: "80", max: "320", step: "10", "aria-label": "Photo size", title: "Photo size" });
  const sizeControl = el("label", { class: "tile-size-control gallery-size-control", title: "Photo size" }, el("span", {}, "Size"), size);
  let view = storedView();
  const viewSwitch = el("div", { class: "view-switch gallery-views", role: "group", "aria-label": "Layout" });
  for (const option of VIEWS) {
    const button = el("button", { type: "button", "data-view": option.id, title: option.label, "aria-label": `${option.label} layout` });
    button.innerHTML = `<svg viewBox="0 0 16 16" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">${option.icon}</svg>`;
    button.addEventListener("click", () => setView(option.id));
    viewSwitch.append(button);
  }
  const switcher = el("button", { type: "button", class: "gallery-workspace", "aria-haspopup": "menu", title: "Workspace: which photos and albums to show", hidden: true });
  switcher.addEventListener("click", () => {
    const rect = switcher.getBoundingClientRect();
    workspaceMenu(rect.left, rect.bottom + 4);
  });
  // Typing anywhere in the Gallery narrows what it shows: photos by name and folder, albums,
  // people and tags by name; photos also by kind and by when they were taken. Escape clears it.
  // The timeline is filtered by the server, since it loads by month.
  const filterInput = el("input", { type: "search", placeholder: "Filter by name", "aria-label": "Show only what matches these words", autocomplete: "off", spellcheck: "false" });
  const filterKind = el("select", { "aria-label": "Photos or videos" },
    el("option", { value: "" }, "Photos and videos"), el("option", { value: "image" }, "Photos"), el("option", { value: "video" }, "Videos"));
  const filterYear = el("select", { "aria-label": "Taken in the year" }, el("option", { value: "" }, "Any time"));
  const MONTHS = Array.from({ length: 12 }, (_, index) => utc(Date.UTC(2000, index, 1), { month: "long" }));
  const filterMonth = el("select", { "aria-label": "Taken in the month", hidden: true },
    el("option", { value: "" }, "Any month"), MONTHS.map((name, index) => el("option", { value: String(index + 1) }, name)));
  const filterCount = el("span", { class: "muted gallery-filter-count", "aria-live": "polite" });
  const filterClear = el("button", { type: "button", class: "gallery-filter-clear", title: "Clear the filter (Escape)", "aria-label": "Clear the filter" }, "×");
  const filterBar = el("div", { class: "gallery-filter", hidden: true, role: "search" }, filterInput, filterKind, filterYear, filterMonth, filterCount, filterClear);
  const filterButton = el("button", { type: "button", class: "gallery-filter-button", title: "Filter by name, kind or date (or just start typing)", "aria-label": "Filter" });
  filterButton.innerHTML = '<svg viewBox="0 0 16 16" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><path d="M2 3h12l-4.5 5.5V13l-3 1.5V8.5z" stroke-linejoin="round"/></svg>';
  const head = el("div", { class: "gallery-head" }, switcher, tabs, searchBox, filterButton, filterBar, actions);
  // At the bottom, as in the file browser: what is shown on the left, how it is shown on the right.
  const footer = el("footer", { class: "explorer-status-bar gallery-status-bar", "aria-label": "Gallery status and layout" },
    el("div", { class: "status-summary", role: "status", "aria-live": "polite" }, status),
    el("div", { class: "gallery-status-tools" }, viewSwitch, el("span", { class: "gallery-status-divider", "aria-hidden": "true" }), sizeControl));
  const selectionBar = el("div", { class: "gallery-selection", hidden: true });
  const body = el("div", { class: "gallery-body" });
  const scroller = el("div", { class: "gallery-scroller" }, body);
  const scrubberThumb = el("span", { class: "gallery-scrubber-thumb", "aria-hidden": "true" });
  const scrubberBubble = el("span", { class: "gallery-scrubber-bubble", hidden: true });
  const scrubber = el("div", { class: "gallery-scrubber", hidden: true, title: "Drag to jump to a date" });
  // The selection bar floats over the photos, so showing it never moves them under the pointer.
  const viewport = el("div", { class: "gallery-viewport" }, scroller, scrubber, selectionBar);
  root.replaceChildren(head, viewport, footer);
  size.value = String(storedSize());
  size.addEventListener("input", () => applySize(Number(size.value)));

  function stale(mine) {
    return mine !== generation || root.hidden;
  }

  // ---- Tiles and selection ----

  function tile(item) {
    byPath.set(item.path, item);
    const node = el("div", { class: "gallery-tile", "data-path": item.path, title: item.missing ? `${item.path} is missing` : nameOf(item.path), draggable: item.missing ? false : "true" });
    if (item.missing) {
      node.classList.add("is-missing");
      node.append(el("span", { class: "gallery-missing" }, "Missing", el("small", {}, item.path)));
      node.append(el("button", { type: "button", class: "gallery-check", "aria-label": "Select", tabindex: "-1" }));
    } else {
      const img = el("img", { src: thumbUrl(item), alt: nameOf(item.path), loading: "lazy", decoding: "async", draggable: "false" });
      img.addEventListener("error", () => node.classList.add("no-thumb"), { once: true });
      // The thumbnail shows the photo's real shape: when the index had it wrong (or not at
      // all, as for videos), lay its grid out again.
      img.addEventListener("load", () => {
        if (!img.naturalWidth || !img.naturalHeight) return;
        const real = img.naturalWidth / img.naturalHeight;
        if (Math.abs(real - aspectOf(item)) / real < 0.03) return;
        item.aspect = real;
        const owner = node.closest(".gallery-grid");
        if (owner && (view === "justified" || view === "masonry")) scheduleLayout(owner);
      }, { once: true });
      const thumb = el("div", { class: "gallery-thumb" }, img, el("span", { class: "gallery-fallback" }, nameOf(item.path)));
      if (item.kind === "video") thumb.append(el("span", { class: "gallery-badge", "aria-label": "Video" }, "▶"));
      if (item.lowQuality && route.tab !== "lowQuality") {
        node.classList.add("is-hidden");
        thumb.append(el("span", { class: "gallery-hidden-badge", title: "Marked as low quality: left out of Photos, still here and in its folder" }, "Low quality"));
      } else if (item.hidden && route.tab !== "hidden") {
        node.classList.add("is-hidden");
        thumb.append(el("span", { class: "gallery-hidden-badge", title: "Hidden from Photos: it still shows here and in its folder" }, "Hidden"));
      }
      thumb.append(el("button", { type: "button", class: "gallery-check", "aria-label": "Select", tabindex: "-1" }));
      const when = dateParts(item);
      const folder = item.path.includes("/") ? item.path.slice(0, item.path.lastIndexOf("/")) : "";
      node.append(thumb, el("span", { class: "gallery-info" },
        el("span", { class: "gallery-info-name" }, nameOf(item.path)),
        el("span", { class: "gallery-info-date" }, when ? when.full : ""),
        el("span", { class: "gallery-info-dims" }, item.width && item.height ? `${item.width} × ${item.height}` : ""),
        el("span", { class: "gallery-info-size" }, sizeText(item.size)),
        el("span", { class: "gallery-info-folder", title: folder }, folder)));
    }
    if (selected.has(item.path)) node.classList.add("is-selected");
    if (focusPath === item.path) node.classList.add("is-focused");
    return node;
  }

  // The Places map groups photos on the server; its list below follows the map, not the filter.
  const canFilter = () => route.tab !== "places";
  const inTimeline = () => route.tab === "photos";
  const FILTERED = ".gallery-tile, .gallery-album, .gallery-person, .gallery-tag";
  let filterFrame = 0;
  let timelineTimer = 0;
  let timelineYears = []; // every year in the timeline, from its last unfiltered load

  /// What the filter asks for now.
  function filterState() {
    const words = filterInput.value.toLowerCase().split(/\s+/).filter(Boolean);
    const kind = filterKind.value;
    const year = Number(filterYear.value) || 0;
    const month = year ? Number(filterMonth.value) || 0 : 0;
    const since = year ? Date.UTC(year, month ? month - 1 : 0, 1) / 1000 : null;
    const until = year ? Date.UTC(month ? year : year + 1, month ? month : 0, 1) / 1000 : null;
    return { words, kind, since, until, active: words.length > 0 || !!kind || !!year };
  }

  /// The filter as the timeline's query ("" when there is none).
  function filterQuery() {
    const state = filterState();
    if (!state.active) return "";
    const parts = [];
    if (state.words.length) parts.push(`q=${encodeURIComponent(state.words.join(" "))}`);
    if (state.kind) parts.push(`kind=${state.kind}`);
    if (state.since !== null) parts.push(`since=${state.since}`, `until=${state.until}`);
    return `&${parts.join("&")}`;
  }

  /// The words a shown thing is found by.
  function filterText(node) {
    if (node.classList.contains("gallery-tile")) return node.dataset.path || "";
    if (node.classList.contains("gallery-tag")) return node.firstChild?.textContent || "";
    return node.querySelector("strong")?.textContent || "";
  }

  function matches(node, state) {
    const text = filterText(node).toLowerCase();
    if (!state.words.every((word) => text.includes(word))) return false;
    if (!node.classList.contains("gallery-tile")) return true;
    const item = byPath.get(node.dataset.path);
    if (state.kind && item?.kind !== state.kind) return false;
    if (state.since !== null && !(item?.takenAt >= state.since && item.takenAt < state.until)) return false;
    return true;
  }

  function applyFilter() {
    cancelAnimationFrame(filterFrame);
    const state = filterState();
    filterMonth.hidden = !filterYear.value;
    filterButton.classList.toggle("is-active", state.active);
    let shown = 0;
    let all = 0;
    for (const node of body.querySelectorAll(FILTERED)) {
      // Kind and date say nothing about albums, people and tags: those go by name alone.
      const hide = state.active && !matches(node, state);
      node.classList.toggle("is-filtered", hide);
      all += 1;
      if (!hide) shown += 1;
    }
    // A filtered-out photo is not part of what is selected.
    if (state.active) {
      for (const node of body.querySelectorAll(".gallery-tile.is-filtered")) selected.delete(node.dataset.path);
      paintSelection();
    }
    // Day headings with nothing left under them go too.
    for (const day of body.querySelectorAll(".gallery-day")) {
      const grid = day.querySelector(".gallery-grid");
      day.classList.toggle("is-filtered", state.active && !!grid && !grid.classList.contains("is-placeholder") && !grid.querySelector(".gallery-tile:not(.is-filtered)"));
    }
    // The timeline's count comes from the server, which knows the months not loaded yet.
    if (!inTimeline()) filterCount.textContent = state.active ? (shown ? `${number(shown)} of ${number(all)}` : "Nothing matches") : "";
    scheduleLayout();
  }

  /// The years to offer: the timeline's, or those of the photos shown.
  function fillYears() {
    const years = new Set(inTimeline() ? timelineYears : []);
    if (!inTimeline()) {
      for (const node of body.querySelectorAll(".gallery-tile")) {
        const at = byPath.get(node.dataset.path)?.takenAt;
        if (at) years.add(new Date(at * 1000).getUTCFullYear());
      }
    }
    const chosen = filterYear.value;
    if (chosen) years.add(Number(chosen));
    filterYear.replaceChildren(el("option", { value: "" }, "Any time"), ...[...years].sort((a, b) => b - a).map((year) => el("option", { value: String(year) }, String(year))));
    filterYear.value = chosen;
  }

  function filterChanged() {
    applyFilter();
    if (!inTimeline()) return;
    // The timeline asks the server again once typing pauses.
    clearTimeout(timelineTimer);
    timelineTimer = setTimeout(() => {
      if (inTimeline()) showPhotos({ keepFilter: true });
    }, 300);
  }

  function openFilter(text) {
    if (!canFilter()) return false;
    fillYears();
    filterBar.hidden = false;
    filterButton.hidden = true;
    if (text !== undefined) filterInput.value = text;
    filterInput.focus();
    filterChanged();
    return true;
  }

  /// Clears the filter and hides it; `reload` shows the timeline again unfiltered.
  function closeFilter({ reload = true } = {}) {
    const was = filterState().active;
    filterInput.value = "";
    filterKind.value = "";
    filterYear.value = "";
    filterMonth.value = "";
    filterBar.hidden = true;
    filterButton.hidden = !canFilter();
    clearTimeout(timelineTimer);
    if (was) {
      applyFilter();
      if (reload && inTimeline()) showPhotos();
    }
    filterCount.textContent = "";
  }

  filterButton.addEventListener("click", () => openFilter());
  filterClear.addEventListener("click", () => closeFilter());
  filterInput.addEventListener("input", filterChanged);
  for (const select of [filterKind, filterYear, filterMonth]) select.addEventListener("change", filterChanged);
  filterYear.addEventListener("mousedown", fillYears);
  filterYear.addEventListener("focus", fillYears);
  filterBar.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      closeFilter();
    } else if (event.target === filterInput && (event.key === "Enter" || event.key === "ArrowDown")) {
      // On to the photos, to move among those left with the arrow keys.
      event.preventDefault();
      filterInput.blur();
      if (body.querySelector(".gallery-tile:not(.is-filtered)")) moveFocus("ArrowRight", false);
    }
  });
  // Left with nothing in it, the filter folds back into its button.
  filterBar.addEventListener("focusout", (event) => {
    if (filterBar.contains(event.relatedTarget)) return;
    if (!filterState().active) {
      filterBar.hidden = true;
      filterButton.hidden = !canFilter();
    }
  });
  // What comes in later (an album's photos, a month of the timeline) is filtered too.
  new MutationObserver(() => {
    if (!filterState().active) return;
    cancelAnimationFrame(filterFrame);
    filterFrame = requestAnimationFrame(applyFilter);
  }).observe(body, { childList: true, subtree: true });

  function grid(list) {
    return el("div", { class: "gallery-grid" }, list.map(tile));
  }

  /// The photos shown, in order (in the timeline, only the months loaded so far).
  function ordered() {
    return [...body.querySelectorAll(".gallery-tile:not(.is-filtered)")].map((node) => byPath.get(node.dataset.path)).filter(Boolean);
  }

  body.addEventListener("click", (event) => {
    const node = event.target.closest(".gallery-tile");
    if (!node) return;
    const item = byPath.get(node.dataset.path);
    if (!item) return;
    const picking = event.target.closest(".gallery-check") || selected.size > 0 || event.metaKey || event.ctrlKey || event.shiftKey;
    if (!picking) {
      if (item.missing) return;
      ctx.openPreview(item, ordered().filter((entry) => !entry.missing));
      return;
    }
    const list = ordered();
    const from = list.findIndex((entry) => entry.path === anchor);
    const to = list.indexOf(item);
    if (event.shiftKey && from >= 0) {
      for (let i = Math.min(from, to); i <= Math.max(from, to); i++) selected.add(list[i].path);
    } else if (selected.has(item.path)) {
      selected.delete(item.path);
    } else {
      selected.add(item.path);
    }
    anchor = item.path;
    focusPath = item.path;
    paintSelection();
  });

  // Photos dragged out (into a terminal, which types their paths) carry their library paths, as
  // files dragged from the file list do. A selected photo brings the whole selection along.
  body.addEventListener("dragstart", (event) => {
    const node = event.target.closest(".gallery-tile");
    const item = node && byPath.get(node.dataset.path);
    if (!item || item.missing) {
      event.preventDefault();
      return;
    }
    const paths = selected.has(item.path) ? selectedItems().filter((entry) => !entry.missing).map((entry) => entry.path) : [item.path];
    event.dataTransfer.setData("application/x-ownnas-paths", JSON.stringify(paths));
    event.dataTransfer.setData("text/plain", paths.join("\n"));
    event.dataTransfer.effectAllowed = "copy";
  });

  function paintSelection() {
    for (const node of body.querySelectorAll(".gallery-tile")) {
      node.classList.toggle("is-selected", selected.has(node.dataset.path));
      node.classList.toggle("is-focused", node.dataset.path === focusPath);
    }
    root.classList.toggle("is-selecting", selected.size > 0);
    renderSelectionBar();
  }

  function clearSelection() {
    selected = new Set();
    anchor = "";
    focusPath = "";
    paintSelection();
  }

  // ---- Rubber-band selection, as in the file browser ----

  // Kept in the scroller's content coordinates, so the band grows as the page scrolls under it.
  let band = null;
  let bandFrame = 0;
  // The file browser's band; the two never draw at once.
  const bandBox = document.getElementById("marquee") || document.body.appendChild(el("div", { class: "marquee", hidden: true }));

  function contentPoint(x, y) {
    const rect = scroller.getBoundingClientRect();
    return { x: x - rect.left + scroller.scrollLeft, y: y - rect.top + scroller.scrollTop };
  }

  scroller.addEventListener("mousedown", (event) => {
    root.classList.remove("is-keyboard");
    if (event.button !== 0) return;
    if (event.target.closest(".gallery-tile, .gallery-album, .gallery-person, button, a, input, textarea, select, label")) return;
    // Not on the scrollbar.
    const rect = scroller.getBoundingClientRect();
    if (event.clientX >= rect.left + scroller.clientWidth || event.clientY >= rect.top + scroller.clientHeight) return;
    event.preventDefault();
    closeMenu();
    const additive = event.ctrlKey || event.metaKey;
    band = { start: contentPoint(event.clientX, event.clientY), x: event.clientX, y: event.clientY, additive, origin: additive ? new Set(selected) : new Set(), moved: false };
    window.addEventListener("mousemove", onBandMove);
    window.addEventListener("mouseup", endBand);
  });

  function onBandMove(event) {
    if (!band) return;
    band.x = event.clientX;
    band.y = event.clientY;
    if (!band.moved) {
      const now = contentPoint(band.x, band.y);
      if (Math.hypot(now.x - band.start.x, now.y - band.start.y) < 3) return;
      band.moved = true;
      root.classList.add("is-banding");
      bandFrame = requestAnimationFrame(bandTick);
    }
  }

  /// Each frame: scroll when the pointer is near the top or bottom edge, then draw and select.
  function bandTick() {
    if (!band) return;
    const rect = scroller.getBoundingClientRect();
    const edge = 40;
    if (band.y < rect.top + edge) scroller.scrollTop -= Math.ceil((rect.top + edge - band.y) / 3);
    else if (band.y > rect.bottom - edge) scroller.scrollTop += Math.ceil((band.y - (rect.bottom - edge)) / 3);
    drawBand(rect);
    bandFrame = requestAnimationFrame(bandTick);
  }

  function drawBand(rect) {
    const now = contentPoint(band.x, band.y);
    const area = {
      left: Math.min(band.start.x, now.x),
      right: Math.max(band.start.x, now.x),
      top: Math.min(band.start.y, now.y),
      bottom: Math.max(band.start.y, now.y),
    };
    // On screen, the band is cut to the visible part of the scroller.
    const offsetX = rect.left - scroller.scrollLeft;
    const offsetY = rect.top - scroller.scrollTop;
    const left = Math.max(area.left + offsetX, rect.left);
    const top = Math.max(area.top + offsetY, rect.top);
    const right = Math.min(area.right + offsetX, rect.left + scroller.clientWidth);
    const bottom = Math.min(area.bottom + offsetY, rect.top + scroller.clientHeight);
    bandBox.hidden = false;
    bandBox.style.left = `${left}px`;
    bandBox.style.top = `${top}px`;
    bandBox.style.width = `${Math.max(0, right - left)}px`;
    bandBox.style.height = `${Math.max(0, bottom - top)}px`;

    const next = new Set(band.origin);
    let last = "";
    for (const node of body.querySelectorAll(".gallery-tile")) {
      const box = node.getBoundingClientRect();
      const hit = !(box.right - offsetX < area.left || box.left - offsetX > area.right || box.bottom - offsetY < area.top || box.top - offsetY > area.bottom);
      if (!hit) continue;
      next.add(node.dataset.path);
      last = node.dataset.path;
    }
    const changed = next.size !== selected.size || [...next].some((path) => !selected.has(path));
    selected = next;
    if (last) {
      anchor = last;
      focusPath = last;
    }
    if (changed) paintSelection();
  }

  function endBand() {
    window.removeEventListener("mousemove", onBandMove);
    window.removeEventListener("mouseup", endBand);
    cancelAnimationFrame(bandFrame);
    bandBox.hidden = true;
    root.classList.remove("is-banding");
    // A plain click on empty space clears the selection.
    if (band && !band.moved && !band.additive && selected.size) clearSelection();
    band = null;
  }

  // ---- Arrow keys: move between photos by where they sit on screen ----

  function neighbour(nodes, from, key) {
    const index = nodes.indexOf(from);
    if (key === "ArrowLeft") return nodes[Math.max(0, index - 1)];
    if (key === "ArrowRight") return nodes[Math.min(nodes.length - 1, index + 1)];
    const here = from.getBoundingClientRect();
    const down = key === "ArrowDown";
    const x = here.left + here.width / 2;
    const y = here.top + here.height / 2;
    // The photo below (or above) that is nearest, favouring the same column.
    let best = null;
    let bestScore = Infinity;
    for (const node of nodes) {
      if (node === from) continue;
      const box = node.getBoundingClientRect();
      const dy = down ? box.top - (here.bottom - 2) : (here.top + 2) - box.bottom;
      if (dy < 0) continue;
      const score = dy + 2 * Math.abs(box.left + box.width / 2 - x) + Math.abs(box.top + box.height / 2 - y) * 0.01;
      if (score < bestScore) {
        bestScore = score;
        best = node;
      }
    }
    return best || from;
  }

  function moveFocus(key, extend) {
    const nodes = [...body.querySelectorAll(".gallery-tile:not(.is-filtered)")];
    if (!nodes.length) return;
    const from = nodes.find((node) => node.dataset.path === focusPath);
    let to;
    if (from) {
      to = neighbour(nodes, from, key);
    } else {
      // Start from the first photo in view.
      const top = scroller.getBoundingClientRect().top;
      to = nodes.find((node) => node.getBoundingClientRect().bottom > top) || nodes[0];
    }
    const path = to.dataset.path;
    if (extend && anchor) {
      const list = nodes.map((node) => node.dataset.path);
      const a = list.indexOf(anchor);
      const b = list.indexOf(path);
      selected = new Set(a < 0 ? [path] : list.slice(Math.min(a, b), Math.max(a, b) + 1));
    } else {
      selected = new Set([path]);
      anchor = path;
    }
    focusPath = path;
    root.classList.add("is-keyboard");
    paintSelection();
    to.scrollIntoView({ block: "nearest" });
  }

  function selectedItems() {
    return ordered().filter((item) => selected.has(item.path));
  }

  /// Keys for what the selection bar offers, while photos are selected: a letter then acts on
  /// them instead of starting the filter.
  function selectionShortcuts() {
    const picked = selectedItems();
    const present = picked.filter((item) => !item.missing).map((item) => item.path);
    const write = ctx.canWrite();
    const keys = {};
    if (write && present.length) {
      keys.a = () => pickAlbum(present);
      keys.t = () => ctx.tag(present);
    }
    if (present.length) keys.d = () => ctx.download(present);
    if (present.length === 1) keys.o = () => ctx.showInFolder(present[0]);
    if (write && route.tab !== "hidden" && picked.some((item) => !item.hidden)) keys.h = () => setHidden(picked.filter((item) => !item.hidden).map((item) => item.path), true);
    else if (write && picked.some((item) => item.hidden)) keys.h = () => setHidden(picked.filter((item) => item.hidden).map((item) => item.path), false);
    if (write && picked.some((item) => !item.lowQuality && !item.missing)) keys.l = () => setLowQuality(picked.filter((item) => !item.lowQuality && !item.missing).map((item) => item.path), true);
    else if (write && picked.some((item) => item.lowQuality)) keys.l = () => setLowQuality(picked.filter((item) => item.lowQuality).map((item) => item.path), false);
    return keys;
  }

  function renderSelectionBar() {
    selectionBar.hidden = selected.size === 0;
    if (!selected.size) return;
    const picked = selectedItems();
    const write = ctx.canWrite();
    const present = picked.filter((item) => !item.missing).map((item) => item.path);
    const button = (label, onclick, extra = {}) => el("button", { type: "button", onclick, ...extra }, label);
    // The button's key, shown on it.
    const keyed = (key, label, onclick, extra = {}) => button(label, onclick, { ...extra, title: `${extra.title || label} (${key.toUpperCase()})`, "aria-keyshortcuts": key.toUpperCase() });
    selectionBar.replaceChildren(...[
      el("strong", {}, `${number(selected.size)} selected`),
      write && present.length ? keyed("a", "Add to album…", () => pickAlbum(present)) : null,
      write && present.length && workspaces.length ? button("Show in workspace…", () => showInWorkspaces(present)) : null,
      write && pickedHere(picked).length ? button(`Remove from “${workspaceName(workspace)}”`, () => removeFromWorkspace(pickedHere(picked))) : null,
      write && present.length ? keyed("t", "Tag…", () => ctx.tag(present)) : null,
      write && present.length && present.every(resizable) ? button("Resize…", () => ctx.resize(present)) : null,
      write && present.length && picked.every(datable) ? button("Set date…", () => setDates(picked)) : null,
      write && ctx.canConvertVideos() && present.length && picked.every((item) => item.kind === "video") ? button("Convert video…", () => ctx.convertVideos(present, "format")) : null,
      present.length ? keyed("d", "Download", () => ctx.download(present)) : null,
      present.length === 1 ? keyed("o", "Show in folder", () => ctx.showInFolder(present[0])) : null,
      write && picked.some((item) => !item.hidden) && route.tab !== "hidden" ? keyed("h", "Hide from Photos", () => setHidden(picked.filter((item) => !item.hidden).map((item) => item.path), true)) : null,
      write && picked.some((item) => item.hidden) ? keyed("h", "Show in Photos", () => setHidden(picked.filter((item) => item.hidden).map((item) => item.path), false)) : null,
      write && picked.some((item) => !item.lowQuality && !item.missing) ? keyed("l", "Mark as low quality", () => setLowQuality(picked.filter((item) => !item.lowQuality && !item.missing).map((item) => item.path), true), { title: "Mark as low quality: left out of Photos, listed under Low quality" }) : null,
      write && picked.some((item) => item.lowQuality) ? keyed("l", "Not low quality", () => setLowQuality(picked.filter((item) => item.lowQuality).map((item) => item.path), false)) : null,
      write && current && picked.length === 1 && !picked[0].missing ? button("Use as cover", () => setCover(picked[0].path)) : null,
      write && current ? button("Remove from album", () => removeFromAlbum(picked.map((item) => item.path)), { class: "danger" }) : null,
      write && present.length ? button("Delete, never back up again…", () => deleteAndBlock(present), { class: "danger" }) : null,
      write && route.tab === "person" && picked.every((item) => item.faceId)
        ? button(`Not ${currentPerson && currentPerson.name ? currentPerson.name : "this person"}`, () => moveFaces(picked.map((item) => item.faceId), null), { class: "danger" })
        : null,
      button("Clear", clearSelection, { class: "gallery-clear" }),
    ].filter(Boolean));
  }

  // ---- Layouts: rows and masonry are placed here; squares and the list are plain CSS ----

  const dirty = new Set();
  let layoutFrame = 0;

  function scheduleLayout(gridNode) {
    if (gridNode) dirty.add(gridNode);
    else for (const node of body.querySelectorAll(".gallery-grid:not(.is-placeholder)")) dirty.add(node);
    cancelAnimationFrame(layoutFrame);
    layoutFrame = requestAnimationFrame(() => {
      const grids = [...dirty];
      dirty.clear();
      for (const node of grids) if (node.isConnected) layoutGrid(node);
    });
  }

  function layoutGrid(gridNode) {
    if (gridNode.classList.contains("is-placeholder")) return;
    const tiles = [...gridNode.children].filter((node) => node.classList.contains("gallery-tile") && !node.classList.contains("is-filtered"));
    if (view !== "justified" && view !== "masonry") {
      gridNode.style.height = "";
      for (const node of tiles) node.style.cssText = "";
      return;
    }
    const width = gridNode.clientWidth;
    if (!width) return;
    const target = Number(size.value) || 150;
    const aspect = (node) => {
      const item = byPath.get(node.dataset.path);
      return item && !item.missing ? aspectOf(item) : 1;
    };
    if (view === "justified") {
      // Rows as tall as the size slider, then stretched (or shrunk) to fill the width exactly.
      gridNode.style.height = "";
      let row = [];
      let sum = 0;
      const place = (height, last) => {
        row.forEach((node, index) => {
          node.style.cssText = `width:${Math.floor(aspect(node) * height * 100) / 100}px;height:${Math.round(height)}px`;
          node.classList.toggle("is-row-end", !last && index === row.length - 1);
        });
        row = [];
        sum = 0;
      };
      for (const node of tiles) {
        row.push(node);
        sum += aspect(node);
        const fill = (width - GAP * (row.length - 1)) / sum;
        if (fill <= target) place(fill, false);
      }
      if (row.length) place(target, true);
      return;
    }
    // Masonry: columns about as wide as the slider; each photo goes under the shortest column.
    const columns = Math.max(1, Math.round((width + GAP) / (target + GAP)));
    const columnWidth = (width - GAP * (columns - 1)) / columns;
    const heights = new Array(columns).fill(0);
    for (const node of tiles) {
      let column = 0;
      for (let i = 1; i < columns; i++) if (heights[i] < heights[column] - 1) column = i;
      const height = columnWidth / aspect(node);
      node.style.cssText = `left:${column * (columnWidth + GAP)}px;top:${heights[column]}px;width:${columnWidth}px;height:${height}px`;
      heights[column] += height + GAP;
    }
    gridNode.style.height = `${Math.max(0, Math.max(...heights) - GAP)}px`;
  }

  // New tiles (a month of the timeline coming in, an album opening) are laid out as they arrive.
  new MutationObserver((records) => {
    if (view !== "justified" && view !== "masonry") return;
    for (const record of records) {
      const owner = record.target.closest?.(".gallery-grid");
      if (owner) scheduleLayout(owner);
      for (const added of record.addedNodes) {
        if (added.nodeType !== 1) continue;
        if (added.classList.contains("gallery-grid")) scheduleLayout(added);
        for (const inner of added.querySelectorAll(".gallery-grid")) scheduleLayout(inner);
      }
    }
  }).observe(body, { childList: true, subtree: true });

  function setView(id) {
    view = id;
    try {
      localStorage.setItem(VIEW_KEY, id);
    } catch {}
    // Stay with the photos that were on screen: the first one in view keeps its place.
    const top = scroller.getBoundingClientRect().top;
    const keep = scroller.scrollTop > 0 ? [...body.querySelectorAll(".gallery-tile")].find((node) => node.getBoundingClientRect().bottom > top) : null;
    const before = keep ? keep.getBoundingClientRect().top - top : 0;
    paintView();
    scheduleLayout();
    sizePlaceholders();
    requestAnimationFrame(() => requestAnimationFrame(() => {
      if (keep?.isConnected) scroller.scrollTop += keep.getBoundingClientRect().top - top - before;
      scheduleScrubber();
    }));
  }

  function paintView() {
    body.dataset.view = view;
    // The list has no photo size; the slider stays in place so nothing moves.
    size.disabled = view === "list";
    sizeControl.classList.toggle("is-disabled", view === "list");
    for (const button of viewSwitch.children) button.setAttribute("aria-pressed", String(button.dataset.view === view));
  }
  paintView();

  // ---- Tile size ----

  function storedSize() {
    try {
      const value = Number(localStorage.getItem(SIZE_KEY));
      if (value >= 80 && value <= 320) return value;
    } catch {}
    return 150;
  }

  function applySize(value) {
    root.style.setProperty("--gallery-tile", `${value}px`);
    try {
      localStorage.setItem(SIZE_KEY, String(value));
    } catch {}
    sizePlaceholders();
    scheduleLayout();
    scheduleScrubber();
  }

  // ---- Photos: the whole timeline, laid out from the number of photos each day and
  // filled in a month at a time as it comes into view ----

  async function showPhotos({ keepFilter = false } = {}) {
    const mine = ++generation;
    months = [];
    if (!keepFilter) clearTimeout(timelineTimer);
    const filtered = filterQuery();
    actions.replaceChildren(...uploadButton(), el("button", { type: "button", onclick: rescan, title: "Look through the library again for new or changed photos" }, "Rescan"));
    body.replaceChildren(loading("Loading photos…"));
    let data;
    try {
      data = await api(`/api/gallery/days?${filtered.slice(1)}`);
    } catch (err) {
      if (!stale(mine)) body.replaceChildren(el("p", { class: "muted gallery-message" }, err.message));
      return;
    }
    if (stale(mine)) return;
    showStatus(data.status);
    hiddenCount = data.hidden || 0;
    lowCount = data.lowQuality || 0;
    renderHiddenButton();
    if (!filtered) timelineYears = [...new Set(data.days.map(({ day }) => Number(day.slice(0, 4))))];
    if (filtered) {
      const total = data.days.reduce((sum, { count }) => sum + count, 0);
      filterCount.textContent = total ? `${number(total)} found` : "Nothing matches";
    }
    if (!data.days.length && filtered) {
      body.replaceChildren(el("p", { class: "muted gallery-message" }, "Nothing in Photos matches the filter. Press Escape to clear it."));
      scheduleScrubber();
      return;
    }
    if (!data.days.length) {
      const space = workspaces.find((entry) => entry.id === workspace);
      body.replaceChildren(el("p", { class: "muted gallery-message" }, data.status.scanning
        ? "Looking for photos in the library…"
        : workspace === UNSORTED ? "Every photo and video is in a workspace."
        : space && !space.folders.length ? `Nothing in “${space.name}” yet. Pick photos for it anywhere: select them under All photos (or ${UNSORTED_NAME}) and choose Show in workspace.${ctx.isAdmin() ? " Or give it whole folders with Edit workspace, in the workspace menu." : ""}`
        : space ? `No photos or videos in “${space.name}” yet: it shows those in ${space.folders.map((folder) => `“${folder}”`).join(", ")}, and those picked into it with Show in workspace.`
        : "No photos or videos yet. Photos anywhere in the library show up here, newest first."));
      scheduleScrubber();
      return;
    }
    const byMonth = new Map();
    for (const { day, count } of data.days) {
      const key = day.slice(0, 7);
      if (!byMonth.has(key)) byMonth.set(key, { key, days: [], count: 0 });
      const month = byMonth.get(key);
      month.days.push({ day, count });
      month.count += count;
    }
    months = [...byMonth.values()];
    const sections = [];
    for (const month of months) {
      const [year, number_] = month.key.split("-").map(Number);
      Object.assign(month, {
        year,
        from: Date.UTC(year, number_ - 1, 1) / 1000,
        to: Date.UTC(year, number_, 1) / 1000,
        label: utc(Date.UTC(year, number_ - 1, 1), { month: "long", year: "numeric" }),
        short: utc(Date.UTC(year, number_ - 1, 1), { month: "short" }),
      });
      month.section = el("section", { class: "gallery-month-section", "data-month": month.key }, el("h2", { class: "gallery-month" }, month.label));
      for (const day of month.days) {
        day.grid = el("div", { class: "gallery-grid is-placeholder", "data-count": String(day.count) });
        month.section.append(el("section", { class: "gallery-day", "data-day": day.day }, el("h3", {}, dayLabel(day.day)), day.grid));
      }
      sections.push(month.section);
    }
    body.replaceChildren(...sections);
    if (!filtered) showMemories(mine);
    sizePlaceholders();
    monthObserver?.disconnect();
    monthObserver = new IntersectionObserver((entries) => {
      for (const entry of entries) {
        if (entry.isIntersecting) loadMonth(months.find((month) => month.section === entry.target), mine);
      }
    }, { root: scroller, rootMargin: "1500px 0px" });
    for (const month of months) monthObserver.observe(month.section);
    scheduleScrubber();
  }

  function renderHiddenButton() {
    actions.querySelector(".gallery-hidden-link")?.remove();
    actions.querySelector(".gallery-low-link")?.remove();
    if (lowCount) actions.prepend(el("a", { class: "button gallery-low-link", href: `${home()}/low-quality`, title: "Photos marked as low quality" }, `Low quality · ${number(lowCount)}`));
    if (hiddenCount) actions.prepend(el("a", { class: "button gallery-hidden-link", href: `${home()}/hidden`, title: "Photos left out of the timeline" }, `Hidden · ${number(hiddenCount)}`));
  }

  /// Hides photos from the timeline (or shows them again). The files are not touched.
  /// Deletes photos on the server for good, so phones don't back them up again.
  async function deleteAndBlock(paths) {
    try {
      const done = await ctx.deleteAndBlock(paths);
      if (!done) return;
      for (const path of paths) selected.delete(path);
      if (route.tab === "photos") {
        removeFromTimeline(paths);
        paintSelection();
      } else {
        show(location.hash);
      }
    } catch (err) {
      ctx.toast(err.message, true);
    }
  }

  async function setHidden(paths, hidden) {
    if (!paths.length) return;
    try {
      const data = await api("/api/gallery/hidden", { method: "POST", json: { paths, hidden } });
      ctx.toast(hidden
        ? `Hid ${plural(data.changed, "photo")} from Photos. ${data.changed === 1 ? "It is" : "They are"} still in ${data.changed === 1 ? "its folder" : "their folders"} and albums; see Hidden.`
        : `${plural(data.changed, "photo")} back in Photos`);
      for (const path of paths) selected.delete(path);
      if (route.tab === "photos" && hidden) {
        removeFromTimeline(paths);
        hiddenCount += data.changed;
        renderHiddenButton();
        paintSelection();
      } else {
        show(location.hash);
      }
    } catch (err) {
      ctx.toast(err.message, true);
    }
  }

  /// Marks photos as low quality (or clears the mark). The files are not touched.
  async function setLowQuality(paths, on) {
    if (!paths.length) return;
    try {
      const data = await api("/api/gallery/low-quality", { method: "POST", json: { paths, lowQuality: on } });
      ctx.toast(on
        ? `Marked ${plural(data.changed, "photo")} as low quality. ${data.changed === 1 ? "It is" : "They are"} left out of Photos; see Low quality.`
        : `${plural(data.changed, "photo")} no longer low quality`);
      for (const path of paths) selected.delete(path);
      lowQualityChanged(paths, on, data.changed);
    } catch (err) {
      ctx.toast(err.message, true);
    }
  }

  /// After photos are marked (or unmarked) here or in the viewer: out of the timeline in place,
  /// elsewhere shown again with their mark.
  function lowQualityChanged(paths, on, changed) {
    if (root.hidden) return;
    if (route.tab === "photos" && on) {
      removeFromTimeline(paths);
      lowCount += changed;
      renderHiddenButton();
      paintSelection();
    } else {
      show(location.hash);
    }
  }

  /// Sets the date of photos by hand, or moves them by an amount (kept by OwnNAS, the files are
  /// not changed). Photos then shows the day they went to.
  async function setDates(picked) {
    const items = picked.filter(datable);
    if (!items.length) return;
    try {
      await ctx.setDates(items.map((item) => item.path), { items, changed: showChangedDates });
    } catch (err) {
      ctx.toast(err.message, true);
    }
  }

  function showChangedDates(changed) {
    const photos = route.tab === "photos";
    show(location.hash);
    const day = photos && changed.length ? dateParts(changed[0])?.day : null;
    if (!day) return;
    const mine = generation;
    const until = Date.now() + 5000;
    const look = () => {
      if (stale(mine)) return;
      const section = body.querySelector(`.gallery-day[data-day="${day}"]`);
      if (section) section.scrollIntoView({ block: "start" });
      else if (Date.now() < until) setTimeout(look, 100);
    };
    look();
  }

  /// Takes photos out of the timeline in place, without reloading it.
  function removeFromTimeline(paths) {
    for (const path of paths) {
      body.querySelector(`.gallery-tile[data-path="${CSS.escape(path)}"]`)?.remove();
      byPath.delete(path);
    }
    for (const day of body.querySelectorAll(".gallery-day")) {
      const grid_ = day.querySelector(".gallery-grid");
      if (grid_ && !grid_.classList.contains("is-placeholder") && !grid_.children.length) day.remove();
    }
    months = months.filter((month) => {
      if (month.section.querySelector(".gallery-day")) return true;
      month.section.remove();
      return false;
    });
    scheduleScrubber();
  }

  // ---- Low quality: photos marked as such, left out of the timeline ----

  async function showLowQuality() {
    const mine = ++generation;
    actions.replaceChildren();
    body.replaceChildren(loading("Loading…"));
    try {
      const data = await api("/api/gallery/low-quality");
      if (stale(mine)) return;
      items = data.items;
      status.textContent = plural(items.length, "low quality photo");
      body.replaceChildren(
        el("nav", { class: "gallery-crumbs" }, el("a", { href: home() }, "Photos"), el("span", { "aria-hidden": "true" }, "›"), el("strong", {}, "Low quality")),
        el("p", { class: "muted gallery-note" }, "Photos marked as low quality are left out of Photos, Places and Memories. They are not moved or changed, and they still show in their folders, albums, and tags. Select some and choose Not low quality to bring them back."),
        items.length ? grid(items) : el("p", { class: "muted gallery-message" }, "No photo is marked as low quality."),
      );
    } catch (err) {
      if (!stale(mine)) body.replaceChildren(el("p", { class: "muted gallery-message" }, err.message));
    }
  }

  // ---- Hidden: photos left out of the timeline ----

  async function showHidden() {
    const mine = ++generation;
    actions.replaceChildren();
    body.replaceChildren(loading("Loading…"));
    try {
      const data = await api("/api/gallery/hidden");
      if (stale(mine)) return;
      items = data.items;
      status.textContent = plural(items.length, "hidden photo");
      body.replaceChildren(
        el("nav", { class: "gallery-crumbs" }, el("a", { href: home() }, "Photos"), el("span", { "aria-hidden": "true" }, "›"), el("strong", {}, "Hidden")),
        el("p", { class: "muted gallery-note" }, "These are left out of the Photos timeline. They are not moved or changed, and they still show in their folders, albums, and tags. Select some and choose Show in Photos to bring them back."),
        items.length ? grid(items) : el("p", { class: "muted gallery-message" }, "Nothing is hidden."),
      );
    } catch (err) {
      if (!stale(mine)) body.replaceChildren(el("p", { class: "muted gallery-message" }, err.message));
    }
  }

  async function loadMonth(month, mine) {
    if (!month || month.loaded || month.loading) return;
    month.loading = true;
    for (const day of month.days) day.grid.classList.add("is-loading");
    try {
      const data = await api(`/api/gallery/timeline?from=${month.from}&to=${month.to}&limit=50000${filterQuery()}`);
      if (stale(mine)) return;
      const byDay = new Map();
      for (const item of data.items) {
        const day = new Date(item.takenAt * 1000).toISOString().slice(0, 10);
        if (!byDay.has(day)) byDay.set(day, []);
        byDay.get(day).push(item);
      }
      for (const day of month.days) {
        day.grid.classList.remove("is-placeholder", "is-loading");
        day.grid.style.height = "";
        day.grid.replaceChildren(...(byDay.get(day.day) || []).map(tile));
        byDay.delete(day.day);
      }
      // Days the layout did not know about yet (photos indexed since it was made).
      for (const [day, list] of byDay) month.section.append(el("section", { class: "gallery-day" }, el("h3", {}, dayLabel(day)), grid(list)));
      month.loaded = true;
      monthObserver?.unobserve(month.section);
      scheduleScrubber();
    } catch (err) {
      if (!stale(mine)) ctx.toast(err.message, true);
    } finally {
      month.loading = false;
      for (const day of month.days) day.grid.classList.remove("is-loading");
    }
  }

  /// Gives days not loaded yet the height their photos will take, so the page (and the
  /// scrubber) has its real length from the start.
  /// Months not loaded yet get about the height they will have, so the scrollbar and the
  /// scrubber are right from the start.
  function sizePlaceholders() {
    const sample = body.querySelector(".gallery-grid");
    if (!sample) return;
    const width = sample.clientWidth || body.clientWidth;
    const target = Number(size.value) || 150;
    let height;
    if (view === "list") {
      const row = 56 + 2;
      height = (count) => count * row - 2;
    } else if (view === "justified") {
      // Photos are mostly 4:3 or 3:4; about 1.2 wide on average.
      const perRow = Math.max(1, width / (target * 1.2 + GAP));
      height = (count) => Math.ceil(count / perRow) * (target + GAP) - GAP;
    } else if (view === "masonry") {
      const columns = Math.max(1, Math.round((width + GAP) / (target + GAP)));
      const columnWidth = (width - GAP * (columns - 1)) / columns;
      height = (count) => Math.ceil(count / columns) * (columnWidth / 1.1 + GAP) - GAP;
    } else {
      const style = getComputedStyle(sample);
      const tracks = style.gridTemplateColumns.split(" ").filter(Boolean);
      const columns = Math.max(1, tracks.length);
      const tileSize = parseFloat(tracks[0]) || target;
      height = (count) => {
        const rows = Math.ceil(count / columns);
        return rows * tileSize + Math.max(0, rows - 1) * GAP;
      };
    }
    for (const placeholder of body.querySelectorAll(".gallery-grid.is-placeholder")) {
      placeholder.style.height = `${Math.max(0, height(Number(placeholder.dataset.count)))}px`;
    }
  }

  function showStatus(info) {
    clearTimeout(statusTimer);
    if (!info) return;
    // In a workspace, count its photos rather than the whole library's.
    const space = workspaces.find((entry) => entry.id === workspace);
    if (space) info = { ...info, total: space.photos };
    else if (workspace === UNSORTED) info = { ...info, total: unsortedCount };
    if (info.scanning) {
      status.textContent = `Looking for photos… ${number(info.seen)} found`;
      const mine = generation;
      statusTimer = setTimeout(async () => {
        try {
          const next = await api("/api/gallery/status");
          if (stale(mine)) return;
          // When a scan ends, show what it found.
          if (!next.scanning && route.tab === "photos") showPhotos();
          else showStatus(next);
        } catch {}
      }, 2000);
    } else if (info.thumbnailing && info.thumbsDone < info.thumbsTotal) {
      status.textContent = `${plural(info.total, "photo or video", "photos and videos")} · making thumbnails ${number(info.thumbsDone)} of ${number(info.thumbsTotal)}${info.pausedForBackup ? " · waiting for the backup to finish" : ""}`;
      const mine = generation;
      statusTimer = setTimeout(async () => {
        try {
          const next = await api("/api/gallery/status");
          if (!stale(mine)) showStatus(next);
        } catch {}
      }, 3000);
    } else {
      status.textContent = info.error ? `Could not finish looking for photos: ${info.error}` : plural(info.total, "photo or video", "photos and videos");
    }
  }

  /// Upload, in the Photos tab, for those who may write.
  function uploadButton() {
    if (!ctx.canWrite()) return [];
    return [el("button", { type: "button", class: "gallery-upload-button", title: "Add photos and videos here. Those already in the library are found and skipped.", onclick: () => uploadPhotos() }, "Upload")];
  }

  async function uploadPhotos(files = []) {
    try {
      const module = await import("/assets/photo-upload.js");
      await loadWorkspaces();
      const space = workspaces.find((entry) => entry.id === workspace);
      module.openPhotoUpload({
        // Seen from the photos in no workspace, uploads go where the files say, as under All.
        workspace: space ? space.id : null,
        name: space ? space.name : "",
        folders: space ? space.folders : [],
        api: ctx.api,
        toast: ctx.toast,
        pickFolder: ctx.pickFolder,
        files,
        // Their dates and thumbnails come from the scan, which then shows them here.
        onUploaded: rescan,
      });
    } catch (err) {
      ctx.toast(err.message, true);
    }
  }

  async function rescan() {
    try {
      showStatus(await api("/api/gallery/rescan", { method: "POST" }));
      ctx.toast("Looking through the library for photos");
    } catch (err) {
      ctx.toast(err.message, true);
    }
  }

  // ---- The scrubber: years and months down the side, to jump through the timeline ----

  let scrubberFrame = 0;
  function scheduleScrubber() {
    cancelAnimationFrame(scrubberFrame);
    scrubberFrame = requestAnimationFrame(buildScrubber);
  }

  function buildScrubber() {
    const show = route.tab === "photos" && months.length > 1 && scroller.scrollHeight > scroller.clientHeight * 1.5;
    scrubber.hidden = !show;
    if (!show) return;
    const scrollable = Math.max(1, scroller.scrollHeight - scroller.clientHeight);
    const height = scrubber.clientHeight;
    const marks = [];
    let lastYear = null;
    let lastLabel = -100;
    let lastDot = -100;
    for (const month of months) {
      month.fraction = Math.min(1, month.section.offsetTop / scrollable);
      const y = month.fraction * height;
      if (month.year !== lastYear && y - lastLabel >= 18) {
        marks.push(el("span", { class: "gallery-scrubber-year", style: `top:${y}px` }, String(month.year)));
        lastLabel = y;
        lastDot = y;
      } else if (y - lastDot >= 6 && y - lastLabel >= 12) {
        marks.push(el("span", { class: "gallery-scrubber-dot", style: `top:${y}px`, title: month.label }));
        lastDot = y;
      }
      lastYear = month.year;
    }
    scrubber.replaceChildren(...marks, scrubberThumb, scrubberBubble);
    moveThumb();
  }

  function moveThumb() {
    if (scrubber.hidden) return;
    const scrollable = Math.max(1, scroller.scrollHeight - scroller.clientHeight);
    scrubberThumb.style.top = `${(scroller.scrollTop / scrollable) * scrubber.clientHeight}px`;
  }

  function monthAt(fraction) {
    let found = months[0];
    for (const month of months) {
      if (month.fraction <= fraction + 1e-6) found = month;
      else break;
    }
    return found;
  }

  function scrubTo(event, jump) {
    const rect = scrubber.getBoundingClientRect();
    const fraction = Math.min(1, Math.max(0, (event.clientY - rect.top) / rect.height));
    const month = monthAt(fraction);
    if (!month) return;
    scrubberBubble.hidden = false;
    scrubberBubble.textContent = month.label;
    scrubberBubble.style.top = `${event.clientY - rect.top}px`;
    if (jump) scroller.scrollTop = month.section.offsetTop;
  }

  let scrubbing = false;
  scrubber.addEventListener("pointerdown", (event) => {
    event.preventDefault();
    scrubbing = true;
    scrubber.setPointerCapture(event.pointerId);
    scrubber.classList.add("is-active");
    scrubTo(event, true);
  });
  scrubber.addEventListener("pointermove", (event) => scrubTo(event, scrubbing));
  const stopScrub = () => {
    scrubbing = false;
    scrubber.classList.remove("is-active");
    scrubberBubble.hidden = true;
  };
  scrubber.addEventListener("pointerup", stopScrub);
  scrubber.addEventListener("pointercancel", stopScrub);
  scrubber.addEventListener("pointerleave", () => {
    if (!scrubbing) scrubberBubble.hidden = true;
  });
  scroller.addEventListener("scroll", moveThumb, { passive: true });
  let lastWidth = 0;
  new ResizeObserver(() => {
    sizePlaceholders();
    // Rows and columns depend on the width only.
    if (scroller.clientWidth !== lastWidth) {
      lastWidth = scroller.clientWidth;
      scheduleLayout();
    }
    scheduleScrubber();
  }).observe(scroller);

  // ---- Albums ----

  async function showAlbums(id) {
    const mine = ++generation;
    body.replaceChildren(loading("Loading albums…"));
    try {
      const data = await api(`/api/albums${id ? `?id=${id}` : ""}`);
      if (stale(mine)) return;
      current = data.album;
      // An album opened from elsewhere (a link in the files) shows in its own workspace.
      // (Seen from the photos in no workspace, the albums in no workspace are its own.)
      if (current && workspace !== null && (current.workspaceId ?? UNSORTED) !== workspace) {
        setWorkspace(current.workspaceId ?? null);
        history.replaceState(null, "", `${home()}/albums/${current.id}`);
        paintWorkspace();
      }
      items = current ? sortAlbumItems(data.items) : data.items;
      cardAlbums = new Map(data.albums.map((album) => [album.id, album]));
      status.textContent = current ? `${plural(current.count, "photo")}${current.albums ? ` · ${plural(current.albums, "album")}` : ""}` : plural(data.albums.length, "album");
      renderAlbumActions();
      const crumbs = el("nav", { class: "gallery-crumbs", "aria-label": "Album path" },
        el("a", { href: `${home()}/albums` }, "Albums"),
        data.breadcrumb.map((crumb, i) => [
          el("span", { "aria-hidden": "true" }, "›"),
          i === data.breadcrumb.length - 1 ? el("strong", {}, crumb.name) : el("a", { href: `${home()}/albums/${crumb.id}` }, crumb.name),
        ]));
      const cards = data.albums.length ? el("div", { class: "gallery-albums" }, data.albums.map(albumCard)) : null;
      let content;
      if (current) {
        content = items.length ? grid(items) : el("p", { class: "muted gallery-message" },
          ctx.canWrite() ? "No photos in this album yet. Select photos in Photos, or right-click them in the files, and choose Add to album." : "No photos in this album yet.");
      } else if (!cards) {
        content = el("p", { class: "muted gallery-message" },
          ctx.canWrite() ? "No albums yet. Albums gather photos from anywhere in the library without moving them; albums can hold other albums, like folders." : "No albums yet.");
      }
      body.replaceChildren(...[crumbs, cards, current && cards && items.length ? el("h3", { class: "gallery-subhead" }, "Photos") : null, content].filter(Boolean));
    } catch (err) {
      if (!stale(mine)) body.replaceChildren(el("p", { class: "muted gallery-message" }, err.message));
    }
  }

  function albumCard(album) {
    const cover = album.cover
      ? el("img", { src: thumbUrl({ path: album.cover }), alt: "", loading: "lazy" })
      : el("span", { class: "gallery-album-empty", "aria-hidden": "true" }, "▢");
    const detail = [album.count ? plural(album.count, "photo") : "", album.albums ? plural(album.albums, "album") : ""].filter(Boolean).join(" · ") || "Empty";
    const space = workspace === null && album.parentId === null && album.workspaceId ? workspaceName(album.workspaceId) : "";
    return el("a", { class: "gallery-album", href: `${home()}/albums/${album.id}`, "data-album": String(album.id) },
      el("span", { class: "gallery-album-cover" }, cover, space ? el("span", { class: "gallery-album-workspace", title: `In the workspace “${space}”` }, space) : null),
      el("strong", {}, album.name),
      el("span", { class: "muted" }, detail));
  }

  // ---- Sorting an album's photos (kept in this browser, for every album) ----

  const ALBUM_SORTS = [
    ["taken-new", "Date taken, newest first"],
    ["taken-old", "Date taken, oldest first"],
    ["added-new", "Recently added first"],
    ["added-old", "Added first"],
    ["name", "Name"],
  ];
  function albumSort() {
    try {
      const stored = localStorage.getItem("ownnas.gallery.albumSort");
      return ALBUM_SORTS.some(([id]) => id === stored) ? stored : "taken-new";
    } catch {
      return "taken-new";
    }
  }
  const nameCollator = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });
  function sortAlbumItems(list, how = albumSort()) {
    const when = (item) => item.takenAt ?? item.addedAt ?? 0;
    const added = (item) => item.addedAt ?? 0;
    const byName = (a, b) => nameCollator.compare(nameOf(a.path), nameOf(b.path)) || nameCollator.compare(a.path, b.path);
    const order = {
      "taken-new": (a, b) => when(b) - when(a) || byName(b, a),
      "taken-old": (a, b) => when(a) - when(b) || byName(a, b),
      "added-new": (a, b) => added(b) - added(a) || when(b) - when(a),
      "added-old": (a, b) => added(a) - added(b) || when(a) - when(b),
      name: byName,
    }[how];
    return [...list].sort(order);
  }
  function setAlbumSort(how) {
    try {
      localStorage.setItem("ownnas.gallery.albumSort", how);
    } catch {}
    items = sortAlbumItems(items, how);
    // The tiles are kept (and their pictures), only put in the new order.
    const gridNode = body.querySelector(".gallery-grid");
    if (!gridNode) return;
    const byTile = new Map([...gridNode.querySelectorAll(".gallery-tile")].map((node) => [node.dataset.path, node]));
    gridNode.replaceChildren(...items.map((item) => byTile.get(item.path) || tile(item)));
    scheduleLayout(gridNode);
  }

  function renderAlbumActions() {
    actions.replaceChildren();
    if (current && current.count > 1) {
      const sort = el("select", { class: "gallery-sort", "aria-label": "Sort the photos", title: "Sort the photos in this album" },
        ALBUM_SORTS.map(([id, label]) => el("option", { value: id }, label)));
      sort.value = albumSort();
      sort.addEventListener("change", () => setAlbumSort(sort.value));
      actions.append(sort);
    }
    if (!ctx.canWrite()) return;
    actions.append(el("button", { type: "button", onclick: () => newAlbum(current ? current.id : null) }, current ? "New album inside" : "New album"));
    if (!current) return;
    actions.append(
      el("button", { type: "button", onclick: () => renameAlbum() }, "Rename"),
      el("button", { type: "button", onclick: () => moveAlbum() }, "Move…"),
      el("button", { type: "button", class: "danger", onclick: () => deleteAlbum() }, "Delete album"),
    );
  }

  async function newAlbum(parentId, { open = true } = {}) {
    const name = await ctx.askText(parentId ? "New album inside this one" : "New album", "Name", "", "Create");
    if (name === null || !name.trim()) return null;
    try {
      const data = await api("/api/albums", { method: "POST", json: { name: name.trim(), parentId } });
      if (open) location.hash = `${home()}/albums/${data.album.id}`;
      return data.album;
    } catch (err) {
      ctx.toast(err.message, true);
      return null;
    }
  }

  async function renameAlbum(album = current) {
    const name = await ctx.askText("Rename album", "Name", album.name, "Rename");
    if (name === null || !name.trim() || name.trim() === album.name) return;
    try {
      await api("/api/albums", { method: "PATCH", json: { id: album.id, name: name.trim() } });
      showAlbums(route.id);
    } catch (err) {
      ctx.toast(err.message, true);
    }
  }

  async function moveAlbum(album = current) {
    const target = await chooseAlbum({ title: `Move “${album.name}” into…`, ok: "Move here", top: true, exclude: album.id });
    if (target === undefined) return;
    try {
      await api("/api/albums", { method: "PATCH", json: { id: album.id, move: true, parentId: target } });
      ctx.toast(target === null ? `Moved “${album.name}” to the top` : "Album moved");
      showAlbums(route.id);
    } catch (err) {
      ctx.toast(err.message, true);
    }
  }

  async function deleteAlbum(album = current) {
    const inside = album.albums ? ` and the ${plural(album.albums, "album")} inside it` : "";
    if (!(await ctx.askConfirm(`Delete the album “${album.name}”${inside}? The photos stay where they are; only the album goes.`, "Delete album"))) return;
    try {
      await api(`/api/albums?id=${album.id}`, { method: "DELETE" });
      ctx.toast(`Deleted the album “${album.name}”`);
      if (current && album.id === current.id) location.hash = album.parentId ? `${home()}/albums/${album.parentId}` : `${home()}/albums`;
      else showAlbums(route.id);
    } catch (err) {
      ctx.toast(err.message, true);
    }
  }

  async function removeFromAlbum(paths) {
    try {
      await api("/api/albums/items", { method: "POST", json: { albumId: current.id, paths, action: "remove" } });
      ctx.toast(`Removed ${plural(paths.length, "photo")} from “${current.name}”`);
      selected = new Set();
      showAlbums(current.id);
    } catch (err) {
      ctx.toast(err.message, true);
    }
  }

  async function setCover(path) {
    try {
      await api("/api/albums", { method: "PATCH", json: { id: current.id, setCover: true, cover: path } });
      ctx.toast("Cover changed");
      clearSelection();
    } catch (err) {
      ctx.toast(err.message, true);
    }
  }

  // ---- Context menus ----

  function closeMenu() {
    if (!menu) return;
    menu.remove();
    menu = null;
    document.removeEventListener("pointerdown", onOutside, true);
    document.removeEventListener("keydown", onMenuKey, true);
    window.removeEventListener("blur", closeMenu);
    scroller.removeEventListener("scroll", closeMenu);
  }

  function onOutside(event) {
    if (menu && !menu.contains(event.target)) closeMenu();
  }

  function onMenuKey(event) {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      closeMenu();
    }
  }

  /// A menu like the file browser's: `entries` are {label, icon, run, danger}; falsy ones are
  /// skipped. With `keepOrder`, the entries stay in their order and "-" separates groups.
  function openMenu(x, y, label, entries, { keepOrder = false } = {}) {
    closeMenu();
    menu = el("div", { class: "menu gallery-menu", role: "menu", "data-keep-order": keepOrder ? "1" : null }, label ? el("div", { class: "menu-label" }, label) : null);
    for (const entry of entries.filter(Boolean)) {
      if (entry === "-") {
        if (menu.lastChild && menu.lastChild.tagName === "BUTTON") menu.append(el("div", { class: "menu-separator", role: "separator" }));
        continue;
      }
      const button = el("button", { type: "button", role: "menuitem", "data-menu": entry.icon, class: entry.danger ? "danger" : null }, entry.label);
      button.addEventListener("click", () => {
        closeMenu();
        entry.run();
      });
      menu.append(button);
    }
    document.body.append(menu);
    ctx.decorateMenu(menu);
    const rect = menu.getBoundingClientRect();
    menu.style.left = `${Math.max(8, Math.min(x, window.innerWidth - rect.width - 8))}px`;
    menu.style.top = `${Math.max(8, Math.min(y, window.innerHeight - rect.height - 8))}px`;
    document.addEventListener("pointerdown", onOutside, true);
    document.addEventListener("keydown", onMenuKey, true);
    window.addEventListener("blur", closeMenu);
    scroller.addEventListener("scroll", closeMenu, { once: true });
    menu.querySelector("button")?.focus();
  }

  function photoMenu(event, item) {
    // A right-click on a selected photo acts on the whole selection; otherwise on that photo.
    const picked = selected.has(item.path) ? selectedItems() : [item];
    const present = picked.filter((entry) => !entry.missing);
    const paths = present.map((entry) => entry.path);
    const one = picked.length === 1 ? picked[0] : null;
    const write = ctx.canWrite();
    openMenu(event.clientX, event.clientY, one ? nameOf(one.path) : `${number(picked.length)} photos`, [
      one && !one.missing && { label: "Open", icon: "open", run: () => ctx.openPreview(one, ordered().filter((entry) => !entry.missing)) },
      write && paths.length && { label: "Add to album…", icon: "addToAlbum", run: () => pickAlbum(paths) },
      write && paths.length && workspaces.length && { label: "Show in workspace…", icon: "workspace", run: () => showInWorkspaces(paths) },
      write && pickedHere(picked).length && {
        label: `Remove from “${workspaceName(workspace)}”`,
        icon: "removeFromAlbum",
        run: () => removeFromWorkspace(pickedHere(picked)),
      },
      write && paths.length && { label: "Tag…", icon: "bulkTag", run: () => ctx.tag(paths) },
      write && paths.length && paths.every(resizable) && { label: "Resize…", icon: "resize", run: () => ctx.resize(paths) },
      write && present.length && picked.every(datable) && { label: picked.length === 1 ? "Set date…" : `Set date of ${number(picked.length)}…`, icon: "photoDate", run: () => setDates(present) },
      write && ctx.canConvertVideos() && present.length && present.every((entry) => entry.kind === "video") && { label: "Convert video…", icon: "convertVideo", run: () => ctx.convertVideos(paths, "format") },
      paths.length && { label: "Download", icon: "download", run: () => ctx.download(paths) },
      one && !one.missing && { label: "Show in folder", icon: "folder", run: () => ctx.showInFolder(one.path) },
      one && !one.missing && smart && smart.available && { label: "Find similar photos", icon: "findSimilar", run: () => ctx.findSimilar(one.path) },
      write && route.tab === "person" && picked.every((entry) => entry.faceId) && {
        label: `Not ${currentPerson && currentPerson.name ? currentPerson.name : "this person"}`,
        icon: "removeFromAlbum",
        danger: true,
        run: () => moveFaces(picked.map((entry) => entry.faceId), null),
      },
      write && route.tab === "person" && picked.every((entry) => entry.faceId) && {
        label: "This is someone else…",
        icon: "move",
        run: async () => {
          const to = await choosePerson("Who is it?", currentPerson && currentPerson.id);
          if (to) moveFaces(picked.map((entry) => entry.faceId), to);
        },
      },
      write && route.tab !== "hidden" && picked.some((entry) => !entry.hidden) && {
        label: picked.length === 1 ? "Hide from Photos" : `Hide ${number(picked.length)} from Photos`,
        icon: "hide",
        run: () => setHidden(picked.filter((entry) => !entry.hidden).map((entry) => entry.path), true),
      },
      write && picked.some((entry) => entry.hidden) && {
        label: "Show in Photos",
        icon: "toggleHidden",
        run: () => setHidden(picked.filter((entry) => entry.hidden).map((entry) => entry.path), false),
      },
      write && picked.some((entry) => !entry.lowQuality && !entry.missing) && {
        label: picked.length === 1 ? "Mark as low quality" : `Mark ${number(picked.length)} as low quality`,
        icon: "lowQuality",
        run: () => setLowQuality(picked.filter((entry) => !entry.lowQuality && !entry.missing).map((entry) => entry.path), true),
      },
      write && picked.some((entry) => entry.lowQuality) && {
        label: "Not low quality",
        icon: "lowQuality",
        run: () => setLowQuality(picked.filter((entry) => entry.lowQuality).map((entry) => entry.path), false),
      },
      !one || selected.has(one.path) ? { label: "Clear selection", icon: "close", run: clearSelection } : { label: "Select", icon: "check", run: () => { selected.add(one.path); paintSelection(); } },
      write && current && one && !one.missing && { label: "Use as album cover", icon: "cover", run: () => setCover(one.path) },
      write && current && { label: picked.length === 1 ? "Remove from album" : `Remove ${number(picked.length)} from album`, icon: "removeFromAlbum", danger: true, run: () => removeFromAlbum(picked.map((entry) => entry.path)) },
      write && paths.length && { label: "Delete, never back up again…", icon: "deleteBlock", danger: true, run: () => deleteAndBlock(paths) },
    ]);
  }

  function albumMenu(event, album) {
    const write = ctx.canWrite();
    openMenu(event.clientX, event.clientY, album.name, [
      { label: "Open", icon: "open", run: () => { location.hash = `${home()}/albums/${album.id}`; } },
      write && { label: "New album inside…", icon: "newAlbum", run: () => newAlbum(album.id) },
      write && { label: "Rename…", icon: "rename", run: () => renameAlbum(album) },
      write && { label: "Move…", icon: "move", run: () => moveAlbum(album) },
      write && workspaces.length && { label: "Move to workspace…", icon: "workspace", run: () => albumWorkspaceMenu(event, album) },
      write && { label: "Delete album", icon: "delete", danger: true, run: () => deleteAlbum(album) },
    ]);
  }

  /// Where an album (with the albums inside it) can go: another workspace, or none.
  function albumWorkspaceMenu(event, album) {
    const move = async (target) => {
      try {
        await api("/api/albums", { method: "PATCH", json: { id: album.id, setWorkspace: true, workspaceId: target } });
        ctx.toast(target === null ? `“${album.name}” is in no workspace now: it shows under All photos` : `Moved “${album.name}” to “${workspaceName(target)}”`);
        if (current && current.id === album.id) location.hash = `#gallery/${target === null ? "all" : `w${target}`}/albums/${album.id}`;
        else showAlbums(route.id);
      } catch (err) {
        ctx.toast(err.message, true);
      }
    };
    openMenu(event.clientX, event.clientY, `Move “${album.name}” to`, [
      ...workspaces.filter((entry) => entry.id !== album.workspaceId).map((entry) => ({ label: entry.name, icon: "workspace", run: () => move(entry.id) })),
      album.workspaceId && { label: "No workspace (All photos only)", icon: "close", run: () => move(null) },
    ]);
  }

  function spaceMenu(event) {
    const write = ctx.canWrite();
    openMenu(event.clientX, event.clientY, current ? current.name : "Albums", [
      write && { label: current ? "New album inside…" : "New album…", icon: "newAlbum", run: () => newAlbum(current ? current.id : null) },
      ordered().length && { label: "Select all", icon: "check", run: () => { selected = new Set(ordered().map((item) => item.path)); paintSelection(); } },
      write && current && { label: "Rename…", icon: "rename", run: () => renameAlbum() },
      write && current && { label: "Move…", icon: "move", run: () => moveAlbum() },
      write && current && workspaces.length && { label: "Move to workspace…", icon: "workspace", run: () => albumWorkspaceMenu(event, current) },
      current && current.parentId !== null && { label: "Open the album above", icon: "open", run: () => { location.hash = `${home()}/albums/${current.parentId}`; } },
      write && current && { label: "Delete album", icon: "delete", danger: true, run: () => deleteAlbum() },
    ]);
  }

  /// A day in the timeline: everything taken that day at once.
  function dayMenu(event, section) {
    const write = ctx.canWrite();
    const list = [...section.querySelectorAll(".gallery-tile")].map((node) => byPath.get(node.dataset.path)).filter((item) => item && !item.missing);
    if (!list.length) return false;
    const paths = list.map((item) => item.path);
    const label = section.querySelector("h3")?.textContent || "This day";
    openMenu(event.clientX, event.clientY, `${label} · ${plural(list.length, "photo")}`, [
      { label: "Select this day", icon: "check", run: () => { for (const path of paths) selected.add(path); paintSelection(); } },
      write && { label: "Add this day to album…", icon: "addToAlbum", run: () => pickAlbum(paths) },
      write && workspaces.length && { label: "Show this day in workspace…", icon: "workspace", run: () => showInWorkspaces(paths) },
      write && { label: "Tag this day…", icon: "bulkTag", run: () => ctx.tag(paths) },
      { label: "Download this day", icon: "download", run: () => ctx.download(paths) },
      write && { label: "Hide this day from Photos", icon: "hide", run: () => setHidden(paths, true) },
    ]);
    return true;
  }

  function photosMenu(event) {
    const shown = ordered();
    openMenu(event.clientX, event.clientY, "Photos", [
      shown.length && { label: "Select all shown", icon: "check", run: () => { selected = new Set(shown.map((item) => item.path)); paintSelection(); } },
      selected.size && { label: "Clear selection", icon: "close", run: clearSelection },
      { label: "Rescan the library", icon: "restore", run: rescan },
      hiddenCount && { label: `Hidden photos (${number(hiddenCount)})`, icon: "hide", run: () => { location.hash = `${home()}/hidden`; } },
      lowCount && { label: `Low quality photos (${number(lowCount)})`, icon: "lowQuality", run: () => { location.hash = `${home()}/low-quality`; } },
    ]);
  }

  root.addEventListener("contextmenu", (event) => {
    if (event.target.closest(".gallery-head, .gallery-selection, input, textarea")) return;
    const tileNode = event.target.closest(".gallery-tile");
    const card = event.target.closest(".gallery-album");
    const personCard = event.target.closest(".gallery-person");
    if (personCard) {
      const person = people.find((entry) => entry.id === Number(personCard.dataset.person));
      if (!person) return;
      event.preventDefault();
      const write = ctx.canWrite();
      openMenu(event.clientX, event.clientY, person.name || "Unnamed person", [
        { label: "Open", icon: "open", run: () => { location.hash = `${home()}/people/${person.id}`; } },
        write && { label: person.name ? "Rename…" : "Add a name…", icon: "rename", run: () => renamePerson(person) },
        write && { label: "Same person as…", icon: "move", run: () => mergePerson(person) },
        write && { label: person.hidden ? "Show in People" : "Hide from People", icon: "hide", run: () => hidePerson(person, !person.hidden) },
      ]);
      return;
    }
    if (tileNode) {
      const item = byPath.get(tileNode.dataset.path);
      if (!item) return;
      event.preventDefault();
      photoMenu(event, item);
    } else if (card) {
      const album = cardAlbums.get(Number(card.dataset.album));
      if (!album) return;
      event.preventDefault();
      albumMenu(event, album);
    } else if (route.tab === "albums") {
      event.preventDefault();
      spaceMenu(event);
    } else if (route.tab === "photos") {
      const day = event.target.closest(".gallery-day");
      event.preventDefault();
      if (!day || !dayMenu(event, day)) photosMenu(event);
    }
  });

  // ---- Choosing an album (to add photos to, or to move an album into) ----

  /// Resolves with the album id chosen, null for "top level" (when `top`), or undefined if cancelled.
  function chooseAlbum({ title, ok, top = false, exclude = null }) {
    return new Promise((resolve) => {
      let albums = [];
      let names = new Map(); // workspace id -> name, to tell albums apart under All photos
      let choice;
      const filter = el("input", { type: "search", placeholder: "Find an album", "aria-label": "Find an album" });
      const list = el("div", { class: "album-picker-list", role: "listbox", "aria-label": "Albums" });
      const confirm = el("button", { type: "button", class: "primary", disabled: true }, ok);
      const create = el("button", { type: "button" }, "New album");
      const dialog = el("dialog", { class: "album-picker" },
        el("h3", {}, title), filter, list,
        el("div", { class: "dialog-actions" }, create, el("span", { class: "spacer" }), el("button", { type: "button", onclick: () => dialog.close() }, "Cancel"), confirm));
      document.body.append(dialog);
      let result;
      dialog.addEventListener("close", () => {
        dialog.remove();
        resolve(result);
      });
      confirm.addEventListener("click", () => {
        result = choice;
        dialog.close();
      });

      const excluded = new Set();
      function rows() {
        const byParent = new Map();
        for (const album of albums) {
          const key = album.parentId ?? null;
          if (!byParent.has(key)) byParent.set(key, []);
          byParent.get(key).push(album);
        }
        excluded.clear();
        if (exclude !== null) {
          const stack = [exclude];
          while (stack.length) {
            const id = stack.pop();
            excluded.add(id);
            for (const child of byParent.get(id) || []) stack.push(child.id);
          }
        }
        const out = [];
        const walk = (parent, depth, path) => {
          for (const album of byParent.get(parent) || []) {
            const space = !path && workspace === null && album.workspaceId ? names.get(album.workspaceId) : "";
            const full = path ? `${path} / ${album.name}` : space ? `${album.name} (${space})` : album.name;
            out.push({ album, depth, full });
            walk(album.id, depth + 1, full);
          }
        };
        walk(null, 0, "");
        return out;
      }

      function render() {
        const query = filter.value.trim().toLowerCase();
        const options = [];
        if (top && !query) options.push({ id: null, label: "Top level (not inside an album)", depth: 0 });
        for (const row of rows()) {
          if (excluded.has(row.album.id)) continue;
          if (query && !row.full.toLowerCase().includes(query)) continue;
          options.push({ id: row.album.id, label: query || row.depth === 0 ? row.full : row.album.name, depth: query ? 0 : row.depth, count: row.album.count });
        }
        list.replaceChildren(...options.map((option) => {
          const button = el("button", {
            type: "button",
            role: "option",
            class: "album-picker-row",
            "aria-selected": option.id === choice ? "true" : "false",
            style: `--depth:${option.depth}`,
          }, el("span", {}, option.label), option.count ? el("span", { class: "muted" }, number(option.count)) : null);
          button.addEventListener("click", () => {
            choice = option.id;
            confirm.disabled = false;
            render();
          });
          button.addEventListener("dblclick", () => {
            result = option.id;
            dialog.close();
          });
          return button;
        }));
        if (!options.length) list.append(el("p", { class: "muted" }, albums.length ? "No album matches." : "No albums yet. Create one with New album."));
      }

      async function load() {
        try {
          const tree = await api("/api/albums/tree");
          albums = tree.albums;
          names = new Map((tree.workspaces || []).map((entry) => [entry.id, entry.name]));
          render();
        } catch (err) {
          list.replaceChildren(el("p", { class: "muted" }, err.message));
        }
      }

      filter.addEventListener("input", render);
      create.addEventListener("click", async () => {
        const parent = choice === undefined ? null : choice;
        const album = await newAlbum(parent, { open: false });
        if (!album) return;
        choice = album.id;
        confirm.disabled = false;
        filter.value = "";
        await load();
      });
      dialog.showModal();
      load();
    });
  }

  async function pickAlbum(paths) {
    if (!paths.length) return;
    // From the files (the Gallery hidden), any album can be chosen, whatever its workspace.
    const shown = workspace;
    if (root.hidden) workspace = null;
    let id;
    try {
      id = await chooseAlbum({ title: `Add ${plural(paths.length, "photo")} to…`, ok: "Add" });
    } finally {
      workspace = shown;
    }
    if (id === undefined || id === null) return;
    try {
      const data = await api("/api/albums/items", { method: "POST", json: { albumId: id, paths } });
      const already = paths.length - data.changed;
      const space = data.pickedIntoWorkspace && data.album.workspaceId ? workspaceName(data.album.workspaceId) : "";
      ctx.toast(`Added ${plural(data.changed, "photo")} to “${data.album.name}”${already ? ` (${number(already)} already there)` : ""}${space ? `, and ${number(data.pickedIntoWorkspace)} to the workspace “${space}”` : ""}`);
      if (space) loadWorkspaces();
      clearSelection();
      if (route.tab === "albums") showAlbums(route.id);
    } catch (err) {
      ctx.toast(err.message, true);
    }
  }

  // ---- Tags ----

  async function showTags(tag) {
    const mine = ++generation;
    body.replaceChildren(loading("Loading tags…"));
    actions.replaceChildren();
    try {
      if (!tag) {
        items = [];
        const data = await api("/api/tags/all");
        if (stale(mine)) return;
        status.textContent = plural(data.tags.length, "tag");
        body.replaceChildren(data.tags.length
          ? el("div", { class: "gallery-tags" }, data.tags.map((entry) =>
            el("a", { class: "gallery-tag", href: `${home()}/tags/${encodeURIComponent(entry.tag)}` }, entry.tag, el("span", {}, number(entry.count)))))
          : el("p", { class: "muted gallery-message" }, "No tags yet. Tag photos from the preview or with Tag… on a selection."));
        return;
      }
      const data = await api(`/api/gallery/tag?tag=${encodeURIComponent(tag)}`);
      if (stale(mine)) return;
      items = data.items;
      status.textContent = plural(items.length, "photo");
      body.replaceChildren(
        el("nav", { class: "gallery-crumbs" }, el("a", { href: `${home()}/tags` }, "Tags"), el("span", { "aria-hidden": "true" }, "›"), el("strong", {}, tag)),
        items.length ? grid(items) : el("p", { class: "muted gallery-message" }, "No photos or videos have this tag."),
      );
    } catch (err) {
      if (!stale(mine)) body.replaceChildren(el("p", { class: "muted gallery-message" }, err.message));
    }
  }

  // ---- Smart search: by words, or by a photo ----

  /// What the smart features can do right now (fetched again on each visit).
  async function loadSmart() {
    try {
      smart = await ctx.api("/api/ml");
    } catch {
      smart = { available: false };
    }
    const searchOn = !!(smart.available && smart.search.enabled && smart.search.ready);
    const facesOn = !!(smart.available && smart.faces.enabled && smart.faces.ready);
    searchBox.hidden = !searchOn;
    tabs.querySelector('[data-tab="people"]').hidden = !facesOn;
  }

  const searchOn = () => !!(smart && smart.available && smart.search.enabled && smart.search.ready);

  searchBox.addEventListener("keydown", (event) => {
    if (event.key !== "Enter") return;
    const query = searchBox.value.trim();
    if (query) location.hash = `${home()}/search/${encodeURIComponent(query)}`;
  });
  // Drop or paste a picture onto the search box (or anywhere in the Gallery) to find photos like it.
  const pictureOf = (transfer) => [...((transfer && transfer.files) || [])].find((file) => file.type.startsWith("image/") || /\.(heic|heif|avif)$/i.test(file.name));
  searchBox.addEventListener("paste", (event) => {
    const picture = pictureOf(event.clipboardData);
    if (!picture) return;
    event.preventDefault();
    findLike(picture);
  });
  root.addEventListener("dragover", (event) => {
    if (searchOn() && [...(event.dataTransfer?.types || [])].includes("Files")) {
      event.preventDefault();
      root.classList.add("is-drop-target");
    }
  });
  root.addEventListener("dragleave", (event) => {
    if (!root.contains(event.relatedTarget)) root.classList.remove("is-drop-target");
  });
  root.addEventListener("drop", (event) => {
    root.classList.remove("is-drop-target");
    const picture = pictureOf(event.dataTransfer);
    if (!picture || !searchOn()) return;
    event.preventDefault();
    findLike(picture);
  });

  function findLike(picture) {
    sample = picture;
    if (location.hash === `${home()}/similar`) show(location.hash);
    else location.hash = `${home()}/similar`;
  }

  async function showSearch(query) {
    const mine = ++generation;
    searchBox.value = query;
    actions.replaceChildren();
    body.replaceChildren(loading("Searching…"));
    try {
      const data = await api(`/api/gallery/search?q=${encodeURIComponent(query)}`);
      if (stale(mine)) return;
      items = data.items;
      status.textContent = items.length ? `${plural(items.length, "photo")}, best matches first` : "";
      body.replaceChildren(
        el("nav", { class: "gallery-crumbs" }, el("a", { href: home() }, "Photos"), el("span", { "aria-hidden": "true" }, "›"), el("strong", {}, `“${query}”`)),
        items.length ? grid(items) : el("p", { class: "muted gallery-message" }, "Nothing matches. Try other words, in English: “red car”, “people at a table”, “snowy mountains”."),
      );
    } catch (err) {
      if (!stale(mine)) body.replaceChildren(el("p", { class: "muted gallery-message" }, err.message));
    }
  }

  async function showSimilar(path) {
    const mine = ++generation;
    actions.replaceChildren();
    body.replaceChildren(loading("Looking for similar photos…"));
    try {
      let data;
      let preview;
      if (path) {
        data = await api(`/api/gallery/similar?path=${encodeURIComponent(path)}`);
        preview = el("img", { src: thumbUrl({ path }), alt: nameOf(path) });
      } else if (sample) {
        const response = await fetch(`/api/gallery/similar${workspace === null ? "" : `?workspace=${workspace}`}`, { method: "POST", body: sample, credentials: "same-origin", headers: { "X-OwnNAS": "1" } });
        data = await response.json().catch(() => ({}));
        if (!response.ok) throw new Error(data.error || "Could not search");
        preview = el("img", { src: URL.createObjectURL(sample), alt: sample.name || "Sample picture" });
      } else {
        body.replaceChildren(el("p", { class: "muted gallery-message" }, "Drop or paste a picture onto the search box to find photos like it."));
        return;
      }
      if (stale(mine)) return;
      items = data.items;
      status.textContent = plural(items.length, "similar photo");
      body.replaceChildren(
        el("div", { class: "gallery-sample" }, el("span", { class: "gallery-sample-picture" }, preview), el("div", {},
          el("strong", {}, "Photos like this one"),
          el("p", { class: "muted" }, path ? path : "From the picture you dropped in. It was not saved."))),
        items.length ? grid(items) : el("p", { class: "muted gallery-message" }, "No photo looks much like this one."),
      );
    } catch (err) {
      if (!stale(mine)) body.replaceChildren(el("p", { class: "muted gallery-message" }, err.message));
    }
  }

  // ---- People ----

  function faceImage(faceId, name) {
    return faceId
      ? el("img", { src: `/api/faces/crop?id=${faceId}`, alt: name || "", loading: "lazy" })
      : el("span", { class: "gallery-person-empty", "aria-hidden": "true" }, "?");
  }

  async function showPeople(hiddenOnes) {
    const mine = ++generation;
    actions.replaceChildren();
    body.replaceChildren(loading("Loading people…"));
    try {
      const data = await api(`/api/people${hiddenOnes ? "?hidden=1" : ""}`);
      if (stale(mine)) return;
      people = data.people;
      items = [];
      status.textContent = plural(people.length, hiddenOnes ? "hidden person" : "person", hiddenOnes ? "hidden people" : "people");
      if (!hiddenOnes && data.hiddenCount) actions.append(el("a", { class: "button", href: `${home()}/people/hidden` }, `Hidden · ${number(data.hiddenCount)}`));
      const scanning = smart && smart.scanned < smart.images;
      body.replaceChildren(...[
        hiddenOnes ? el("nav", { class: "gallery-crumbs" }, el("a", { href: `${home()}/people` }, "People"), el("span", { "aria-hidden": "true" }, "›"), el("strong", {}, "Hidden")) : null,
        people.length
          ? el("div", { class: "gallery-people" }, people.map((person) =>
            el("a", { class: "gallery-person", href: `${home()}/people/${person.id}`, "data-person": String(person.id) },
              el("span", { class: "gallery-person-face" }, faceImage(person.coverFace, person.name)),
              el("strong", { class: person.name ? null : "muted" }, person.name || "Add a name"),
              el("span", { class: "muted" }, plural(person.photos, "photo")))))
          : el("p", { class: "muted gallery-message" }, hiddenOnes ? "Nobody is hidden."
            : scanning ? `Looking for faces… ${number(smart.scanned)} of ${number(smart.images)} photos so far. People show up here once someone is in two photos.`
              : "No people yet. Someone shows up here once they are in two photos."),
      ].filter(Boolean));
    } catch (err) {
      if (!stale(mine)) body.replaceChildren(el("p", { class: "muted gallery-message" }, err.message));
    }
  }

  async function showPerson(id) {
    const mine = ++generation;
    body.replaceChildren(loading("Loading…"));
    try {
      const data = await api(`/api/people/photos?id=${id}`);
      if (stale(mine)) return;
      currentPerson = data.person;
      items = data.items;
      const write = ctx.canWrite();
      status.textContent = plural(items.length, "photo");
      actions.replaceChildren(...[
        write && el("button", { type: "button", onclick: () => renamePerson(currentPerson) }, currentPerson.name ? "Rename" : "Add a name"),
        write && el("button", { type: "button", onclick: () => mergePerson(currentPerson) }, "Same person as…"),
        write && el("button", { type: "button", onclick: () => hidePerson(currentPerson, !currentPerson.hidden) }, currentPerson.hidden ? "Show in People" : "Hide"),
      ].filter(Boolean));
      body.replaceChildren(
        el("nav", { class: "gallery-crumbs" }, el("a", { href: `${home()}/people` }, "People"), el("span", { "aria-hidden": "true" }, "›"), el("strong", {}, currentPerson.name || "Unnamed person")),
        items.length ? grid(items) : el("p", { class: "muted gallery-message" }, "No photos left for this person."),
      );
    } catch (err) {
      if (!stale(mine)) body.replaceChildren(el("p", { class: "muted gallery-message" }, err.message));
    }
  }

  async function renamePerson(person) {
    const name = await ctx.askText(person.name ? "Rename" : "Who is this?", "Name", person.name || "", "Save");
    if (name === null) return;
    try {
      await api("/api/people", { method: "POST", json: { id: person.id, name } });
      show(location.hash);
    } catch (err) {
      ctx.toast(err.message, true);
    }
  }

  async function hidePerson(person, hidden) {
    try {
      await api("/api/people", { method: "POST", json: { id: person.id, hidden } });
      ctx.toast(hidden ? `${person.name || "This person"} is hidden from People` : `${person.name || "This person"} is back in People`);
      if (route.tab === "person") location.hash = hidden ? `${home()}/people` : `${home()}/people/${person.id}`;
      else show(location.hash);
    } catch (err) {
      ctx.toast(err.message, true);
    }
  }

  async function mergePerson(person) {
    const into = await choosePerson(`${person.name || "This person"} is the same as…`, person.id);
    if (!into) return;
    try {
      await api("/api/people", { method: "POST", json: { id: person.id, into } });
      ctx.toast("Put together");
      location.hash = `${home()}/people/${into}`;
    } catch (err) {
      ctx.toast(err.message, true);
    }
  }

  /// "This is not them": the faces move out to a person of their own (or to `to`).
  async function moveFaces(faceIds, to) {
    try {
      await api("/api/faces/move", { method: "POST", json: { faces: faceIds, to } });
      ctx.toast(to ? "Moved" : `Taken out of ${currentPerson && currentPerson.name ? currentPerson.name : "this person"}`);
      selected = new Set();
      show(location.hash);
    } catch (err) {
      ctx.toast(err.message, true);
    }
  }

  /// Resolves with the id of the person chosen, or null.
  function choosePerson(title, exclude) {
    return new Promise(async (resolve) => {
      let list = [];
      try {
        list = (await api("/api/people")).people.filter((person) => person.id !== exclude);
      } catch (err) {
        ctx.toast(err.message, true);
        resolve(null);
        return;
      }
      let result = null;
      const filter = el("input", { type: "search", placeholder: "Find someone", "aria-label": "Find someone" });
      const grid_ = el("div", { class: "person-picker-list" });
      const dialog = el("dialog", { class: "person-picker" }, el("h3", {}, title), filter, grid_,
        el("div", { class: "dialog-actions" }, el("span", { class: "spacer" }), el("button", { type: "button", onclick: () => dialog.close() }, "Cancel")));
      const render = () => {
        const query = filter.value.trim().toLowerCase();
        const shown = list.filter((person) => !query || (person.name || "").toLowerCase().includes(query));
        grid_.replaceChildren(...(shown.length ? shown.map((person) => el("button", {
          type: "button",
          class: "person-picker-row",
          onclick: () => { result = person.id; dialog.close(); },
        }, el("span", { class: "gallery-person-face" }, faceImage(person.coverFace, person.name)), el("span", {}, person.name || `Unnamed (${plural(person.photos, "photo")})`))) : [el("p", { class: "muted" }, "Nobody else yet.")]));
      };
      filter.addEventListener("input", render);
      dialog.addEventListener("close", () => {
        dialog.remove();
        resolve(result);
      });
      document.body.append(dialog);
      render();
      dialog.showModal();
    });
  }

  // ---- Routing ----

  // ---- On this day: photos taken on today's date in earlier years ----

  /// Today as the viewer sees it.
  function today() {
    const now = new Date();
    return { year: now.getFullYear(), month: now.getMonth() + 1, day: now.getDate() };
  }

  async function memories() {
    const { year, month, day } = today();
    return api(`/api/gallery/memories?month=${month}&day=${day}&year=${year}`);
  }

  /// A strip of years above the timeline, when there are any.
  async function showMemories(mine) {
    let data;
    try {
      data = await memories();
    } catch {
      return;
    }
    if (stale(mine) || !data.years.length) return;
    const { year: now } = today();
    const cards = data.years.map((entry) => {
      const ago = now - entry.year;
      const cover = entry.items[0];
      return el("a", { class: "gallery-memory", href: `${home()}/memories/${entry.year}`, title: `Photos from this day in ${entry.year}` },
        el("img", { src: thumbUrl(cover), alt: "", loading: "lazy", draggable: "false" }),
        el("span", { class: "gallery-memory-label" }, el("strong", {}, ago === 1 ? "1 year ago" : `${ago} years ago`), el("span", {}, `${entry.year} · ${plural(entry.count, "photo")}`)));
    });
    body.prepend(el("section", { class: "gallery-memories", "aria-label": "On this day" }, el("h2", { class: "gallery-month" }, "On this day"), el("div", { class: "gallery-memory-row" }, cards)));
  }

  async function showMemoryYear(year) {
    const mine = ++generation;
    actions.replaceChildren();
    body.replaceChildren(loading("Loading…"));
    try {
      const data = await memories();
      if (stale(mine)) return;
      const entry = data.years.find((found) => found.year === year);
      items = entry ? entry.items : [];
      const { year: now } = today();
      const label = new Intl.DateTimeFormat(undefined, { day: "numeric", month: "long", year: "numeric" }).format(new Date(year, new Date().getMonth(), new Date().getDate()));
      status.textContent = entry && entry.count > items.length ? `${number(items.length)} of ${plural(entry.count, "photo")}` : plural(items.length, "photo");
      body.replaceChildren(
        el("nav", { class: "gallery-crumbs" }, el("a", { href: home() }, "Photos"), el("span", { "aria-hidden": "true" }, "›"), el("strong", {}, `On this day, ${now - year === 1 ? "1 year" : `${now - year} years`} ago (${label})`)),
        items.length ? grid(items) : el("p", { class: "muted gallery-message" }, "No photos from this day in that year."),
      );
    } catch (err) {
      if (!stale(mine)) body.replaceChildren(el("p", { class: "muted gallery-message" }, err.message));
    }
  }

  // ---- Places: photos with a location, on a map ----

  async function showPlaces() {
    const mine = ++generation;
    actions.replaceChildren();
    body.replaceChildren(loading("Loading the map…"));
    let viewers;
    let data;
    try {
      [viewers, data] = await Promise.all([import("/assets/viewers.js"), api("/api/gallery/places?only=extent")]);
    } catch (err) {
      if (!stale(mine)) body.replaceChildren(el("p", { class: "muted gallery-message" }, err.message));
      return;
    }
    if (stale(mine)) return;
    if (!data.extent) {
      status.textContent = "";
      body.replaceChildren(el("p", { class: "muted gallery-message" }, "No photos with a location yet. Photos and videos taken with location on (most phones do) show up here on a map."));
      return;
    }
    // The places shown, and the zoom and box they were fetched for. Far out, the whole world
    // is a handful of places; close up there can be one per photo, so only those near the
    // screen are fetched.
    let places = [];
    let fetched = null;
    let fetching = "";
    const markers = new Map(); // a marker per place, kept while the map moves
    const here = el("p", { class: "muted gallery-places-count" });
    const list = el("div", { class: "gallery-places-list" });
    const lonIn = (lon, west, east) => west <= east ? lon >= west && lon <= east : lon >= west || lon <= east;
    const wrapLon = (lon) => ((lon + 540) % 360) - 180;
    function covers(box, view) {
      if (!box) return true;
      return view.north <= box.north && view.south >= box.south && lonIn(view.west, box.west, box.east) && lonIn(view.east, box.west, box.east);
    }
    // The view and as much again on every side, so moving a little needs nothing new.
    function around(view) {
      const lonSpan = view.east >= view.west ? view.east - view.west : view.east + 360 - view.west;
      const latSpan = view.north - view.south;
      if (view.zoom <= 6 || lonSpan * 3 >= 360) return null;
      return { west: wrapLon(view.west - lonSpan), east: wrapLon(view.east + lonSpan), south: Math.max(-85, view.south - latSpan), north: Math.min(85, view.north + latSpan) };
    }
    async function placesFor(view) {
      if (fetched && fetched.zoom === view.zoom && covers(fetched.box, view)) return;
      const box = around(view);
      const query = `zoom=${view.zoom}${box ? `&west=${box.west}&south=${box.south}&east=${box.east}&north=${box.north}` : ""}`;
      if (query === fetching) return;
      fetching = query;
      let found;
      try {
        found = (await api(`/api/gallery/places?${query}`)).places;
      } catch {
        if (fetching === query) fetching = "";
        return;
      }
      if (stale(mine) || fetching !== query) return;
      fetching = "";
      fetched = { zoom: view.zoom, box };
      places = found;
      // Markers of places that changed go; the rest are reused.
      const keep = new Set(places.map(markerKey));
      for (const key of markers.keys()) if (!keep.has(key)) markers.delete(key);
      map.redraw();
    }
    const markerKey = (place) => `${place.lat},${place.lon},${place.count},${place.newest.path}`;
    function marker(place) {
      const key = markerKey(place);
      let node = markers.get(key);
      if (node) return node;
      node = el("button", { type: "button", class: "map-marker", title: place.count === 1 ? nameOf(place.newest.path) : `${plural(place.count, "photo")} here` },
        el("img", { src: thumbUrl(place.newest), alt: "", draggable: "false" }),
        place.count > 1 ? el("span", { class: "map-marker-count" }, number(place.count)) : null);
      node.addEventListener("click", () => {
        if (place.count > 1 && map.zoom < 16) map.show(place.lat, place.lon, map.zoom + 2);
        else ctx.openPreview(place.newest, [place.newest]);
      });
      markers.set(key, node);
      return node;
    }
    const map = viewers.createMap({
      maxZoom: 18,
      paint({ layer, at, width, height }) {
        // Until this zoom's places come, the last zoom's show (grouped as they were).
        // The biggest groups last, so they show on top of smaller ones nearby.
        for (let index = places.length - 1; index >= 0; index -= 1) {
          const place = places[index];
          const [x, y] = at(place.lat, place.lon);
          if (x < -40 || y < -40 || x > width + 40 || y > height + 40) continue;
          const node = marker(place);
          node.style.transform = `translate(${Math.round(x)}px, ${Math.round(y)}px)`;
          layer.append(node);
        }
      },
      async moved(view) {
        if (stale(mine)) return;
        placesFor(view);
        listHere(view);
      },
    });
    placesMap = map;
    let listed = "";
    async function listHere(view) {
      const query = `west=${view.west}&south=${view.south}&east=${view.east}&north=${view.north}`;
      if (query === listed) return;
      listed = query;
      try {
        const found = await api(`/api/gallery/places/items?${query}&limit=300`);
        if (stale(mine) || listed !== query) return;
        items = found.items;
        here.textContent = found.total ? `${plural(found.total, "photo")} on this part of the map${found.total > items.length ? ` (the newest ${number(items.length)} below)` : ""}` : "No photos on this part of the map.";
        status.textContent = plural(data.extent.count, "photo") + " with a location";
        list.replaceChildren(items.length ? grid(items) : "");
      } catch {}
    }
    body.replaceChildren(el("div", { class: "gallery-places" }, map.element, here, list));
    const e = data.extent;
    map.fit({ north: e.north, south: e.south, west: e.west, east: e.east });
  }

  // ---- Workspaces: each shows the photos in some folders, with its own albums ----

  async function loadWorkspaces() {
    try {
      const data = await ctx.api("/api/workspaces");
      workspaces = data.workspaces;
      unsortedCount = data.unsorted || 0;
    } catch {
      workspaces = [];
      unsortedCount = 0;
    }
    ctx.workspacesChanged?.(workspaces.length);
  }

  function storedWorkspace() {
    try {
      const stored = localStorage.getItem(WORKSPACE_KEY);
      return stored ? Number(stored) : null;
    } catch {
      return null;
    }
  }

  /// Shows a workspace from now on, and remembers it for the next visit.
  function setWorkspace(id) {
    workspace = id;
    try {
      if (id === null) localStorage.removeItem(WORKSPACE_KEY);
      else localStorage.setItem(WORKSPACE_KEY, String(id));
    } catch {
      // Not remembered: the Gallery opens on All photos next time.
    }
  }

  /// Whether a path is in a workspace's folders (photos picked into it are not known here).
  function inWorkspace(id, path) {
    const space = workspaces.find((entry) => entry.id === id);
    return !!space && space.folders.some((folder) => path === folder || path.startsWith(`${folder}/`));
  }

  /// Of these photos, the ones picked into the workspace shown (outside its folders), which
  /// can be taken out of it. (An album shows its photos whatever their workspace.)
  function pickedHere(items) {
    if (workspace === null || workspace === UNSORTED || current) return [];
    return items.filter((item) => !inWorkspace(workspace, item.path)).map((item) => item.path);
  }

  async function removeFromWorkspace(paths) {
    const name = workspaceName(workspace);
    try {
      const data = await ctx.api("/api/workspaces/items", { method: "POST", json: { workspaceIds: [workspace], paths, action: "remove" } });
      ctx.toast(`Took ${plural(data.changed, "photo")} out of “${name}”. They stay in the library.`);
      afterWorkspaceChange(data);
    } catch (err) {
      ctx.toast(err.message, true);
    }
  }

  function afterWorkspaceChange(data) {
    workspaces = data.workspaces;
    clearSelection();
    // What the Gallery shows may have changed under it; the files have not.
    loadWorkspaces().then(() => {
      if (!root.hidden && workspace !== null) show(location.hash);
      else paintWorkspace();
    });
  }

  /// A dialog to show everything in some folders in workspaces, now and later (photos added to
  /// the folders afterwards too), or to stop. The same as each workspace's folders setting.
  async function showFoldersInWorkspaces(folders) {
    if (!folders.length) return;
    await loadWorkspaces();
    if (!workspaces.length) {
      ctx.toast(ctx.isAdmin() ? "No workspaces yet: create one in the Gallery's workspace menu" : "No workspaces yet", true);
      return;
    }
    let standing;
    try {
      standing = await ctx.api("/api/workspaces/folder-membership", { method: "POST", json: { folders } });
    } catch (err) {
      ctx.toast(err.message, true);
      return;
    }
    const total = folders.length;
    const rows = workspaces.map((space) => {
      const where = standing.workspaces.find((entry) => entry.id === space.id) || { direct: 0, through: 0, via: null, inner: 0 };
      const inside = where.direct + where.through;
      const box = el("input", { type: "checkbox" });
      box.checked = inside === total;
      box.indeterminate = (inside > 0 && inside < total) || (inside === 0 && where.inner > 0);
      // In through a folder above: it can only go by taking that folder out.
      box.disabled = where.through === total;
      const note = where.through === total ? `Through “${where.via}”`
        : where.through > 0 ? `${number(where.through)} through “${where.via}”`
        : inside && inside < total ? `${number(inside)} of ${number(total)}`
        : !inside && where.inner ? "Some folders inside it"
        : "";
      return { space, where, box, start: { checked: box.checked, indeterminate: box.indeterminate }, node: el("label", { class: "workspace-pick" },
        box,
        el("span", { class: "workspace-pick-name" }, space.name),
        note ? el("span", { class: "muted workspace-pick-note" }, note) : null) };
    });
    const save = el("button", { type: "button", class: "primary" }, "Save");
    const dialog = el("dialog", { class: "workspace-editor workspace-picker" },
      el("h3", {}, total === 1 ? `Show everything in ${nameOf(folders[0])} in…` : `Show everything in ${plural(total, "folder")} in…`),
      el("p", { class: "muted" }, "Each workspace you tick shows every photo and video in it, including ones added later and in folders inside it. Nothing is moved or copied."),
      el("div", { class: "workspace-picks" }, ...rows.map((row) => row.node)),
      el("div", { class: "dialog-actions" }, el("span", { class: "spacer" }), el("button", { type: "button", onclick: () => dialog.close() }, "Cancel"), save));
    dialog.addEventListener("close", () => dialog.remove());
    save.addEventListener("click", async () => {
      const changed = (row) => row.box.checked !== row.start.checked || row.box.indeterminate !== row.start.indeterminate;
      const add = rows.filter((row) => changed(row) && row.box.checked && !row.box.indeterminate).map((row) => row.space.id);
      const remove = rows.filter((row) => changed(row) && !row.box.checked && !row.box.indeterminate && row.where.direct).map((row) => row.space.id);
      save.disabled = true;
      try {
        let data = null;
        if (add.length) data = await ctx.api("/api/workspaces/folders", { method: "POST", json: { workspaceIds: add, folders } });
        if (remove.length) data = await ctx.api("/api/workspaces/folders", { method: "POST", json: { workspaceIds: remove, folders, action: "remove" } });
        dialog.close();
        if (!data) return;
        const names = (ids) => ids.map((id) => `“${workspaceName(id)}”`).join(", ");
        ctx.toast([
          add.length && `Everything in ${total === 1 ? "it" : "them"} shows in ${names(add)}`,
          remove.length && `No longer shown in ${names(remove)}`,
        ].filter(Boolean).join(". "));
        afterWorkspaceChange(data);
      } catch (err) {
        ctx.toast(err.message, true);
      } finally {
        save.disabled = false;
      }
    });
    document.body.append(dialog);
    dialog.showModal();
    rows.find((row) => !row.box.disabled)?.box.focus();
  }

  /// A dialog to show photos in workspaces (one or more), or take them out, without moving them.
  async function showInWorkspaces(paths) {
    if (!paths.length) return;
    await loadWorkspaces();
    if (!workspaces.length) {
      ctx.toast(ctx.isAdmin() ? "No workspaces yet: create one in the Gallery's workspace menu" : "No workspaces yet", true);
      return;
    }
    let standing;
    try {
      standing = await ctx.api("/api/workspaces/membership", { method: "POST", json: { paths } });
    } catch (err) {
      ctx.toast(err.message, true);
      return;
    }
    const total = paths.length;
    const rows = workspaces.map((space) => {
      const where = standing.workspaces.find((entry) => entry.id === space.id) || { inside: 0, picked: 0 };
      const byFolder = where.inside - where.picked;
      const box = el("input", { type: "checkbox" });
      box.checked = where.inside === total;
      box.indeterminate = where.inside > 0 && where.inside < total;
      // In through its folders: nothing to pick, and it can't be taken out here.
      box.disabled = byFolder === total;
      const note = byFolder === total ? (total === 1 ? "In its folders" : "All in its folders")
        : byFolder > 0 ? `${number(byFolder)} in its folders`
        : where.inside && where.inside < total ? `${number(where.inside)} of ${number(total)} in it`
        : "";
      return { space, where, box, start: { checked: box.checked, indeterminate: box.indeterminate }, node: el("label", { class: "workspace-pick" },
        box,
        el("span", { class: "workspace-pick-name" }, space.name),
        note ? el("span", { class: "muted workspace-pick-note" }, note) : null) };
    });
    const save = el("button", { type: "button", class: "primary" }, "Save");
    const dialog = el("dialog", { class: "workspace-editor workspace-picker" },
      el("h3", {}, total === 1 ? `Show ${nameOf(paths[0])} in…` : `Show ${plural(total, "photo")} in…`),
      el("p", { class: "muted" }, "Each workspace you tick shows them, wherever they are stored. Nothing is moved or copied."),
      el("div", { class: "workspace-picks" }, ...rows.map((row) => row.node)),
      el("div", { class: "dialog-actions" }, el("span", { class: "spacer" }), el("button", { type: "button", onclick: () => dialog.close() }, "Cancel"), save));
    dialog.addEventListener("close", () => dialog.remove());
    save.addEventListener("click", async () => {
      // Ticked: pick them in (those already there stay). Cleared: take out the ones picked in.
      const changed = (row) => row.box.checked !== row.start.checked || row.box.indeterminate !== row.start.indeterminate;
      const add = rows.filter((row) => changed(row) && row.box.checked && !row.box.indeterminate).map((row) => row.space.id);
      const remove = rows.filter((row) => changed(row) && !row.box.checked && !row.box.indeterminate && row.where.picked).map((row) => row.space.id);
      save.disabled = true;
      try {
        let added = 0;
        let removed = 0;
        let data = null;
        if (add.length) {
          data = await ctx.api("/api/workspaces/items", { method: "POST", json: { workspaceIds: add, paths } });
          added = data.changed;
        }
        if (remove.length) {
          data = await ctx.api("/api/workspaces/items", { method: "POST", json: { workspaceIds: remove, paths, action: "remove" } });
          removed = data.changed;
        }
        dialog.close();
        if (!data) return;
        const names = (ids) => ids.map((id) => `“${workspaceName(id)}”`).join(", ");
        ctx.toast([
          add.length && `Showing them in ${names(add)}${added ? "" : " (they were there already)"}`,
          remove.length && `Took ${plural(removed, "photo")} out of ${names(remove)}`,
        ].filter(Boolean).join(". "));
        afterWorkspaceChange(data);
      } catch (err) {
        ctx.toast(err.message, true);
      } finally {
        save.disabled = false;
      }
    });
    document.body.append(dialog);
    dialog.showModal();
    rows.find((row) => !row.box.disabled)?.box.focus();
  }

  /// The switcher's label, and the tabs' links in the workspace shown.
  function paintWorkspace() {
    const space = workspaces.find((entry) => entry.id === workspace);
    switcher.hidden = !workspaces.length && !ctx.isAdmin();
    switcher.textContent = space ? space.name : workspace === UNSORTED ? UNSORTED_NAME : "All photos";
    switcher.classList.toggle("is-all", !space && workspace !== UNSORTED);
    for (const link of tabs.children) link.setAttribute("href", `${home()}${link.dataset.tab === "photos" ? "" : `/${link.dataset.tab}`}`);
  }

  function workspaceMenu(x, y) {
    const admin = ctx.isAdmin();
    const space = workspaces.find((entry) => entry.id === workspace);
    const go = (id) => {
      const tab = ["albums", "people", "places", "tags"].includes(route.tab) ? `/${route.tab}` : route.tab === "person" ? "/people" : "";
      location.hash = `#gallery/${id === null ? "all" : id === UNSORTED ? "none" : `w${id}`}${tab}`;
    };
    openMenu(x, y, "Workspace", [
      { label: "All photos", icon: workspace === null ? "check" : "workspace", run: () => go(null) },
      ...workspaces.map((entry) => ({ label: `${entry.name} · ${number(entry.photos)}`, icon: entry.id === workspace ? "check" : "workspace", run: () => go(entry.id) })),
      workspaces.length && { label: `${UNSORTED_NAME} · ${number(unsortedCount)}`, icon: workspace === UNSORTED ? "check" : "hide", run: () => go(UNSORTED) },
      admin && "-",
      admin && { label: "New workspace…", icon: "newWorkspace", run: () => editWorkspace(null) },
      admin && space && { label: `Edit “${space.name}”…`, icon: "rename", run: () => editWorkspace(space) },
      admin && space && { label: `Delete “${space.name}”…`, icon: "delete", danger: true, run: () => deleteWorkspace(space) },
    ], { keepOrder: true });
  }

  /// A dialog to name a workspace and choose its folders (a new one for `space` null).
  function editWorkspace(space) {
    let folders = space ? [...space.folders] : [];
    const name = el("input", { type: "text", maxlength: "60", placeholder: "Family, Work, Customer 1…", "aria-label": "Workspace name" });
    name.value = space ? space.name : "";
    const list = el("div", { class: "workspace-folders", "aria-label": "Folders" });
    const add = el("button", { type: "button" }, "Add folder…");
    const save = el("button", { type: "button", class: "primary" }, space ? "Save" : "Create");
    const dialog = el("dialog", { class: "workspace-editor" },
      el("h3", {}, space ? `Edit “${space.name}”` : "New workspace"),
      el("label", {}, el("span", {}, "Name"), name),
      el("div", {}, el("span", { class: "workspace-label" }, "Folders"),
        el("p", { class: "muted" }, "The workspace shows every photo and video in these folders and the folders inside them. To show only some photos of a folder, leave it out and pick them instead: select them in the Gallery and choose Show in workspace. Nothing is moved or copied."),
        space && space.picked ? el("p", { class: "muted" }, `Also ${plural(space.picked, "photo")} picked into it one by one.`) : null),
      list,
      el("div", { class: "dialog-actions" }, add, el("span", { class: "spacer" }), el("button", { type: "button", onclick: () => dialog.close() }, "Cancel"), save));

    function render() {
      list.replaceChildren(...folders.map((folder) => el("div", { class: "workspace-folder" },
        el("span", { title: folder }, folder),
        el("button", { type: "button", class: "workspace-folder-remove", "aria-label": `Remove “${folder}”`, title: "Remove", onclick: () => { folders = folders.filter((entry) => entry !== folder); render(); } }, "×"))));
      if (!folders.length) list.append(el("p", { class: "muted" }, "No folders. Add folders whose photos all belong here, or leave it empty and pick photos one by one."));
    }

    add.addEventListener("click", async () => {
      dialog.close("picking");
      // Next to the folder added last: workspaces often gather folders that sit side by side.
      const last = folders[folders.length - 1] || "";
      const folder = await ctx.pickFolder({ title: "Add a folder to the workspace", ok: "Add folder", start: last.includes("/") ? last.slice(0, last.lastIndexOf("/")) : "" });
      dialog.showModal();
      if (folder === null) return;
      if (!folder) {
        ctx.toast("Choose a folder inside the library: All photos already shows everything", true);
        return;
      }
      if (!folders.includes(folder)) folders.push(folder);
      render();
    });
    save.addEventListener("click", async () => {
      save.disabled = true;
      try {
        const json = { name: name.value.trim(), folders };
        const data = space
          ? await ctx.api("/api/workspaces", { method: "PATCH", json: { id: space.id, ...json } })
          : await ctx.api("/api/workspaces", { method: "POST", json });
        dialog.close();
        await loadWorkspaces();
        ctx.toast(space ? `Saved “${data.workspace.name}”` : `Created “${data.workspace.name}”`);
        if (location.hash.startsWith(`#gallery/w${data.workspace.id}`)) show(location.hash);
        else location.hash = `#gallery/w${data.workspace.id}`;
      } catch (err) {
        ctx.toast(err.message, true);
      } finally {
        save.disabled = false;
      }
    });
    // Closing while a folder is picked keeps the dialog for when the picker is done.
    dialog.addEventListener("close", () => {
      if (dialog.returnValue !== "picking") dialog.remove();
      dialog.returnValue = "";
    });
    document.body.append(dialog);
    render();
    dialog.showModal();
    name.focus();
  }

  async function deleteWorkspace(space) {
    if (!(await ctx.askConfirm(`Delete the workspace “${space.name}”? Its albums stay, under All photos. No photo or folder is touched.`, "Delete workspace"))) return;
    try {
      await ctx.api(`/api/workspaces?id=${space.id}`, { method: "DELETE" });
      ctx.toast(`Deleted the workspace “${space.name}”`);
      await loadWorkspaces();
      location.hash = "#gallery/all";
    } catch (err) {
      ctx.toast(err.message, true);
    }
  }

  /// The route an address names, with its workspace: a number, null for All photos, or
  /// undefined when the address leaves it out (links from the files).
  function parse(hash) {
    let parts = hash.replace(/^#?gallery\/?/, "").split("/").filter(Boolean).map(decodeURIComponent);
    let scope;
    if (parts[0] === "all") scope = null;
    else if (parts[0] === "none") scope = UNSORTED;
    else if (/^w\d+$/.test(parts[0] || "")) scope = Number(parts[0].slice(1));
    if (scope !== undefined) parts = parts.slice(1);
    return { ...parseRoute(parts), scope };
  }

  function parseRoute(parts) {
    if (parts[0] === "albums") return { tab: "albums", id: parts[1] ? Number(parts[1]) : null };
    if (parts[0] === "tags") return { tab: "tags", tag: parts[1] || "" };
    if (parts[0] === "hidden") return { tab: "hidden" };
    if (parts[0] === "low-quality") return { tab: "lowQuality" };
    if (parts[0] === "places") return { tab: "places" };
    if (parts[0] === "memories" && parts[1]) return { tab: "memories", year: Number(parts[1]) };
    if (parts[0] === "search") return { tab: "search", query: parts.slice(1).join("/") };
    if (parts[0] === "similar") return { tab: "similar", path: parts.slice(1).join("/") };
    if (parts[0] === "people" && parts[1] === "hidden") return { tab: "people", hidden: true };
    if (parts[0] === "people" && parts[1]) return { tab: "person", id: Number(parts[1]) };
    if (parts[0] === "people") return { tab: "people" };
    return { tab: "photos" };
  }

  function show(hash) {
    root.hidden = false;
    if (!workspacesLoaded) workspacesLoaded = loadWorkspaces();
    if (workspacesLoaded !== true) {
      const mine = ++generation;
      workspacesLoaded.then(() => {
        workspacesLoaded = true;
        if (!stale(mine)) show(location.hash);
      });
      return;
    }
    const before = `${route.tab}/${route.id ?? ""}/${route.tag ?? ""}/${route.query ?? ""}/${route.year ?? ""}`;
    route = parse(hash);
    // The filter stays while the same page is shown again (after a change), not on another.
    if (`${route.tab}/${route.id ?? ""}/${route.tag ?? ""}/${route.query ?? ""}/${route.year ?? ""}` !== before || !canFilter()) closeFilter({ reload: false });
    filterButton.hidden = !canFilter() || !filterBar.hidden;
    let scope = route.scope;
    if (scope === undefined) {
      scope = storedWorkspace();
      // "Find similar photos" from the files: look in the workspace shown if the photo is in it
      // (in its folders, picked into it, or in no workspace for Not in any workspace), else in
      // every photo. Only the server knows the picked ones.
      if (route.tab === "similar" && route.path && scope !== null && !inWorkspace(scope, route.path)) {
        const mine = ++generation;
        const stored = scope;
        ctx.api("/api/workspaces/membership", { method: "POST", json: { paths: [route.path] } })
          .then((standing) => {
            const inside = standing.workspaces.filter((entry) => entry.inside > 0).map((entry) => entry.id);
            return stored === UNSORTED ? !inside.length : inside.includes(stored);
          })
          .catch(() => false)
          .then((keep) => {
            if (stale(mine)) return;
            const where = !keep ? "all" : stored === UNSORTED ? "none" : `w${stored}`;
            history.replaceState(null, "", `#gallery/${where}/${hash.replace(/^#?gallery\/?/, "")}`);
            show(location.hash);
          });
        return;
      }
    }
    if (scope === UNSORTED ? !workspaces.length : scope !== null && !workspaces.some((entry) => entry.id === scope)) scope = null;
    setWorkspace(scope);
    const canonical = `${home()}${hash.replace(/^#?gallery(\/(all|none|w\d+))?/, "")}`;
    if (location.hash !== canonical) history.replaceState(null, "", canonical);
    paintWorkspace();
    current = null;
    placesMap?.destroy();
    placesMap = null;
    selected = new Set();
    anchor = "";
    focusPath = "";
    byPath = new Map();
    months = [];
    closeMenu();
    root.classList.remove("is-selecting");
    selectionBar.hidden = true;
    monthObserver?.disconnect();
    clearTimeout(statusTimer);
    status.textContent = "";
    scrubber.hidden = true;
    applySize(Number(size.value));
    const tab = { hidden: "photos", lowQuality: "photos", search: "photos", similar: "photos", memories: "photos", person: "people" }[route.tab] || route.tab;
    if (route.tab !== "search") searchBox.value = "";
    for (const link of tabs.children) link.setAttribute("aria-current", link.dataset.tab === tab ? "page" : "false");
    scroller.scrollTop = 0;
    if (route.tab === "albums") showAlbums(route.id);
    else if (route.tab === "tags") showTags(route.tag);
    else if (route.tab === "hidden") showHidden();
    else if (route.tab === "lowQuality") showLowQuality();
    else if (route.tab === "search") showSearch(route.query);
    else if (route.tab === "similar") showSimilar(route.path);
    else if (route.tab === "people") showPeople(!!route.hidden);
    else if (route.tab === "person") showPerson(route.id);
    else if (route.tab === "places") showPlaces();
    else if (route.tab === "memories") showMemoryYear(route.year);
    else showPhotos();
    loadSmart();
  }

  function hide() {
    closeMenu();
    // Workspaces may have changed meanwhile (in another window): read them again next time.
    workspacesLoaded = null;
    placesMap?.destroy();
    placesMap = null;
    root.hidden = true;
    generation++;
    monthObserver?.disconnect();
    clearTimeout(statusTimer);
  }

  /// Keys for the gallery (app.js passes them on while it shows): arrows move and select (Shift
  /// extends), Enter opens, Esc clears the selection and ⌘A selects everything shown. Returns
  /// whether the key was used.
  function handleKey(event) {
    const plain = !event.metaKey && !event.ctrlKey && !event.altKey;
    if (plain && !event.shiftKey && selected.size && event.key.length === 1) {
      const action = selectionShortcuts()[event.key.toLowerCase()];
      if (action) {
        event.preventDefault();
        action();
        return true;
      }
    }
    if (plain && event.key.length === 1 && event.key !== " " && !event.isComposing && !selected.size && openFilter(filterInput.value + event.key)) {
      event.preventDefault();
      return true;
    }
    if (event.key === "Escape" && !selected.size && filterInput.value) {
      event.preventDefault();
      closeFilter();
      return true;
    }
    if (plain && ["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"].includes(event.key) && body.querySelector(".gallery-tile")) {
      event.preventDefault();
      moveFocus(event.key, event.shiftKey);
      return true;
    }
    if (plain && !event.shiftKey && event.key === "Enter") {
      const item = byPath.get(focusPath) || (selected.size === 1 ? byPath.get([...selected][0]) : null);
      if (!item || item.missing) return false;
      event.preventDefault();
      ctx.openPreview(item, ordered().filter((entry) => !entry.missing));
      return true;
    }
    if (event.key === "Escape" && selected.size) {
      event.preventDefault();
      clearSelection();
      return true;
    }
    if ((event.metaKey || event.ctrlKey) && !event.shiftKey && event.key.toLowerCase() === "a" && ordered().length) {
      event.preventDefault();
      selected = new Set(ordered().map((item) => item.path));
      paintSelection();
      return true;
    }
    return false;
  }

  return {
    show,
    hide,
    pickAlbum,
    showInWorkspaces,
    showFoldersInWorkspaces,
    handleKey,
    uploadPhotos,
    /// Photos marked (or unmarked) as low quality in the viewer.
    lowQualityChanged: (paths, on) => lowQualityChanged(paths, on, paths.length),
    /// The album the page shows, so changes elsewhere can refresh it.
    refresh() {
      if (!root.hidden) show(location.hash);
    },
  };
}
