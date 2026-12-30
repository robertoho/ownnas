// Macs show ⌘, ⌥ and ⇧ in shortcuts; Windows and Linux say Ctrl, Alt and Shift.
const IS_MAC = /mac|iphone|ipad/i.test(navigator.userAgentData?.platform || navigator.platform || navigator.userAgent);
document.documentElement.dataset.platform = IS_MAC ? "mac" : "other";

// The page's security policy blocks style="…" in markup, so colors and widths that come from
// data are written as data-css="…" and applied here, through the CSSOM (which it allows).
function applyDataCss(node) {
  if (node.nodeType !== 1) return;
  const found = node.hasAttribute("data-css") ? [node] : [];
  if (node.firstElementChild) found.push(...node.querySelectorAll("[data-css]"));
  for (const target of found) {
    target.style.cssText = target.getAttribute("data-css");
    target.removeAttribute("data-css");
  }
}
new MutationObserver((records) => {
  for (const record of records) {
    if (record.type === "attributes") applyDataCss(record.target);
    else for (const added of record.addedNodes) applyDataCss(added);
  }
}).observe(document.documentElement, { childList: true, subtree: true, attributes: true, attributeFilter: ["data-css"] });

const state = {
  me: null,
  path: "",
  entries: [],
  truncated: false,
  listed: false,
  total: 0,
  view: normalizeView(localStorage.getItem("ownnas-view")),
  groupBy: normalizeGroup(localStorage.getItem("ownnas-group")),
  collapsedGroups: new Set(),
  detailWidths: readDetailWidths(),
  tileSize: normalizeTileSize(localStorage.getItem("ownnas-tile-size")),
  sort: localStorage.getItem("ownnas-sort") || "name",
  direction: localStorage.getItem("ownnas-dir") || "asc",
  hidden: localStorage.getItem("ownnas-hidden") === "1",
  filter: "",
  /// The size filter's range, in bytes (null: open); typed size: terms add to it.
  sizeRange: { min: null, max: null },
  formats: [],
  searchController: null,
  searchHits: [],
  current: null,
  editor: null,
  folderSizeGen: 0,
  folderSizes: new Map(),
  selected: new Set(),
  anchor: "",
  focus: "",
  clipboard: null,
  menuEntries: [],
  pasteInto: "",
  bookmarks: [],
};
let updateStatusTimer = null;

function normalizeGroup(value) {
  return ["type", "date", "tag"].includes(value) ? value : "none";
}

function readDetailWidths() {
  const fallback = [280, 112, 128, 176, 176];
  try {
    const saved = JSON.parse(localStorage.getItem("ownnas-detail-widths"));
    return fallback.map((width, i) => Number.isFinite(saved?.[i]) ? Math.max(i === 0 ? 180 : 72, Math.min(800, saved[i])) : width);
  } catch { return fallback; }
}

function normalizeView(value) {
  if (value === "grid") return "masonry";
  if (value === "masonry" || value === "list" || value === "icons" || value === "columns") return value;
  return "icons";
}

function normalizeTileSize(value) {
  const size = Number(value);
  if (!Number.isFinite(size) || size <= 0) return 180;
  return Math.max(96, Math.min(360, Math.round(size / 12) * 12));
}

function syncTileSize() {
  $("files").style.setProperty("--tile-size", `${state.tileSize}px`);
  $("search-results").style.setProperty("--tile-size", `${state.tileSize}px`);
  $("tile-size").value = state.tileSize;
  $("tile-size").setAttribute("aria-valuetext", `${state.tileSize} pixels`);
  $("tile-size").title = `Tile size: ${state.tileSize} px`;
  $("tile-size-control").hidden = state.view === "list" || state.view === "columns";
}

const THEMES = [
  { id: "ownnas", name: "OwnNAS", mode: "dark", swatches: ["#12140f", "#1b1e16", "#dff25a", "#f4f2e8"] },
  { id: "catppuccin-latte", name: "Catppuccin Latte", mode: "light", swatches: ["#eff1f5", "#e6e9ef", "#1e66f5", "#4c4f69"] },
  { id: "rose-pine", name: "Rose Pine Dawn", mode: "light", swatches: ["#faf4ed", "#fffaf3", "#56949f", "#575279"] },
  { id: "liquid-glass", name: "macOS Liquid Glass", mode: "light", swatches: ["#eef1f8", "#ffffff", "#007aff", "#1d1d1f"] },
  { id: "windows-11", name: "Windows 11", mode: "light", swatches: ["#eaf0f8", "#ffffff", "#005fb8", "#1a1a1a"] },
  { id: "github-light", name: "GitHub Light", mode: "light", swatches: ["#ffffff", "#f6f8fa", "#0969da", "#1f2328"] },
  { id: "one-light", name: "One Light", mode: "light", swatches: ["#fafafa", "#f0f0f1", "#4078f2", "#383a42"] },
  { id: "solarized-light", name: "Solarized Light", mode: "light", swatches: ["#fdf6e3", "#eee8d5", "#268bd2", "#475b62"] },
  { id: "gruvbox-light", name: "Gruvbox Light", mode: "light", swatches: ["#fbf1c7", "#f2e5bc", "#076678", "#3c3836"] },
  { id: "everforest-light", name: "Everforest Light", mode: "light", swatches: ["#fdf6e3", "#f4f0d9", "#3a94c5", "#5c6a72"] },
  { id: "tokyo-night-day", name: "Tokyo Night Day", mode: "light", swatches: ["#e1e2e7", "#e9e9ed", "#2e7de9", "#3760bf"] },
  { id: "kanagawa-lotus", name: "Kanagawa Lotus", mode: "light", swatches: ["#f2ecbc", "#e7dba0", "#4d699b", "#545464"] },
  { id: "nord-light", name: "Nord Light", mode: "light", swatches: ["#eceff4", "#e5e9f0", "#5e81ac", "#2e3440"] },
  { id: "flexoki-light", name: "Flexoki Light", mode: "light", swatches: ["#fffcf0", "#f2f0e5", "#205ea6", "#100f0f"] },
  { id: "paper", name: "Paper", mode: "light", swatches: ["#f4ecd8", "#ede3cb", "#a0522d", "#3b3024"] },
  { id: "tokyo-night", name: "Tokyo Night", mode: "dark", swatches: ["#1a1b26", "#24283b", "#7aa2f7", "#c0caf5"] },
  { id: "catppuccin", name: "Catppuccin", mode: "dark", swatches: ["#1e1e2e", "#313244", "#89b4fa", "#cdd6f4"] },
  { id: "everforest", name: "Everforest", mode: "dark", swatches: ["#2d353b", "#374247", "#7fbbb3", "#d3c6aa"] },
  { id: "gruvbox", name: "Gruvbox", mode: "dark", swatches: ["#282828", "#3c3836", "#7daea3", "#ebdbb2"] },
  { id: "kanagawa", name: "Kanagawa", mode: "dark", swatches: ["#1f1f28", "#2a2a37", "#7e9cd8", "#dcd7ba"] },
  { id: "osaka-jade", name: "Osaka Jade", mode: "dark", swatches: ["#111c18", "#1a2a22", "#509475", "#c1c497"] },
  { id: "matte-black", name: "Matte Black", mode: "dark", swatches: ["#121212", "#1c1c1c", "#e68e0d", "#eaeaea"] },
  { id: "nord", name: "Nord", mode: "dark", swatches: ["#2e3440", "#3b4252", "#88c0d0", "#eceff4"] },
  { id: "dracula", name: "Dracula", mode: "dark", swatches: ["#282a36", "#343746", "#bd93f9", "#f8f8f2"] },
  { id: "solarized-dark", name: "Solarized Dark", mode: "dark", swatches: ["#002b36", "#073642", "#268bd2", "#c8d1cf"] },
];

function normalizeTheme(value) {
  return THEMES.some((theme) => theme.id === value) ? value : "ownnas";
}

function applyTheme(id) {
  const theme = normalizeTheme(id);
  document.documentElement.setAttribute("data-theme", theme);
  document.documentElement.setAttribute("data-mode", THEMES.find((entry) => entry.id === theme).mode);
  localStorage.setItem("ownnas-theme", theme);
  renderThemeGrid();
}

function currentTheme() {
  return normalizeTheme(localStorage.getItem("ownnas-theme") || "ownnas");
}

function renderThemeGrid() {
  const host = $("theme-grid");
  if (!host) return;
  const active = currentTheme();
  host.innerHTML = THEMES.map((theme) => `
    <button type="button" class="theme-card" data-theme-id="${esc(theme.id)}" aria-pressed="${theme.id === active ? "true" : "false"}">
      <span class="theme-swatch" aria-hidden="true"></span>
      <strong>${esc(theme.name)}</strong>
      <span class="muted">${theme.mode}</span>
    </button>
  `).join("");
  // Each card shows its theme's colors (set here: the page's security policy blocks style attributes).
  for (const card of host.querySelectorAll(".theme-card")) {
    const colors = THEMES.find((theme) => theme.id === card.dataset.themeId).swatches;
    const stops = colors.map((color, i) => `${color} ${i * 25}%, ${color} ${(i + 1) * 25}%`).join(", ");
    card.querySelector(".theme-swatch").style.backgroundImage = `linear-gradient(90deg, ${stops})`;
  }
}

function tagInitials(tag) {
  const parts = String(tag).trim().split(/[\s_-]+/).filter(Boolean);
  if (!parts.length) return "?";
  if (parts.length >= 2) {
    return `${parts[0][0] || ""}${parts[1][0] || ""}`.toUpperCase();
  }
  return parts[0].slice(0, 2).toUpperCase();
}

function tagColor(tag) {
  let hash = 2166136261;
  for (let i = 0; i < tag.length; i += 1) {
    hash ^= tag.charCodeAt(i);
    hash = Math.imul(hash, 16777619);
  }
  const hue = (hash >>> 0) % 360;
  return `hsl(${hue} 58% 40%)`;
}

const $ = (id) => document.getElementById(id);
let loadGen = 0;
let loadingTimer = 0;
let loadingToken = 0;
let toastTimer = 0;
let skipNextClick = false;
let activeDownload = null;
let activeUpload = null;
let uploadAbort = false;
let marquee = null;

function esc(value) {
  return String(value).replace(/[&<>"']/g, (ch) => ({
    "&": "&amp;",
    "<": "&lt;",
    ">": "&gt;",
    '"': "&quot;",
    "'": "&#39;",
  }[ch]));
}

function toast(message, bad = false) {
  const el = $("toast");
  el.textContent = message;
  el.classList.toggle("bad", bad);
  el.classList.add("show");
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => el.classList.remove("show"), 3200);
}

const undoHistory = [];
let undoBusy = false;
let columnGeneration = 0;
let columnEntries = new Map();
function syncUndo() {
  const button = $("undo-btn");
  if (!button) return;
  button.disabled = undoBusy || !undoHistory.length || !state.me || state.me.readonly;
  button.title = undoHistory.length ? `Undo ${undoHistory.at(-1).label} (${commandLabel("Z")})` : "Nothing to undo";
}
async function undoFileOperation() {
  if (undoBusy || !undoHistory.length || !state.me || state.me.readonly) return;
  undoBusy = true; syncUndo();
  const operation = undoHistory.at(-1);
  try {
    await api("/api/undo-move", { method: "POST", json: { path: operation.path, dest: operation.dest } });
    undoHistory.pop();
    invalidateFolderSizes();
    await load(state.path);
    toast(`Undid ${operation.label}`);
  } catch (err) { toast(err.message, true); }
  finally { undoBusy = false; syncUndo(); }
}
async function renderColumns() {
  const generation = ++columnGeneration;
  const path = state.path;
  const paths = [""];
  for (const part of path.split("/").filter(Boolean)) paths.push(paths.at(-1) ? `${paths.at(-1)}/${part}` : part);
  // The folders above take a moment to list: "Loading…" meanwhile, as for any folder.
  const loading = beginFilesLoading();
  try {
    const listings = await Promise.all(paths.map(p => p === path ? Promise.resolve({entries: state.entries}) : api(`/api/list?path=${encodeURIComponent(p)}${state.hidden ? "&hidden=1" : ""}`)));
    if (generation !== columnGeneration || state.view !== "columns" || state.path !== path) return;
    columnEntries = new Map();
    $("files").innerHTML = paths.map((p, index) => {
      const entries = index === paths.length - 1 ? sortedEntries() : listings[index].entries;
      return `<section class="finder-column" data-column-path="${esc(p)}" aria-label="${esc(p || state.me.rootName || 'Library')}"><div class="finder-column-title" title="${esc(p.split('/').pop() || state.me.rootName || 'Library')}">${esc(p.split('/').pop() || state.me.rootName || 'Library')}</div>${entries.map(entry => {
        columnEntries.set(entry.path, entry);
        return `<button type="button" class="column-entry ${paths[index+1] === entry.path ? 'active' : ''}" draggable="${!state.me.readonly}" data-column-entry="${esc(entry.path)}" data-dir="${entry.dir ? 1 : 0}"><span class="column-glyph">${entryIcon(entry)}</span><span>${esc(entry.name)}</span>${entry.dir ? '<span>›</span>' : ''}</button>`;
      }).join('')}</section>`;
    }).join('');
    $("files").lastElementChild?.scrollIntoView({block: "nearest", inline: "nearest"});
  } catch (err) { if (generation === columnGeneration) toast(err.message, true); }
  finally { endFilesLoading(loading); }
}
async function api(url, options = {}) {
  const headers = new Headers(options.headers || {});
  const method = options.method || "GET";
  if (method !== "GET") headers.set("X-OwnNAS", "1");
  let body = options.body;
  if (options.json !== undefined) {
    headers.set("Content-Type", "application/json");
    body = JSON.stringify(options.json);
  }
  let response;
  try {
    response = await fetch(url, {
      method,
      headers,
      body,
      credentials: "same-origin",
      signal: options.signal,
    });
  } catch (err) {
    if (err && (err.name === "AbortError" || options.signal?.aborted)) {
      const abortErr = new Error("Cancelled");
      abortErr.name = "AbortError";
      abortErr.cancel = true;
      throw abortErr;
    }
    throw err;
  }
  const text = await response.text();
  let data = null;
  if (text) {
    try { data = JSON.parse(text); } catch { data = { error: text }; }
  }
  if (response.status === 401 && !options.allow401) {
    showLogin(data && data.error ? data.error : "");
    throw new Error("Sign in required");
  }
  if (!response.ok) {
    const message = (data && data.error) || "Request failed";
    if (message === "Cancelled" || options.signal?.aborted) {
      const abortErr = new Error("Cancelled");
      abortErr.name = "AbortError";
      abortErr.cancel = true;
      throw abortErr;
    }
    const error = new Error(message);
    error.status = response.status;
    error.data = data;
    throw error;
  }
  if (!undoBusy && state.me) {
    if (method === "DELETE" && url.startsWith("/api/entry?") && data.action === "deleted" || url.startsWith("/api/trash/empty")) { undoHistory.length = 0; syncUndo(); }
    const request = options.json || (["/api/rename", "/api/move"].includes(url) && typeof options.body === "string" ? JSON.parse(options.body) : {});
    let operation;
    if (["/api/rename", "/api/move"].includes(url) && method === "POST") operation = { path: data.path, dest: request.path, label: url.endsWith("rename") ? "rename" : "move" };
    if (method === "DELETE" && url.startsWith("/api/entry?") && data.action === "trashed") operation = { path: data.path, dest: new URL(url, location.href).searchParams.get("path"), label: "move to Trash" };
    if (operation?.path) { undoHistory.push(operation); if (undoHistory.length > 100) undoHistory.shift(); syncUndo(); }
    if (url === "/api/logout") { undoHistory.length = 0; syncUndo(); }
  }
  return data;
}

function isCancelError(err) {
  return !!(err && (err.cancel || err.name === "AbortError" || err.message === "Cancelled"));
}

function showLogin(message) {
  undoHistory.length = 0;
  syncUndo();
  clearEditor();
  $("boot").hidden = true;
  $("app-view").hidden = true;
  $("preview").hidden = true;
  $("library").hidden = true;
  $("settings").hidden = true;
  $("login-view").hidden = false;
  $("login-error").textContent = message || "";
  // An MCP client sent the browser here to connect (OAuth): say so.
  $("login-lede").textContent = location.hash.startsWith("#oauth?")
    ? "An app is asking to connect to this library. Sign in as an administrator to choose what it may use."
    : "Sign in to browse this library.";
  state.me = null;
  clearAgentChanges();
}

function showApp() {
  $("boot").hidden = true;
  $("login-view").hidden = true;
  $("app-view").hidden = false;
  const whoLabel = state.me.admin ? `${state.me.username} · admin` : state.me.username;
  $("who").textContent = whoLabel;
  const settingsBtn = $("settings-btn");
  settingsBtn.title = `Settings (${whoLabel})`;
  settingsBtn.setAttribute("aria-label", `Settings (${whoLabel})`);
  const write = !state.me.readonly;
  $("mkdir-btn").hidden = !write;
  $("newfile-btn").hidden = !write;
  $("upload-btn").hidden = !write;
  $("folder-btn").hidden = !write;
  $("preview-rename").hidden = !write;
  $("preview-delete").hidden = !write;
  $("preview-duplicate").hidden = !write;
  $("preview-move").hidden = !write;
  $("empty-trash-btn").hidden = true;
  $("remotes-btn").hidden = !state.me.remotes;
  if (state.me.remotes) resumeRemoteTransfers();
  // Kept to some folders: nothing about the disk or the server (and nothing left from an
  // earlier sign-in on this page).
  if (state.me.folders) {
    $("storage-meter").hidden = true;
    $("health-alert").hidden = true;
  }
  syncTerminalButton();
  refreshLibrary().catch((err) => toast(err.message, true));
}

function formatSize(bytes, dir) {
  if (dir) return "Folder";
  if (bytes < 1024) return `${bytes} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let value = bytes / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value.toFixed(value >= 10 ? 0 : 1)} ${units[unit]}`;
}

/// A transfer speed in the unit that suits it: B/s, KB/s, MB/s, or GB/s.
function formatSpeed(bytesPerSecond) {
  if (bytesPerSecond < 1024) return `${Math.round(bytesPerSecond)} B/s`;
  const units = ["KB/s", "MB/s", "GB/s"];
  let value = bytesPerSecond / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value.toFixed(value >= 100 ? 0 : 1)} ${units[unit]}`;
}

/// Time left, roughly: "12 s left", "3 min left", "1 h 20 min left".
function formatTimeLeft(seconds) {
  if (!Number.isFinite(seconds) || seconds < 0) return "";
  if (seconds < 60) return `${Math.max(1, Math.round(seconds))} s left`;
  const minutes = Math.round(seconds / 60);
  if (minutes < 60) return `${minutes} min left`;
  return `${Math.floor(minutes / 60)} h ${minutes % 60} min left`;
}

/// The speed over the last few seconds of a transfer, from how many bytes had gone at times.
function transferMeter() {
  const samples = [];
  return (bytes) => {
    const now = performance.now();
    samples.push({ now, bytes });
    while (samples.length > 2 && now - samples[0].now > 5000) samples.shift();
    const first = samples[0];
    const seconds = (now - first.now) / 1000;
    return seconds >= 0.5 ? (bytes - first.bytes) / seconds : null;
  };
}

function formatFolderSize(info) {
  if (!info) return "Folder";
  const label = formatSize(info.bytes || 0, false);
  return info.truncated ? `${label}+` : label;
}

// "12 items · 3.4 GB" under a folder, as Finder and Explorer show: what is directly inside it
// (hidden items left out), then the size of everything inside it.
function folderSubText(entry, info) {
  const size = info ? formatFolderSize(info) : "";
  if (!entry || entry.itemFiles == null) return size || "Folder";
  const items = entry.itemFiles + entry.itemFolders;
  const count = items ? `${items.toLocaleString()} ${items === 1 ? "item" : "items"}` : "Empty";
  return size ? `${count} · ${size}` : count;
}

function folderItemsTitle(entry) {
  if (!entry || entry.itemFiles == null) return "";
  const part = (n, one, many) => `${n.toLocaleString()} ${n === 1 ? one : many}`;
  return `${part(entry.itemFolders, "folder", "folders")} and ${part(entry.itemFiles, "file", "files")} directly inside`;
}

function invalidateFolderSizes() {
  state.folderSizes.clear();
}

function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function formatDate(seconds) {
  if (!seconds) return "";
  return new Date(seconds * 1000).toLocaleString();
}

function formatDateShort(seconds) {
  if (!seconds) return "";
  return new Date(seconds * 1000).toLocaleString(undefined, {
    year: "2-digit",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
  });
}

function pathToHash(path) {
  if (!path) return "#/";
  return `#/${path.split("/").map(encodeURIComponent).join("/")}`;
}

function hashToPath() {
  let hash = location.hash.replace(/^#/, "");
  if (hash.startsWith("/")) hash = hash.slice(1);
  if (!hash) return "";
  return hash.split("/").filter(Boolean).map(decodeURIComponent).join("/");
}

const FILE_ICONS = {
  "archive-folder": "<path d=\"M6 12h20v13a3 3 0 0 1-3 3H9a3 3 0 0 1-3-3z\" fill=\"currentColor\"/><rect x=\"6\" y=\"12.500\" width=\"20\" height=\"1.600\" fill=\"#000000\" fill-opacity=\"0.18\"/><path d=\"M6 25.200V25a3 3 0 0 0 3 3h14a3 3 0 0 0 3-3v.2l-.1-1a3 3 0 0 1-2.900 1.800H9a3 3 0 0 1-2.900-1.800z\" fill=\"#000000\" fill-opacity=\"0.14\"/><rect x=\"4\" y=\"6\" width=\"24\" height=\"6.800\" rx=\"1.800\" fill=\"currentColor\"/><rect x=\"4\" y=\"6\" width=\"24\" height=\"6.800\" rx=\"1.800\" fill=\"#ffffff\" fill-opacity=\"0.26\"/><rect x=\"11.500\" y=\"16.500\" width=\"9\" height=\"3.400\" rx=\"1.700\" fill=\"#ffffff\"/>",
  "archive": "<path d=\"M8 3h11l7 7v17a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z\" fill=\"#b7780d\"/><path d=\"M6 26.5v.5a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-.5z\" fill=\"#000000\" fill-opacity=\"0.16\"/><path d=\"M19 8.5V10h7v-.2l-1.3-1.3z\" fill=\"#000000\" fill-opacity=\"0.14\"/><path d=\"M19 3l7 7h-5a2 2 0 0 1-2-2z\" fill=\"#ffffff\" fill-opacity=\"0.55\"/><g fill=\"#ffffff\"><path d=\"M15 13h2v2h-2zm-2 2h2v2h-2zm2 2h2v2h-2zm-2 2h2v2h-2zm2 2h2v2h-2z\"/><rect x=\"13.5\" y=\"22.5\" width=\"5\" height=\"2.5\" rx=\".8\"/></g>",
  "audio": "<path d=\"M8 3h11l7 7v17a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z\" fill=\"#e6417f\"/><path d=\"M6 26.5v.5a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-.5z\" fill=\"#000000\" fill-opacity=\"0.16\"/><path d=\"M19 8.5V10h7v-.2l-1.3-1.3z\" fill=\"#000000\" fill-opacity=\"0.14\"/><path d=\"M19 3l7 7h-5a2 2 0 0 1-2-2z\" fill=\"#ffffff\" fill-opacity=\"0.55\"/><g fill=\"#ffffff\"><path d=\"M17 13v8.2a2.6 2.6 0 1 1-1.8-2.5v-7l7-1.5v8.2a2.6 2.6 0 1 1-1.8-2.5v-5z\"/></g>",
  "cad2d": "<path d=\"M8 3h11l7 7v17a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z\" fill=\"#3f86a8\"/><path d=\"M6 26.5v.5a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-.5z\" fill=\"#000000\" fill-opacity=\"0.16\"/><path d=\"M19 8.5V10h7v-.2l-1.3-1.3z\" fill=\"#000000\" fill-opacity=\"0.14\"/><path d=\"M19 3l7 7h-5a2 2 0 0 1-2-2z\" fill=\"#ffffff\" fill-opacity=\"0.55\"/><path d=\"M11 12.800v3M21 12.800v3M11 14.300h10\" fill=\"none\" stroke=\"#ffffff\" stroke-linecap=\"round\" stroke-linejoin=\"round\" stroke-width=\"1.600\"/><rect x=\"10.500\" y=\"17.800\" width=\"11\" height=\"7.200\" rx=\"1\" fill=\"#ffffff\"/><circle cx=\"16\" cy=\"21.400\" r=\"1.700\" fill=\"#3f86a8\"/>",
  "calendar": "<path d=\"M8 3h11l7 7v17a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z\" fill=\"#df4646\"/><path d=\"M6 26.5v.5a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-.5z\" fill=\"#000000\" fill-opacity=\"0.16\"/><path d=\"M19 8.5V10h7v-.2l-1.3-1.3z\" fill=\"#000000\" fill-opacity=\"0.14\"/><path d=\"M19 3l7 7h-5a2 2 0 0 1-2-2z\" fill=\"#ffffff\" fill-opacity=\"0.55\"/><g fill=\"#ffffff\"><rect x=\"10\" y=\"14\" width=\"12\" height=\"11\" rx=\"1.3\" fill=\"none\" stroke=\"#ffffff\" stroke-width=\"1.7\"/><path d=\"M10 17h12M13 12v4m6-4v4\" fill=\"none\" stroke=\"#ffffff\" stroke-width=\"1.7\" stroke-linecap=\"round\"/><path d=\"M12 19h2v2h-2zm4 0h2v2h-2zm-4 3h2v1.5h-2z\"/></g>",
  "code": "<path d=\"M8 3h11l7 7v17a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z\" fill=\"#5a55d6\"/><path d=\"M6 26.5v.5a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-.5z\" fill=\"#000000\" fill-opacity=\"0.16\"/><path d=\"M19 8.5V10h7v-.2l-1.3-1.3z\" fill=\"#000000\" fill-opacity=\"0.14\"/><path d=\"M19 3l7 7h-5a2 2 0 0 1-2-2z\" fill=\"#ffffff\" fill-opacity=\"0.55\"/><g fill=\"#ffffff\"><path d=\"M14 14l-4 4 4 4 1.5-1.5-2.5-2.5 2.5-2.5zm4 0-1.5 1.5L19 18l-2.5 2.5L18 22l4-4z\"/></g>",
  "config": "<path d=\"M8 3h11l7 7v17a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z\" fill=\"#6f7785\"/><path d=\"M6 26.5v.5a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-.5z\" fill=\"#000000\" fill-opacity=\"0.16\"/><path d=\"M19 8.5V10h7v-.2l-1.3-1.3z\" fill=\"#000000\" fill-opacity=\"0.14\"/><path d=\"M19 3l7 7h-5a2 2 0 0 1-2-2z\" fill=\"#ffffff\" fill-opacity=\"0.55\"/><g fill=\"#ffffff\"><circle cx=\"16\" cy=\"18.5\" r=\"4.2\" fill=\"none\" stroke=\"#ffffff\" stroke-width=\"2\"/><path d=\"M16 12.5v2m0 8v2m-6-6h2m8 0h2m-10.2-4.2 1.4 1.4m5.6 5.6 1.4 1.4m0-8.4-1.4 1.4m-5.6 5.6-1.4 1.4\" fill=\"none\" stroke=\"#ffffff\" stroke-width=\"1.8\" stroke-linecap=\"round\"/></g>",
  "css": "<path d=\"M8 3h11l7 7v17a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z\" fill=\"#2b8fe0\"/><path d=\"M6 26.5v.5a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-.5z\" fill=\"#000000\" fill-opacity=\"0.16\"/><path d=\"M19 8.5V10h7v-.2l-1.3-1.3z\" fill=\"#000000\" fill-opacity=\"0.14\"/><path d=\"M19 3l7 7h-5a2 2 0 0 1-2-2z\" fill=\"#ffffff\" fill-opacity=\"0.55\"/><g fill=\"#ffffff\"><path d=\"M16 12c-2.4 4-5.5 7-5.5 9.2a5.5 5.5 0 0 0 11 0C21.5 19 18.4 16 16 12z\"/></g>",
  "csv": "<path d=\"M8 3h11l7 7v17a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z\" fill=\"#4aa84f\"/><path d=\"M6 26.5v.5a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-.5z\" fill=\"#000000\" fill-opacity=\"0.16\"/><path d=\"M19 8.5V10h7v-.2l-1.3-1.3z\" fill=\"#000000\" fill-opacity=\"0.14\"/><path d=\"M19 3l7 7h-5a2 2 0 0 1-2-2z\" fill=\"#ffffff\" fill-opacity=\"0.55\"/><g fill=\"#ffffff\"><circle cx=\"11.5\" cy=\"15.5\" r=\"1.2\"/><circle cx=\"11.5\" cy=\"19\" r=\"1.2\"/><circle cx=\"11.5\" cy=\"22.5\" r=\"1.2\"/><path d=\"M15 14.5h7v2h-7zm0 3.5h7v2h-7zm0 3.5h7v2h-7z\"/></g>",
  "database": "<path d=\"M8 3h11l7 7v17a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z\" fill=\"#0d93ad\"/><path d=\"M6 26.5v.5a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-.5z\" fill=\"#000000\" fill-opacity=\"0.16\"/><path d=\"M19 8.5V10h7v-.2l-1.3-1.3z\" fill=\"#000000\" fill-opacity=\"0.14\"/><path d=\"M19 3l7 7h-5a2 2 0 0 1-2-2z\" fill=\"#ffffff\" fill-opacity=\"0.55\"/><g fill=\"#ffffff\"><ellipse cx=\"16\" cy=\"14.5\" rx=\"5.5\" ry=\"2.5\"/><path d=\"M10.5 14.5v7c0 1.4 2.5 2.5 5.5 2.5s5.5-1.1 5.5-2.5v-7h-1.7v3c-.7.5-2.1.8-3.8.8s-3.1-.3-3.8-.8v-3z\"/><path d=\"M10.5 18c0 1.4 2.5 2.5 5.5 2.5s5.5-1.1 5.5-2.5\" fill=\"none\" stroke=\"#ffffff\" stroke-width=\"1.3\"/></g>",
  "disk-image": "<path d=\"M8 3h11l7 7v17a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z\" fill=\"#6a7f9c\"/><path d=\"M6 26.5v.5a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-.5z\" fill=\"#000000\" fill-opacity=\"0.16\"/><path d=\"M19 8.5V10h7v-.2l-1.3-1.3z\" fill=\"#000000\" fill-opacity=\"0.14\"/><path d=\"M19 3l7 7h-5a2 2 0 0 1-2-2z\" fill=\"#ffffff\" fill-opacity=\"0.55\"/><g fill=\"#ffffff\"><circle cx=\"16\" cy=\"19\" r=\"6\" fill=\"none\" stroke=\"#ffffff\" stroke-width=\"1.8\"/><circle cx=\"16\" cy=\"19\" r=\"2\" fill=\"none\" stroke=\"#ffffff\" stroke-width=\"1.6\"/></g>",
  "ebook": "<path d=\"M8 3h11l7 7v17a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z\" fill=\"#b5613a\"/><path d=\"M6 26.5v.5a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-.5z\" fill=\"#000000\" fill-opacity=\"0.16\"/><path d=\"M19 8.5V10h7v-.2l-1.3-1.3z\" fill=\"#000000\" fill-opacity=\"0.14\"/><path d=\"M19 3l7 7h-5a2 2 0 0 1-2-2z\" fill=\"#ffffff\" fill-opacity=\"0.55\"/><g fill=\"#ffffff\"><path d=\"M10 15c2.4-.7 4.5-.1 6 1.3 1.5-1.4 3.6-2 6-1.3v8c-2.4-.7-4.5-.1-6 1.3-1.5-1.4-3.6-2-6-1.3z\"/><path d=\"M16 16.3v8\" fill=\"none\" stroke=\"#ffffff\" stroke-width=\"1.5\"/></g>",
  "email": "<path d=\"M8 3h11l7 7v17a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z\" fill=\"#2f86e0\"/><path d=\"M6 26.5v.5a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-.5z\" fill=\"#000000\" fill-opacity=\"0.16\"/><path d=\"M19 8.5V10h7v-.2l-1.3-1.3z\" fill=\"#000000\" fill-opacity=\"0.14\"/><path d=\"M19 3l7 7h-5a2 2 0 0 1-2-2z\" fill=\"#ffffff\" fill-opacity=\"0.55\"/><g fill=\"#ffffff\"><rect x=\"10\" y=\"15\" width=\"12\" height=\"9\" rx=\"1.2\" fill=\"none\" stroke=\"#ffffff\" stroke-width=\"1.8\"/><path d=\"M11 16l5 4 5-4\" fill=\"none\" stroke=\"#ffffff\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/></g>",
  "executable": "<path d=\"M8 3h11l7 7v17a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z\" fill=\"#4c6fbf\"/><path d=\"M6 26.5v.5a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-.5z\" fill=\"#000000\" fill-opacity=\"0.16\"/><path d=\"M19 8.5V10h7v-.2l-1.3-1.3z\" fill=\"#000000\" fill-opacity=\"0.14\"/><path d=\"M19 3l7 7h-5a2 2 0 0 1-2-2z\" fill=\"#ffffff\" fill-opacity=\"0.55\"/><g fill=\"#ffffff\"><rect x=\"10\" y=\"14\" width=\"12\" height=\"10\" rx=\"1.3\" fill=\"none\" stroke=\"#ffffff\" stroke-width=\"1.7\"/><path d=\"M10 17h12M14 19l2 2-2 2m4-4h2\" fill=\"none\" stroke=\"#ffffff\" stroke-width=\"1.6\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><circle cx=\"12.5\" cy=\"15.5\" r=\".7\"/></g>",
  "file": "<path d=\"M8 3h11l7 7v17a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z\" fill=\"#7c8798\"/><path d=\"M6 26.5v.5a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-.5z\" fill=\"#000000\" fill-opacity=\"0.16\"/><path d=\"M19 8.5V10h7v-.2l-1.3-1.3z\" fill=\"#000000\" fill-opacity=\"0.14\"/><path d=\"M19 3l7 7h-5a2 2 0 0 1-2-2z\" fill=\"#ffffff\" fill-opacity=\"0.55\"/>",
  "folder-archive": "<path d=\"M3 8a2.5 2.5 0 0 1 2.5-2.5h6.2a2.5 2.5 0 0 1 1.8.7l2 2h11A2.5 2.5 0 0 1 29 10.700v5.300H3z\" fill=\"currentColor\"/><path d=\"M3 8a2.5 2.5 0 0 1 2.5-2.5h6.2a2.5 2.5 0 0 1 1.8.7l2 2h11A2.5 2.5 0 0 1 29 10.700v5.300H3z\" fill=\"#000000\" fill-opacity=\"0.22\"/><rect x=\"6\" y=\"8.500\" width=\"20\" height=\"6\" rx=\"1\" fill=\"#ffffff\" fill-opacity=\"0.92\"/><path d=\"M3 13.500a2 2 0 0 1 2-2h22a2 2 0 0 1 2 2V25a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3z\" fill=\"currentColor\"/><path d=\"M5 11.500h22a2 2 0 0 1 2 2v.8a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v-.8a2 2 0 0 1 2-2z\" fill=\"#ffffff\" fill-opacity=\"0.3\"/><path d=\"M3 25v0a3 3 0 0 0 3 3h20a3 3 0 0 0 3-3v0l-.2-.8a3 3 0 0 1-2.800 2H6a3 3 0 0 1-2.800-2z\" fill=\"#000000\" fill-opacity=\"0.14\"/><rect x=\"10\" y=\"15\" width=\"12\" height=\"3.200\" rx=\".9\" fill=\"#ffffff\"/><rect x=\"11\" y=\"19\" width=\"10\" height=\"6.300\" rx=\"1\" fill=\"#ffffff\"/><rect x=\"14\" y=\"20.700\" width=\"4\" height=\"1.500\" rx=\".75\" fill=\"currentColor\"/>",
  "folder-cloud": "<path d=\"M3 8a2.5 2.5 0 0 1 2.5-2.5h6.2a2.5 2.5 0 0 1 1.8.7l2 2h11A2.5 2.5 0 0 1 29 10.700v5.300H3z\" fill=\"currentColor\"/><path d=\"M3 8a2.5 2.5 0 0 1 2.5-2.5h6.2a2.5 2.5 0 0 1 1.8.7l2 2h11A2.5 2.5 0 0 1 29 10.700v5.300H3z\" fill=\"#000000\" fill-opacity=\"0.22\"/><rect x=\"6\" y=\"8.500\" width=\"20\" height=\"6\" rx=\"1\" fill=\"#ffffff\" fill-opacity=\"0.92\"/><path d=\"M3 13.500a2 2 0 0 1 2-2h22a2 2 0 0 1 2 2V25a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3z\" fill=\"currentColor\"/><path d=\"M5 11.500h22a2 2 0 0 1 2 2v.8a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v-.8a2 2 0 0 1 2-2z\" fill=\"#ffffff\" fill-opacity=\"0.3\"/><path d=\"M3 25v0a3 3 0 0 0 3 3h20a3 3 0 0 0 3-3v0l-.2-.8a3 3 0 0 1-2.800 2H6a3 3 0 0 1-2.800-2z\" fill=\"#000000\" fill-opacity=\"0.14\"/><g fill=\"#ffffff\"><path d=\"M11 23.5h10.5a3.2 3.2 0 0 0 0-6.4 5.3 5.3 0 0 0-10.2 1.2 2.6 2.6 0 0 0-.3 5.2z\"/></g>",
  "folder-code": "<path d=\"M3 8a2.5 2.5 0 0 1 2.5-2.5h6.2a2.5 2.5 0 0 1 1.8.7l2 2h11A2.5 2.5 0 0 1 29 10.700v5.300H3z\" fill=\"currentColor\"/><path d=\"M3 8a2.5 2.5 0 0 1 2.5-2.5h6.2a2.5 2.5 0 0 1 1.8.7l2 2h11A2.5 2.5 0 0 1 29 10.700v5.300H3z\" fill=\"#000000\" fill-opacity=\"0.22\"/><rect x=\"6\" y=\"8.500\" width=\"20\" height=\"6\" rx=\"1\" fill=\"#ffffff\" fill-opacity=\"0.92\"/><path d=\"M3 13.500a2 2 0 0 1 2-2h22a2 2 0 0 1 2 2V25a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3z\" fill=\"currentColor\"/><path d=\"M5 11.500h22a2 2 0 0 1 2 2v.8a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v-.8a2 2 0 0 1 2-2z\" fill=\"#ffffff\" fill-opacity=\"0.3\"/><path d=\"M3 25v0a3 3 0 0 0 3 3h20a3 3 0 0 0 3-3v0l-.2-.8a3 3 0 0 1-2.800 2H6a3 3 0 0 1-2.800-2z\" fill=\"#000000\" fill-opacity=\"0.14\"/><g fill=\"#ffffff\"><path d=\"M14 16l-3 3 3 3-1.5 1.5-4.5-4.5 4.5-4.5zm4 0 1.5-1.5 4.5 4.5-4.5 4.5L18 22l3-3z\"/></g>",
  "folder-documents": "<path d=\"M3 8a2.5 2.5 0 0 1 2.5-2.5h6.2a2.5 2.5 0 0 1 1.8.7l2 2h11A2.5 2.5 0 0 1 29 10.700v5.300H3z\" fill=\"currentColor\"/><path d=\"M3 8a2.5 2.5 0 0 1 2.5-2.5h6.2a2.5 2.5 0 0 1 1.8.7l2 2h11A2.5 2.5 0 0 1 29 10.700v5.300H3z\" fill=\"#000000\" fill-opacity=\"0.22\"/><rect x=\"6\" y=\"8.500\" width=\"20\" height=\"6\" rx=\"1\" fill=\"#ffffff\" fill-opacity=\"0.92\"/><path d=\"M3 13.500a2 2 0 0 1 2-2h22a2 2 0 0 1 2 2V25a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3z\" fill=\"currentColor\"/><path d=\"M5 11.500h22a2 2 0 0 1 2 2v.8a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v-.8a2 2 0 0 1 2-2z\" fill=\"#ffffff\" fill-opacity=\"0.3\"/><path d=\"M3 25v0a3 3 0 0 0 3 3h20a3 3 0 0 0 3-3v0l-.2-.8a3 3 0 0 1-2.800 2H6a3 3 0 0 1-2.800-2z\" fill=\"#000000\" fill-opacity=\"0.14\"/><g fill=\"#ffffff\"><path d=\"M10 16h12v1.8H10zm0 3.5h12v1.8H10zm0 3.5h8v1.8h-8z\"/></g>",
  "folder-heart": "<path d=\"M3 8a2.5 2.5 0 0 1 2.5-2.5h6.2a2.5 2.5 0 0 1 1.8.7l2 2h11A2.5 2.5 0 0 1 29 10.700v5.300H3z\" fill=\"currentColor\"/><path d=\"M3 8a2.5 2.5 0 0 1 2.5-2.5h6.2a2.5 2.5 0 0 1 1.8.7l2 2h11A2.5 2.5 0 0 1 29 10.700v5.300H3z\" fill=\"#000000\" fill-opacity=\"0.22\"/><rect x=\"6\" y=\"8.500\" width=\"20\" height=\"6\" rx=\"1\" fill=\"#ffffff\" fill-opacity=\"0.92\"/><path d=\"M3 13.500a2 2 0 0 1 2-2h22a2 2 0 0 1 2 2V25a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3z\" fill=\"currentColor\"/><path d=\"M5 11.500h22a2 2 0 0 1 2 2v.8a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v-.8a2 2 0 0 1 2-2z\" fill=\"#ffffff\" fill-opacity=\"0.3\"/><path d=\"M3 25v0a3 3 0 0 0 3 3h20a3 3 0 0 0 3-3v0l-.2-.8a3 3 0 0 1-2.800 2H6a3 3 0 0 1-2.800-2z\" fill=\"#000000\" fill-opacity=\"0.14\"/><g fill=\"#ffffff\"><path d=\"M16 25s-7-4.1-7-8.2a3.4 3.4 0 0 1 6.5-1.4 3.4 3.4 0 0 1 6.5 1.4C22 20.9 16 25 16 25z\"/></g>",
  "folder-music": "<path d=\"M3 8a2.5 2.5 0 0 1 2.5-2.5h6.2a2.5 2.5 0 0 1 1.8.7l2 2h11A2.5 2.5 0 0 1 29 10.700v5.300H3z\" fill=\"currentColor\"/><path d=\"M3 8a2.5 2.5 0 0 1 2.5-2.5h6.2a2.5 2.5 0 0 1 1.8.7l2 2h11A2.5 2.5 0 0 1 29 10.700v5.300H3z\" fill=\"#000000\" fill-opacity=\"0.22\"/><rect x=\"6\" y=\"8.500\" width=\"20\" height=\"6\" rx=\"1\" fill=\"#ffffff\" fill-opacity=\"0.92\"/><path d=\"M3 13.500a2 2 0 0 1 2-2h22a2 2 0 0 1 2 2V25a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3z\" fill=\"currentColor\"/><path d=\"M5 11.500h22a2 2 0 0 1 2 2v.8a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v-.8a2 2 0 0 1 2-2z\" fill=\"#ffffff\" fill-opacity=\"0.3\"/><path d=\"M3 25v0a3 3 0 0 0 3 3h20a3 3 0 0 0 3-3v0l-.2-.8a3 3 0 0 1-2.800 2H6a3 3 0 0 1-2.800-2z\" fill=\"#000000\" fill-opacity=\"0.14\"/><g fill=\"#ffffff\"><path d=\"M16.5 15v7a2.4 2.4 0 1 1-1.8-2.3v-6l6-1.4v7a2.4 2.4 0 1 1-1.8-2.3V15z\"/></g>",
  "folder-photos": "<path d=\"M3 8a2.5 2.5 0 0 1 2.5-2.5h6.2a2.5 2.5 0 0 1 1.8.7l2 2h11A2.5 2.5 0 0 1 29 10.700v5.300H3z\" fill=\"currentColor\"/><path d=\"M3 8a2.5 2.5 0 0 1 2.5-2.5h6.2a2.5 2.5 0 0 1 1.8.7l2 2h11A2.5 2.5 0 0 1 29 10.700v5.300H3z\" fill=\"#000000\" fill-opacity=\"0.22\"/><rect x=\"6\" y=\"8.500\" width=\"20\" height=\"6\" rx=\"1\" fill=\"#ffffff\" fill-opacity=\"0.92\"/><path d=\"M3 13.500a2 2 0 0 1 2-2h22a2 2 0 0 1 2 2V25a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3z\" fill=\"currentColor\"/><path d=\"M5 11.500h22a2 2 0 0 1 2 2v.8a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v-.8a2 2 0 0 1 2-2z\" fill=\"#ffffff\" fill-opacity=\"0.3\"/><path d=\"M3 25v0a3 3 0 0 0 3 3h20a3 3 0 0 0 3-3v0l-.2-.8a3 3 0 0 1-2.800 2H6a3 3 0 0 1-2.800-2z\" fill=\"#000000\" fill-opacity=\"0.14\"/><g fill=\"#ffffff\"><circle cx=\"19.5\" cy=\"16.5\" r=\"2\"/><path d=\"M10 25l4.5-6 3.5 4 2-2.2 3 4.2z\"/></g>",
  "folder-star": "<path d=\"M3 8a2.5 2.5 0 0 1 2.5-2.5h6.2a2.5 2.5 0 0 1 1.8.7l2 2h11A2.5 2.5 0 0 1 29 10.700v5.300H3z\" fill=\"currentColor\"/><path d=\"M3 8a2.5 2.5 0 0 1 2.5-2.5h6.2a2.5 2.5 0 0 1 1.8.7l2 2h11A2.5 2.5 0 0 1 29 10.700v5.300H3z\" fill=\"#000000\" fill-opacity=\"0.22\"/><rect x=\"6\" y=\"8.500\" width=\"20\" height=\"6\" rx=\"1\" fill=\"#ffffff\" fill-opacity=\"0.92\"/><path d=\"M3 13.500a2 2 0 0 1 2-2h22a2 2 0 0 1 2 2V25a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3z\" fill=\"currentColor\"/><path d=\"M5 11.500h22a2 2 0 0 1 2 2v.8a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v-.8a2 2 0 0 1 2-2z\" fill=\"#ffffff\" fill-opacity=\"0.3\"/><path d=\"M3 25v0a3 3 0 0 0 3 3h20a3 3 0 0 0 3-3v0l-.2-.8a3 3 0 0 1-2.800 2H6a3 3 0 0 1-2.800-2z\" fill=\"#000000\" fill-opacity=\"0.14\"/><g fill=\"#ffffff\"><path d=\"M16 15l1.6 3.2 3.5.5-2.5 2.4.6 3.5-3.2-1.7-3.2 1.7.6-3.5-2.5-2.4 3.5-.5z\"/></g>",
  "folder-video": "<path d=\"M3 8a2.5 2.5 0 0 1 2.5-2.5h6.2a2.5 2.5 0 0 1 1.8.7l2 2h11A2.5 2.5 0 0 1 29 10.700v5.300H3z\" fill=\"currentColor\"/><path d=\"M3 8a2.5 2.5 0 0 1 2.5-2.5h6.2a2.5 2.5 0 0 1 1.8.7l2 2h11A2.5 2.5 0 0 1 29 10.700v5.300H3z\" fill=\"#000000\" fill-opacity=\"0.22\"/><rect x=\"6\" y=\"8.500\" width=\"20\" height=\"6\" rx=\"1\" fill=\"#ffffff\" fill-opacity=\"0.92\"/><path d=\"M3 13.500a2 2 0 0 1 2-2h22a2 2 0 0 1 2 2V25a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3z\" fill=\"currentColor\"/><path d=\"M5 11.500h22a2 2 0 0 1 2 2v.8a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v-.8a2 2 0 0 1 2-2z\" fill=\"#ffffff\" fill-opacity=\"0.3\"/><path d=\"M3 25v0a3 3 0 0 0 3 3h20a3 3 0 0 0 3-3v0l-.2-.8a3 3 0 0 1-2.800 2H6a3 3 0 0 1-2.800-2z\" fill=\"#000000\" fill-opacity=\"0.14\"/><g fill=\"#ffffff\"><path d=\"M13 16a1 1 0 0 1 1.5-.9l6 3.5a1 1 0 0 1 0 1.8l-6 3.5a1 1 0 0 1-1.5-.9z\"/></g>",
  "folder-work": "<path d=\"M3 8a2.5 2.5 0 0 1 2.5-2.5h6.2a2.5 2.5 0 0 1 1.8.7l2 2h11A2.5 2.5 0 0 1 29 10.700v5.300H3z\" fill=\"currentColor\"/><path d=\"M3 8a2.5 2.5 0 0 1 2.5-2.5h6.2a2.5 2.5 0 0 1 1.8.7l2 2h11A2.5 2.5 0 0 1 29 10.700v5.300H3z\" fill=\"#000000\" fill-opacity=\"0.22\"/><rect x=\"6\" y=\"8.500\" width=\"20\" height=\"6\" rx=\"1\" fill=\"#ffffff\" fill-opacity=\"0.92\"/><path d=\"M3 13.500a2 2 0 0 1 2-2h22a2 2 0 0 1 2 2V25a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3z\" fill=\"currentColor\"/><path d=\"M5 11.500h22a2 2 0 0 1 2 2v.8a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v-.8a2 2 0 0 1 2-2z\" fill=\"#ffffff\" fill-opacity=\"0.3\"/><path d=\"M3 25v0a3 3 0 0 0 3 3h20a3 3 0 0 0 3-3v0l-.2-.8a3 3 0 0 1-2.800 2H6a3 3 0 0 1-2.800-2z\" fill=\"#000000\" fill-opacity=\"0.14\"/><g fill=\"#ffffff\"><rect x=\"10\" y=\"17\" width=\"12\" height=\"8\" rx=\"1.5\" fill=\"none\" stroke=\"#ffffff\" stroke-width=\"1.7\"/><path d=\"M14 17v-2h4v2m-8 3h12\" fill=\"none\" stroke=\"#ffffff\" stroke-width=\"1.6\" stroke-linejoin=\"round\"/></g>",
  "folder": "<path d=\"M3 8a2.5 2.5 0 0 1 2.5-2.5h6.2a2.5 2.5 0 0 1 1.8.7l2 2h11A2.5 2.5 0 0 1 29 10.700v5.300H3z\" fill=\"currentColor\"/><path d=\"M3 8a2.5 2.5 0 0 1 2.5-2.5h6.2a2.5 2.5 0 0 1 1.8.7l2 2h11A2.5 2.5 0 0 1 29 10.700v5.300H3z\" fill=\"#000000\" fill-opacity=\"0.22\"/><rect x=\"6\" y=\"8.500\" width=\"20\" height=\"6\" rx=\"1\" fill=\"#ffffff\" fill-opacity=\"0.92\"/><path d=\"M3 13.500a2 2 0 0 1 2-2h22a2 2 0 0 1 2 2V25a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3z\" fill=\"currentColor\"/><path d=\"M5 11.500h22a2 2 0 0 1 2 2v.8a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v-.8a2 2 0 0 1 2-2z\" fill=\"#ffffff\" fill-opacity=\"0.3\"/><path d=\"M3 25v0a3 3 0 0 0 3 3h20a3 3 0 0 0 3-3v0l-.2-.8a3 3 0 0 1-2.800 2H6a3 3 0 0 1-2.800-2z\" fill=\"#000000\" fill-opacity=\"0.14\"/>",
  "font": "<path d=\"M8 3h11l7 7v17a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z\" fill=\"#8a6d5a\"/><path d=\"M6 26.5v.5a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-.5z\" fill=\"#000000\" fill-opacity=\"0.16\"/><path d=\"M19 8.5V10h7v-.2l-1.3-1.3z\" fill=\"#000000\" fill-opacity=\"0.14\"/><path d=\"M19 3l7 7h-5a2 2 0 0 1-2-2z\" fill=\"#ffffff\" fill-opacity=\"0.55\"/><g fill=\"#ffffff\"><path d=\"M10 24l4.5-11h2L21 24h-2l-1-2.5h-5L12 24zm3.7-4.2h3.6l-1.8-4.5z\"/></g>",
  "html": "<path d=\"M8 3h11l7 7v17a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z\" fill=\"#e9632b\"/><path d=\"M6 26.5v.5a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-.5z\" fill=\"#000000\" fill-opacity=\"0.16\"/><path d=\"M19 8.5V10h7v-.2l-1.3-1.3z\" fill=\"#000000\" fill-opacity=\"0.14\"/><path d=\"M19 3l7 7h-5a2 2 0 0 1-2-2z\" fill=\"#ffffff\" fill-opacity=\"0.55\"/><g fill=\"#ffffff\"><circle cx=\"16\" cy=\"19\" r=\"5.8\" fill=\"none\" stroke=\"#ffffff\" stroke-width=\"1.7\"/><path d=\"M10.4 19h11.2m-5.6-5.8a10 10 0 0 1 0 11.6m0-11.6a10 10 0 0 0 0 11.6\" fill=\"none\" stroke=\"#ffffff\" stroke-width=\"1.5\"/></g>",
  "image": "<path d=\"M8 3h11l7 7v17a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z\" fill=\"#0f9d8f\"/><path d=\"M6 26.5v.5a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-.5z\" fill=\"#000000\" fill-opacity=\"0.16\"/><path d=\"M19 8.5V10h7v-.2l-1.3-1.3z\" fill=\"#000000\" fill-opacity=\"0.14\"/><path d=\"M19 3l7 7h-5a2 2 0 0 1-2-2z\" fill=\"#ffffff\" fill-opacity=\"0.55\"/><g fill=\"#ffffff\"><circle cx=\"19.5\" cy=\"15.5\" r=\"2\"/><path d=\"M10 24l5-7 3.2 4 1.8-2.2 3 5.2z\"/></g>",
  "javascript": "<path d=\"M8 3h11l7 7v17a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z\" fill=\"#a77e00\"/><path d=\"M6 26.5v.5a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-.5z\" fill=\"#000000\" fill-opacity=\"0.16\"/><path d=\"M19 8.5V10h7v-.2l-1.3-1.3z\" fill=\"#000000\" fill-opacity=\"0.14\"/><path d=\"M19 3l7 7h-5a2 2 0 0 1-2-2z\" fill=\"#ffffff\" fill-opacity=\"0.55\"/><path d=\"M14 15.500v6a2.300 2.300 0 0 1-4 1.500\" fill=\"none\" stroke=\"#ffffff\" stroke-linecap=\"round\" stroke-linejoin=\"round\" stroke-width=\"2\"/><path d=\"M21.800 16.500a2.800 2.800 0 0 0-2.300-1.100c-1.500 0-2.500.8-2.500 2 0 2.800 5 1.700 5 4.400 0 1.300-1.100 2.200-2.600 2.200a3.400 3.400 0 0 1-2.600-1.200\" fill=\"none\" stroke=\"#ffffff\" stroke-linecap=\"round\" stroke-linejoin=\"round\" stroke-width=\"1.900\"/>",
  "json": "<path d=\"M8 3h11l7 7v17a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z\" fill=\"#5f7fa8\"/><path d=\"M6 26.5v.5a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-.5z\" fill=\"#000000\" fill-opacity=\"0.16\"/><path d=\"M19 8.5V10h7v-.2l-1.3-1.3z\" fill=\"#000000\" fill-opacity=\"0.14\"/><path d=\"M19 3l7 7h-5a2 2 0 0 1-2-2z\" fill=\"#ffffff\" fill-opacity=\"0.55\"/><g fill=\"#ffffff\"><path d=\"M13.5 13c-1.8 0-2 1.2-2 2.7s-.2 2.3-1.5 2.3c1.3 0 1.5.9 1.5 2.3s.2 2.7 2 2.7v-1.5c-.6 0-.7-.3-.7-1.5s-.2-2-1-2c.8 0 1-1 1-2s.1-1.5.7-1.5zm5 0v1.5c.6 0 .7.3.7 1.5s.2 2 1 2c-.8 0-1 1-1 2s-.1 1.5-.7 1.5V23c1.8 0 2-1.2 2-2.7s.2-2.3 1.5-2.3c-1.3 0-1.5-.9-1.5-2.3S20.3 13 18.5 13z\"/><circle cx=\"16\" cy=\"17\" r=\"1\"/><circle cx=\"16\" cy=\"21\" r=\"1\"/></g>",
  "key": "<path d=\"M8 3h11l7 7v17a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z\" fill=\"#a67a10\"/><path d=\"M6 26.5v.5a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-.5z\" fill=\"#000000\" fill-opacity=\"0.16\"/><path d=\"M19 8.5V10h7v-.2l-1.3-1.3z\" fill=\"#000000\" fill-opacity=\"0.14\"/><path d=\"M19 3l7 7h-5a2 2 0 0 1-2-2z\" fill=\"#ffffff\" fill-opacity=\"0.55\"/><g fill=\"#ffffff\"><circle cx=\"13.5\" cy=\"17.5\" r=\"3.5\"/><circle cx=\"13.5\" cy=\"17.5\" r=\"1.3\" fill=\"#c9981a\"/><path d=\"M16 20l5.5 5.5 1.5-1.5-1.5-1.5 1.5-1.5-1.5-1.5-1.5 1.5-2.5-2.5z\"/></g>",
  "log": "<path d=\"M8 3h11l7 7v17a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z\" fill=\"#7a828e\"/><path d=\"M6 26.5v.5a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-.5z\" fill=\"#000000\" fill-opacity=\"0.16\"/><path d=\"M19 8.5V10h7v-.2l-1.3-1.3z\" fill=\"#000000\" fill-opacity=\"0.14\"/><path d=\"M19 3l7 7h-5a2 2 0 0 1-2-2z\" fill=\"#ffffff\" fill-opacity=\"0.55\"/><g fill=\"#ffffff\"><path d=\"M10 14h1.5v2H10zm3 0h9v2h-9zm-3 4h1.5v2H10zm3 0h9v2h-9zm-3 4h1.5v2H10zm3 0h9v2h-9z\"/></g>",
  "markdown": "<path d=\"M8 3h11l7 7v17a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z\" fill=\"#4a6078\"/><path d=\"M6 26.5v.5a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-.5z\" fill=\"#000000\" fill-opacity=\"0.16\"/><path d=\"M19 8.5V10h7v-.2l-1.3-1.3z\" fill=\"#000000\" fill-opacity=\"0.14\"/><path d=\"M19 3l7 7h-5a2 2 0 0 1-2-2z\" fill=\"#ffffff\" fill-opacity=\"0.55\"/><path d=\"M10.4 23.500V15.500l2.800 3.700 2.800-3.700v8\" fill=\"none\" stroke=\"#ffffff\" stroke-linecap=\"round\" stroke-linejoin=\"round\" stroke-width=\"1.900\"/><path d=\"M20 15.500v5.500\" fill=\"none\" stroke=\"#ffffff\" stroke-linecap=\"round\" stroke-linejoin=\"round\" stroke-width=\"1.900\"/><path d=\"M17.600 20.300h4.800L20 23.800z\" fill=\"#ffffff\"/>",
  "model3d": "<path d=\"M8 3h11l7 7v17a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z\" fill=\"#8e5bd6\"/><path d=\"M6 26.5v.5a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-.5z\" fill=\"#000000\" fill-opacity=\"0.16\"/><path d=\"M19 8.5V10h7v-.2l-1.3-1.3z\" fill=\"#000000\" fill-opacity=\"0.14\"/><path d=\"M19 3l7 7h-5a2 2 0 0 1-2-2z\" fill=\"#ffffff\" fill-opacity=\"0.55\"/><g fill=\"#ffffff\"><path d=\"M16 12l6 3.5v7L16 26l-6-3.5v-7z\" fill=\"none\" stroke=\"#ffffff\" stroke-width=\"1.6\" stroke-linejoin=\"round\"/><path d=\"M10 15.5l6 3.5 6-3.5m-6 3.5V26\" fill=\"none\" stroke=\"#ffffff\" stroke-width=\"1.5\"/></g>",
  "package": "<path d=\"M8 3h11l7 7v17a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z\" fill=\"#a9794a\"/><path d=\"M6 26.5v.5a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-.5z\" fill=\"#000000\" fill-opacity=\"0.16\"/><path d=\"M19 8.5V10h7v-.2l-1.3-1.3z\" fill=\"#000000\" fill-opacity=\"0.14\"/><path d=\"M19 3l7 7h-5a2 2 0 0 1-2-2z\" fill=\"#ffffff\" fill-opacity=\"0.55\"/><g fill=\"#ffffff\"><path d=\"M10 16l6-3 6 3v7l-6 3-6-3z\" fill=\"none\" stroke=\"#ffffff\" stroke-width=\"1.6\" stroke-linejoin=\"round\"/><path d=\"M10 16l6 3 6-3m-6 3v7m-3-8.5 6-3\" fill=\"none\" stroke=\"#ffffff\" stroke-width=\"1.5\"/></g>",
  "pdf": "<path d=\"M8 3h11l7 7v17a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z\" fill=\"#e23c3c\"/><path d=\"M6 26.5v.5a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-.5z\" fill=\"#000000\" fill-opacity=\"0.16\"/><path d=\"M19 8.5V10h7v-.2l-1.3-1.3z\" fill=\"#000000\" fill-opacity=\"0.14\"/><path d=\"M19 3l7 7h-5a2 2 0 0 1-2-2z\" fill=\"#ffffff\" fill-opacity=\"0.55\"/><g fill=\"#ffffff\"><path d=\"M10 23v-9h2a2 2 0 0 1 0 4h-2m4.5 5v-9h1.2a2.5 2.5 0 0 1 2.5 2.5v4a2.5 2.5 0 0 1-2.5 2.5zm6 0v-9h3m-3 4.5H23\" fill=\"none\" stroke=\"#ffffff\" stroke-width=\"1.4\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/></g>",
  "presentation": "<path d=\"M8 3h11l7 7v17a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z\" fill=\"#e4572e\"/><path d=\"M6 26.5v.5a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-.5z\" fill=\"#000000\" fill-opacity=\"0.16\"/><path d=\"M19 8.5V10h7v-.2l-1.3-1.3z\" fill=\"#000000\" fill-opacity=\"0.14\"/><path d=\"M19 3l7 7h-5a2 2 0 0 1-2-2z\" fill=\"#ffffff\" fill-opacity=\"0.55\"/><g fill=\"#ffffff\"><rect x=\"10\" y=\"14\" width=\"12\" height=\"8\" rx=\"1\" fill=\"none\" stroke=\"#ffffff\" stroke-width=\"1.7\"/><path d=\"M12 20v-2h2v2m2 0v-4h2v4m-4 4h4m-2-2v2\" fill=\"none\" stroke=\"#ffffff\" stroke-width=\"1.6\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/></g>",
  "script": "<path d=\"M8 3h11l7 7v17a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z\" fill=\"#3d4a5c\"/><path d=\"M6 26.5v.5a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-.5z\" fill=\"#000000\" fill-opacity=\"0.16\"/><path d=\"M19 8.5V10h7v-.2l-1.3-1.3z\" fill=\"#000000\" fill-opacity=\"0.14\"/><path d=\"M19 3l7 7h-5a2 2 0 0 1-2-2z\" fill=\"#ffffff\" fill-opacity=\"0.55\"/><g fill=\"#ffffff\"><path d=\"M11 15l3 3-3 3 1.4 1.4L17 18l-4.6-4.4zm6 6.5h5v2h-5z\"/></g>",
  "spreadsheet": "<path d=\"M8 3h11l7 7v17a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z\" fill=\"#1e9e5a\"/><path d=\"M6 26.5v.5a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-.5z\" fill=\"#000000\" fill-opacity=\"0.16\"/><path d=\"M19 8.5V10h7v-.2l-1.3-1.3z\" fill=\"#000000\" fill-opacity=\"0.14\"/><path d=\"M19 3l7 7h-5a2 2 0 0 1-2-2z\" fill=\"#ffffff\" fill-opacity=\"0.55\"/><g fill=\"#ffffff\"><rect x=\"10\" y=\"14\" width=\"12\" height=\"10\" rx=\"1\" fill=\"none\" stroke=\"#ffffff\" stroke-width=\"1.7\"/><path d=\"M14 14v10m4-10v10m-8-6h12m-12 3h12\" fill=\"none\" stroke=\"#ffffff\" stroke-width=\"1.6\"/></g>",
  "subtitle": "<path d=\"M8 3h11l7 7v17a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z\" fill=\"#7d6a9e\"/><path d=\"M6 26.5v.5a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-.5z\" fill=\"#000000\" fill-opacity=\"0.16\"/><path d=\"M19 8.5V10h7v-.2l-1.3-1.3z\" fill=\"#000000\" fill-opacity=\"0.14\"/><path d=\"M19 3l7 7h-5a2 2 0 0 1-2-2z\" fill=\"#ffffff\" fill-opacity=\"0.55\"/><rect x=\"9.500\" y=\"14.500\" width=\"13\" height=\"9\" rx=\"2\" fill=\"#ffffff\"/><rect x=\"11.800\" y=\"17\" width=\"8.400\" height=\"1.600\" rx=\".8\" fill=\"#7d6a9e\"/><rect x=\"11.800\" y=\"20\" width=\"5.200\" height=\"1.600\" rx=\".8\" fill=\"#7d6a9e\"/>",
  "svg": "<path d=\"M8 3h11l7 7v17a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z\" fill=\"#e8702a\"/><path d=\"M6 26.5v.5a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-.5z\" fill=\"#000000\" fill-opacity=\"0.16\"/><path d=\"M19 8.5V10h7v-.2l-1.3-1.3z\" fill=\"#000000\" fill-opacity=\"0.14\"/><path d=\"M19 3l7 7h-5a2 2 0 0 1-2-2z\" fill=\"#ffffff\" fill-opacity=\"0.55\"/><path d=\"M12 24h5M20 14h-5\" fill=\"none\" stroke=\"#ffffff\" stroke-linecap=\"round\" stroke-linejoin=\"round\" stroke-width=\"1.250\" stroke-opacity=\"0.65\"/><circle cx=\"17.200\" cy=\"24\" r=\"1.300\" fill=\"#ffffff\"/><circle cx=\"14.800\" cy=\"14\" r=\"1.300\" fill=\"#ffffff\"/><path d=\"M11 24C18 24 14 14 21 14\" fill=\"none\" stroke=\"#ffffff\" stroke-linecap=\"round\" stroke-linejoin=\"round\" stroke-width=\"1.800\"/><rect x=\"9.500\" y=\"22.500\" width=\"3\" height=\"3\" rx=\".5\" fill=\"#ffffff\"/><rect x=\"19.500\" y=\"12.500\" width=\"3\" height=\"3\" rx=\".5\" fill=\"#ffffff\"/>",
  "text": "<path d=\"M8 3h11l7 7v17a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z\" fill=\"#5b7a9d\"/><path d=\"M6 26.5v.5a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-.5z\" fill=\"#000000\" fill-opacity=\"0.16\"/><path d=\"M19 8.5V10h7v-.2l-1.3-1.3z\" fill=\"#000000\" fill-opacity=\"0.14\"/><path d=\"M19 3l7 7h-5a2 2 0 0 1-2-2z\" fill=\"#ffffff\" fill-opacity=\"0.55\"/><g fill=\"#ffffff\"><path d=\"M10 15h12v2H10zm0 4h12v2H10zm0 4h8v2h-8z\"/></g>",
  "trash-folder": "<path d=\"M12.500 7.500V6a2 2 0 0 1 2-2h3a2 2 0 0 1 2 2v1.500\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.800\"/><path d=\"M7.500 10h17l-1.300 15.700a2.500 2.500 0 0 1-2.500 2.300h-9.400a2.500 2.500 0 0 1-2.500-2.300z\" fill=\"currentColor\"/><rect x=\"5\" y=\"7\" width=\"22\" height=\"3.800\" rx=\"1.900\" fill=\"currentColor\"/><rect x=\"5\" y=\"7\" width=\"22\" height=\"3.800\" rx=\"1.900\" fill=\"#000000\" fill-opacity=\"0.2\"/><rect x=\"11.400\" y=\"13.500\" width=\"1.900\" height=\"11\" rx=\".95\" fill=\"#ffffff\"/><rect x=\"15.050\" y=\"13.500\" width=\"1.900\" height=\"11\" rx=\".95\" fill=\"#ffffff\"/><rect x=\"18.700\" y=\"13.500\" width=\"1.900\" height=\"11\" rx=\".95\" fill=\"#ffffff\"/>",
  "video": "<path d=\"M8 3h11l7 7v17a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z\" fill=\"#7c4dff\"/><path d=\"M6 26.5v.5a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-.5z\" fill=\"#000000\" fill-opacity=\"0.16\"/><path d=\"M19 8.5V10h7v-.2l-1.3-1.3z\" fill=\"#000000\" fill-opacity=\"0.14\"/><path d=\"M19 3l7 7h-5a2 2 0 0 1-2-2z\" fill=\"#ffffff\" fill-opacity=\"0.55\"/><g fill=\"#ffffff\"><path d=\"M12 13.5a1 1 0 0 1 1.5-.9l9 5.5a1 1 0 0 1 0 1.8l-9 5.5a1 1 0 0 1-1.5-.9z\"/></g>",
  "word": "<path d=\"M8 3h11l7 7v17a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z\" fill=\"#2f6fde\"/><path d=\"M6 26.5v.5a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-.5z\" fill=\"#000000\" fill-opacity=\"0.16\"/><path d=\"M19 8.5V10h7v-.2l-1.3-1.3z\" fill=\"#000000\" fill-opacity=\"0.14\"/><path d=\"M19 3l7 7h-5a2 2 0 0 1-2-2z\" fill=\"#ffffff\" fill-opacity=\"0.55\"/><path d=\"M10.500 15.500l2.600 9 2.900-7.500 2.900 7.500 2.600-9\" fill=\"none\" stroke=\"#ffffff\" stroke-linecap=\"round\" stroke-linejoin=\"round\" stroke-width=\"2\"/>",
};
const FILE_ICON_EXTENSIONS = {
  "word": "doc docx docm dot dotx dotm odt ott rtf pages",
  "spreadsheet": "xls xlsx xlsm xltx xltm xlam xlsb ods ots numbers",
  "csv": "csv tsv",
  "presentation": "ppt pptx pptm potx potm ppsx odp otp key keynote",
  "markdown": "md markdown mdx",
  "text": "txt nfo",
  "html": "html htm xhtml",
  "css": "css scss sass less",
  "javascript": "js mjs cjs jsx ts tsx",
  "json": "json jsonl",
  "config": "yaml yml toml ini conf cfg env properties xml plist",
  "script": "sh bash zsh fish ps1 bat cmd",
  "code": "py rs go java c h cpp hpp cs rb php lua vue svelte swift kt kts dart scala r pl hs ex exs zig nim jl diff patch",
  "database": "db db3 sqlite sqlite3 mdb sql",
  "font": "ttf otf woff woff2",
  "ebook": "epub mobi azw azw3 cbz cbr cb7",
  "executable": "exe msi app appimage",
  "disk-image": "iso dmg img vhd vhdx vmdk",
  "package": "deb rpm apk pkg",
  "key": "pem crt cer key p12 pfx",
  "log": "log",
  "email": "eml msg mbox",
  "calendar": "ics",
  "subtitle": "srt vtt ass ssa sub",
};
const ICON_BY_EXTENSION = new Map(Object.entries(FILE_ICON_EXTENSIONS).flatMap(([icon, list]) => list.split(" ").map((extension) => [extension, icon])));
const FOLDER_ICON_NAMES = new Set(["folder", "archive-folder", "trash-folder", "folder-documents", "folder-photos", "folder-music", "folder-video", "folder-code", "folder-work", "folder-star", "folder-heart", "folder-archive", "folder-cloud"]);
// A file's own format decides its icon; its kind is the fallback for anything not listed above.
function fileIconName(entry) {
  if (entry.dir || !entry.name || entry.kind === "model3d" || entry.kind === "cad2d") return entry.kind;
  const dot = entry.name.lastIndexOf(".");
  return (dot > 0 && ICON_BY_EXTENSION.get(entry.name.slice(dot + 1).toLowerCase())) || entry.kind;
}

function typeIcon(kind) {
  const name = Object.hasOwn(FILE_ICONS, kind) ? kind : "file";
  return `<svg class="type-icon${FOLDER_ICON_NAMES.has(name) ? ` type-icon-folder type-icon-${name}` : ""}" viewBox="0 0 32 32" width="28" height="28" aria-hidden="true">${FILE_ICONS[name]}</svg>`;
}

const FOLDER_ICONS = {
  folder: { label: 'Folder', icon: 'folder' },
  documents: { label: 'Documents', icon: 'folder-documents' },
  photos: { label: 'Photos', icon: 'folder-photos' },
  music: { label: 'Music', icon: 'folder-music' },
  video: { label: 'Video', icon: 'folder-video' },
  code: { label: 'Code', icon: 'folder-code' },
  work: { label: 'Work', icon: 'folder-work' },
  star: { label: 'Star', icon: 'folder-star' },
  heart: { label: 'Heart', icon: 'folder-heart' },
  archive: { label: 'Archive', icon: 'folder-archive' },
  cloud: { label: 'Cloud', icon: 'folder-cloud' },
};
function folderIcon(icon) {
  const definition = Object.hasOwn(FOLDER_ICONS, icon) ? FOLDER_ICONS[icon] : FOLDER_ICONS.folder;
  return typeIcon(definition.icon);
}
function entryIcon(entry) {
  if (!entry.dir || !entry.folderAppearance || ['archive-folder', 'trash-folder'].includes(entry.kind)) return typeIcon(fileIconName(entry));
  const { color, icon } = entry.folderAppearance;
  const style = /^#[0-9a-f]{6}$/i.test(color || '') ? ` data-css="color:${color}"` : '';
  return `<span class="folder-custom-icon"${style}>${folderIcon(icon)}</span>`;
}
function customizableFolder(entry) {
  return entry.dir && !!entry.path && !inTrashPath(entry.path) && !['archive-folder', 'trash-folder'].includes(entry.kind) && !['.ownnas-archive', 'Archive'].includes(entry.path);
}
async function customizeFolders(entries) {
  const folders = entries.length ? entries : [{ path: state.path, name: state.path.split('/').pop(), dir: true, kind: 'folder' }];
  if (!folders.every(customizableFolder)) return;
  const appearance = await api(`/api/folder-appearance?path=${encodeURIComponent(folders[0].path)}`);
  const dialog = $('folder-appearance-dialog');
  let color = appearance?.color || '', icon = appearance?.icon || 'folder';
  $('folder-appearance-title').textContent = folders.length === 1 ? `Customize ${folders[0].name}` : `Customize ${folders.length} folders`;
  $('folder-appearance-icons').innerHTML = Object.entries(FOLDER_ICONS).map(([id, definition]) => `<button type="button" data-folder-icon="${id}" aria-label="${definition.label}" title="${definition.label}">${folderIcon(id)}<span>${definition.label}</span></button>`).join('');
  const colors = ['', '#eab308', '#f97316', '#ef4444', '#ec4899', '#a855f7', '#3b82f6', '#06b6d4', '#22c55e', '#94a3b8'];
  $('folder-appearance-colors').innerHTML = colors.map(value => `<button type="button" data-folder-color="${value}" aria-label="${value || 'Default color'}" title="${value || 'Default color'}"${value ? ` data-css="background:${value}"` : ''}>${value ? '' : '↺'}</button>`).join('');
  const paint = () => {
    $('folder-appearance-preview').innerHTML = `<span class="folder-custom-icon"${color ? ` data-css="color:${color}"` : ''}>${folderIcon(icon)}</span><span>${esc(folders.length === 1 ? folders[0].name : `${folders.length} folders`)}</span>`;
    $('folder-appearance-color').value = color || '#3b82f6';
    dialog.querySelectorAll('[data-folder-icon]').forEach(button => button.setAttribute('aria-pressed', String(button.dataset.folderIcon === icon)));
    dialog.querySelectorAll('[data-folder-color]').forEach(button => button.setAttribute('aria-pressed', String(button.dataset.folderColor === color)));
  };
  paint(); dialog.returnValue = ''; dialog.showModal();
  const choice = await new Promise(resolve => {
    const click = event => {
      const iconButton = event.target.closest('[data-folder-icon]');
      const colorButton = event.target.closest('[data-folder-color]');
      if (iconButton) icon = iconButton.dataset.folderIcon;
      if (colorButton) color = colorButton.dataset.folderColor;
      if (event.target.id === 'folder-appearance-reset') { icon = 'folder'; color = ''; }
      paint();
    };
    const input = () => { color = $('folder-appearance-color').value; paint(); };
    dialog.addEventListener('click', click); $('folder-appearance-color').addEventListener('input', input);
    dialog.addEventListener('close', () => {
      dialog.removeEventListener('click', click); $('folder-appearance-color').removeEventListener('input', input);
      resolve(dialog.returnValue === 'save' ? { color, icon } : null);
    }, { once: true });
  });
  if (!choice) return;
  await api('/api/folder-appearance', { method: 'POST', json: { paths: folders.map(folder => folder.path), ...choice } });
  await load(state.path, { keepPreview: true });
  toast('Folder appearance saved');
}

/// Sizes count in steps of 1024, as formatSize shows them (and as the server reads them).
const SIZE_POWERS = { "": 0, b: 0, byte: 0, bytes: 0, k: 1, kb: 1, kib: 1, m: 2, mb: 2, mib: 2, g: 3, gb: 3, gib: 3, t: 4, tb: 4, tib: 4 };

/// "500", "1.5GB", "100 mb" or "2g" in bytes; null when it cannot be read.
function parseSize(text) {
  const match = /^([\d.,]+)\s*([a-z]*)$/i.exec(String(text).trim());
  if (!match) return null;
  const number = Number(match[1].replace(",", "."));
  const power = SIZE_POWERS[match[2].toLowerCase()];
  if (!Number.isFinite(number) || number < 0 || power === undefined) return null;
  return Math.round(number * 1024 ** power);
}

/// `>X`, `>=X`, `<X`, `<=X`, `X..Y`, `X..` or `..Y`, as a range; null when it cannot be read.
function parseSizeRange(value) {
  const read = (text) => (text === "" ? null : parseSize(text));
  if (value.includes("..")) {
    const [low, high] = value.split("..", 2);
    const min = read(low), max = read(high);
    if ((low !== "" && min === null) || (high !== "" && max === null) || (min === null && max === null)) return null;
    return { min, max };
  }
  for (const [op, make] of [[">=", (n) => ({ min: n, max: null })], ["<=", (n) => ({ min: null, max: n })], [">", (n) => ({ min: n + 1, max: null })], ["<", (n) => (n > 0 ? { min: null, max: n - 1 } : { min: 1, max: 0 })]]) {
    if (value.startsWith(op)) {
      const n = parseSize(value.slice(op.length));
      return n === null ? null : make(n);
    }
  }
  return null;
}

/// The sizes in both ranges.
function sizeRangeAnd(a, b) {
  const pick = (x, y, f) => (x == null ? y : y == null ? x : f(x, y));
  return { min: pick(a.min, b.min, Math.max), max: pick(a.max, b.max, Math.min) };
}

const sizeRangeSet = (range) => range.min != null || range.max != null;
const inSizeRange = (size, range) => (range.min == null || size >= range.min) && (range.max == null || size <= range.max);
const isSizeTerm = (token) => token.slice(0, 5).toLowerCase() === "size:";

const isFormatTerm = (token) => token.slice(0, 4).toLowerCase() === "ext:";

/// Extensions that are the same format, as on the server (src/search_terms.rs).
const SAME_FORMAT = [["jpg", "jpeg"], ["tif", "tiff"], ["heic", "heif"], ["mpg", "mpeg"], ["aif", "aiff"], ["htm", "html"], ["yml", "yaml"], ["md", "markdown"]];

/// "pdf, .JPG *.tar.gz" as extensions, the other names of the same format with them; null when
/// something in it is no extension.
function readFormats(text) {
  const out = [];
  for (const part of text.split(/[,;\s]+/).filter(Boolean)) {
    const ext = part.replace(/^\*+/, "").replace(/^\.+/, "").toLowerCase();
    if (!/^[a-z0-9._+-]{1,20}$/.test(ext)) return null;
    out.push(...(SAME_FORMAT.find((same) => same.includes(ext)) || [ext]));
  }
  return [...new Set(out)];
}

const hasFormat = (name, formats) => !formats.length || formats.some((ext) => name.toLowerCase().endsWith(`.${ext}`));

/// Takes the size: and ext: terms out of a search, as the server does (src/search_terms.rs): the
/// words left, and the range and formats they set. One that cannot be read (yet: it may be half
/// typed) sets nothing.
function parseSearchTerms(raw) {
  const tokens = raw.trim().split(/\s+/).filter(Boolean);
  if (!tokens.some((token) => isSizeTerm(token) || isFormatTerm(token))) return { words: raw.trim(), size: { min: null, max: null }, formats: [] };
  const words = [];
  const formats = [];
  let size = { min: null, max: null };
  for (let i = 0; i < tokens.length; i += 1) {
    if (isFormatTerm(tokens[i])) {
      let list = tokens[i].slice(4);
      while ((!list || list.endsWith(",")) && i + 1 < tokens.length) list += tokens[++i];
      formats.push(...(readFormats(list) || []));
      continue;
    }
    if (!isSizeTerm(tokens[i])) { words.push(tokens[i]); continue; }
    let value = tokens[i].slice(5);
    if (!value && i + 1 < tokens.length) value = tokens[++i];
    const range = value ? parseSizeRange(value) : null;
    if (range) size = sizeRangeAnd(size, range);
  }
  return { words: words.join(" "), size, formats };
}

/// How the size filter's button shows a range: "≥ 500 MB", "≤ 2 GB" or "500 MB–2 GB".
function sizeRangeLabel(range) {
  if (range.min != null && range.max != null) return `${formatSize(range.min)}–${formatSize(range.max)}`;
  if (range.min != null) return `≥ ${formatSize(range.min)}`;
  if (range.max != null) return `≤ ${formatSize(range.max)}`;
  return "Size";
}

function sortedEntries() {
  const terms = parseSearchTerms(state.filter);
  const size = sizeRangeAnd(terms.size, state.sizeRange);
  const sized = sizeRangeSet(size);
  const formats = [...terms.formats, ...state.formats];
  const raw = terms.words;
  const lower = raw.toLowerCase();
  const tagQuery = lower.startsWith("tag:") ? lower.slice(4).trim() : "";
  const items = state.entries.filter((entry) => {
    // A size range leaves folders out, as a search by size does.
    if (sized && (entry.dir || !inSizeRange(entry.size || 0, size))) return false;
    if (formats.length && (entry.dir || !hasFormat(entry.name, formats))) return false;
    if (!raw) return true;
    if (tagQuery) {
      return (entry.tags || []).some((tag) => tag.toLowerCase() === tagQuery || tag.toLowerCase().includes(tagQuery));
    }
    if (entry.name.toLowerCase().includes(lower)) return true;
    return (entry.tags || []).some((tag) => tag.toLowerCase().includes(lower));
  });
  const factor = state.direction === "desc" ? -1 : 1;
  items.sort((a, b) => {
    if (a.dir !== b.dir) return a.dir ? -1 : 1;
    if (state.sort === "size") return (a.size - b.size) * factor;
    if (state.sort === "modified") return (a.modified - b.modified) * factor;
    if (state.sort === "created") return ((a.created || 0) - (b.created || 0)) * factor;
    if (state.sort === "type") return fileTypeLabel(a).localeCompare(fileTypeLabel(b), undefined, { numeric: true }) * factor || a.name.localeCompare(b.name);
    return a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: "base" }) * factor;
  });
  return items;
}

function fileTypeLabel(entry) {
  if (entry.dir) return "Folder";
  const labels = { image: "image", video: "video", audio: "audio", model3d: "3D model", cad2d: "CAD drawing", pdf: "document", text: "document", spreadsheet: "spreadsheet", archive: "archive", svg: "image" };
  const ext = entry.name.includes(".") ? entry.name.split(".").pop().toUpperCase() : "";
  return ext ? `${ext} ${labels[entry.kind] || "file"}` : "File";
}

function dateGroup(entry, now = new Date()) {
  if (!entry.modified) return "Unknown date";
  const midnight = new Date(now.getFullYear(), now.getMonth(), now.getDate());
  const date = new Date(entry.modified * 1000);
  const day = new Date(date.getFullYear(), date.getMonth(), date.getDate());
  const days = Math.round((midnight - day) / 86400000);
  if (days <= 0) return "Today";
  if (days === 1) return "Yesterday";
  if (days < 7) return "Previous 7 days";
  if (days < 30) return "Previous 30 days";
  return "Older";
}

function groupEntries(items) {
  if (state.groupBy === "none") return [{ label: "", items }];
  const groups = new Map();
  for (const entry of items) {
    const labels = state.groupBy === "type" ? [fileTypeLabel(entry)]
      : state.groupBy === "date" ? [dateGroup(entry)]
      : entry.tags?.length ? [...new Set(entry.tags)] : ["Untagged"];
    for (const label of labels) {
      if (!groups.has(label)) groups.set(label, []);
      groups.get(label).push(entry);
    }
  }
  const dates = ["Today", "Yesterday", "Previous 7 days", "Previous 30 days", "Older", "Unknown date"];
  return [...groups].sort(([a], [b]) => state.groupBy === "date" ? dates.indexOf(a) - dates.indexOf(b) : a.localeCompare(b, undefined, { numeric: true }))
    .map(([label, items]) => ({ label, items }));
}

function displayedEntries() {
  const seen = new Set();
  return groupEntries(sortedEntries()).flatMap((group) => state.collapsedGroups.has(`${state.groupBy}:${group.label}`) ? [] : group.items)
    .filter((entry) => !seen.has(entry.path) && seen.add(entry.path));
}

const DETAIL_COLUMNS = [["name", "Name"], ["size", "Size"], ["type", "Type"], ["modified", "Modified"], ["created", "Created"]];

function applyDetailWidths() {
  const [name, ...rest] = state.detailWidths;
  $("files").style.setProperty("--detail-columns", `minmax(${name}px, 1fr) ${rest.map((width) => `${width}px`).join(" ")} 40px`);
  $("files").style.setProperty("--detail-min-width", `${state.detailWidths.reduce((a, b) => a + b, 0) + 40}px`);
}

function detailHeader() {
  return `<div class="details-header" role="row">${DETAIL_COLUMNS.map(([key, label], i) => {
    const sort = state.sort === key ? (state.direction === "asc" ? "ascending" : "descending") : "none";
    return `<div class="detail-heading" role="columnheader" aria-sort="${sort}">
      <button type="button" data-detail-sort="${key}">${label}${sort === "none" ? "" : sort === "ascending" ? " ↑" : " ↓"}</button>
      <span class="detail-resize" data-detail-resize="${i}" role="separator" tabindex="0" aria-label="Resize ${label} column" aria-orientation="vertical" aria-valuemin="${i === 0 ? 180 : 72}" aria-valuemax="800" aria-valuenow="${state.detailWidths[i]}"></span>
    </div>`;
  }).join("")}<span role="columnheader" aria-label="Actions"></span></div>`;
}

function renderCrumbs() {
  const nav = $("crumbs");
  const parts = state.path ? state.path.split("/") : [];
  const root = state.me.rootName || "Library";
  let html = `<button type="button" data-go="">${esc(root)}</button>`;
  let walked = "";
  parts.forEach((part, index) => {
    walked = walked ? `${walked}/${part}` : part;
    const current = index === parts.length - 1 ? ' aria-current="page"' : "";
    html += `<span class="muted">/</span><button type="button" data-go="${esc(walked)}" title="${esc(specialFolderLabel(part))}"${current}>${esc(specialFolderLabel(part))}</button>`;
  });
  html += `<button type="button" class="crumbs-edit" data-edit-path title="Type or paste a path (${commandLabel("L")})" aria-label="Type or paste a path">${PATH_EDIT_ICON}</button>`;
  nav.innerHTML = html;
}

const PATH_EDIT_ICON = '<svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M10.5 2.5l3 3L6 13H3v-3z"/><path d="M9 4l3 3"/></svg>';

/// The path as text, as in a file explorer's address bar: select it to copy, or type or paste a
/// path ("Fotos/library/2016/") and press Enter to go there.
function editPath() {
  const nav = $("crumbs");
  if (nav.querySelector(".crumbs-input")) return;
  const input = document.createElement("input");
  input.type = "text";
  input.className = "crumbs-input";
  input.spellcheck = false;
  input.autocomplete = "off";
  input.setAttribute("autocapitalize", "off");
  input.setAttribute("aria-label", "Folder path");
  input.placeholder = "Type or paste a path, such as Photos/2016/";
  const shown = location.hash.startsWith("#/") || !location.hash ? state.path : "";
  input.value = shown ? `${shown}/` : "";
  nav.replaceChildren(input);
  nav.classList.add("is-editing");
  input.focus();
  input.select();
  let done = false;
  const finish = () => {
    if (done) return;
    done = true;
    nav.classList.remove("is-editing");
    renderCrumbs();
  };
  input.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      event.preventDefault();
      finish();
      $("files").focus({ preventScroll: true });
    } else if (event.key === "Enter") {
      event.preventDefault();
      const typed = input.value;
      input.disabled = true;
      goToTypedPath(typed)
        .then((ok) => {
          if (ok) finish();
          else {
            input.disabled = false;
            input.focus();
          }
        })
        .catch((err) => {
          input.disabled = false;
          input.focus();
          toast(err.message, true);
        });
    }
  });
  input.addEventListener("blur", () => {
    if (!input.disabled) finish();
  });
}

/// A typed or pasted path as a library path: slashes either way, with or without the leading
/// or trailing one, "." and "..", the library's name in front, or a link to an OwnNAS folder.
function typedPathCandidates(text) {
  let value = String(text || "").trim().replace(/^["'](.*)["']$/, "$1").trim();
  if (/^https?:\/\//i.test(value)) {
    try {
      value = new URL(value).hash || "";
    } catch {}
  }
  if (value.startsWith("#")) {
    value = value.slice(1);
    try {
      value = value.split("/").map(decodeURIComponent).join("/");
    } catch {}
  }
  const parts = [];
  for (const part of value.replace(/\\/g, "/").split("/")) {
    if (!part || part === ".") continue;
    if (part === "..") parts.pop();
    else parts.push(part);
  }
  const path = parts.join("/");
  const candidates = [path];
  const root = state.me.rootName || "Library";
  if (parts.length && parts[0] === root) candidates.push(parts.slice(1).join("/"));
  return candidates;
}

/// Opens the folder at a typed path; for a file, its folder with the file selected.
async function goToTypedPath(text) {
  const hidden = state.hidden ? "&hidden=1" : "";
  for (const path of typedPathCandidates(text)) {
    try {
      await api(`/api/list?path=${encodeURIComponent(path)}${hidden}`);
      await go(path);
      return true;
    } catch {}
    if (!path) continue;
    const parent = parentPath(path);
    const name = path.slice(parent ? parent.length + 1 : 0);
    try {
      const data = await api(`/api/list?path=${encodeURIComponent(parent)}&hidden=1`);
      const entry = (data.entries || []).find((item) => item.name === name);
      if (entry) {
        state.reveal = entry.path;
        if (parent === state.path) await load(parent);
        else await go(parent);
        return true;
      }
    } catch {}
  }
  toast(`There is no folder or file at "${String(text).trim()}"`, true);
  return false;
}

function specialFolderLabel(name) {
  if (name === ".ownnas-trash" || name === "Trash") return "Trash";
  if (name === ".ownnas-archive" || name === "Archive") return "Archive";
  return name;
}

function inTrashPath(path) {
  return path === ".ownnas-trash"
    || path.startsWith(".ownnas-trash/")
    || path === "Trash"
    || path.startsWith("Trash/");
}

function renderFiles() {
  const host = $("files");
  host.className = `files ${state.view}${state.groupBy !== "none" ? " grouped" : ""}`;
  host.setAttribute("role", state.view === "list" ? "table" : "region");
  if (state.view === "columns") {
    $("empty").hidden = true;
    renderColumns();
    updateSelectionSummary();
    return;
  }
  ++columnGeneration;
  applyDetailWidths();
  const items = sortedEntries();
  // Until the first listing arrives an empty list means "not loaded yet", not "empty folder".
  $("empty").hidden = items.length !== 0 || !state.listed;
  $("empty").textContent = state.entries.length === 0 ? "This folder is empty." : "Nothing matches in this folder.";
  const banner = $("banner");
  if (banner) {
    banner.hidden = !state.truncated;
    banner.textContent = state.truncated ? `Showing the first ${state.entries.length} of ${state.total} items.` : "";
  }
  const renderCard = (entry) => {
    const modelThumb = entry.kind === "model3d"
      ? `<span class="model-thumbnail" data-model-path="${esc(entry.path)}" data-model-name="${esc(entry.name)}" data-model-modified="${entry.modified}" data-model-size="${entry.size}"><span class="glyph kind-model3d" aria-hidden="true">${typeIcon("model3d")}</span></span>`
      : null;
    const thumb = modelThumb || (entry.thumb
      ? `<img alt="" loading="lazy" src="/api/thumb?path=${encodeURIComponent(entry.path)}&v=${entry.modified}">`
      : entry.kind === "svg"
        ? `<img alt="" loading="lazy" src="/api/raw?path=${encodeURIComponent(entry.path)}">`
        : `<span class="glyph kind-${esc(entry.kind)}" aria-hidden="true">${entryIcon(entry)}</span>`);
    const selected = state.selected.has(entry.path);
    const cut = state.clipboard && state.clipboard.mode === "cut" && state.clipboard.items.some((item) => !item.remote && item.path === entry.path);
    const archiveFolder = entry.kind === "archive-folder";
    const trashFolder = entry.kind === "trash-folder";
    const mediaCard = ["image", "svg", "video", "model3d"].includes(entry.kind);
    const displayName = archiveFolder ? "Archive" : trashFolder ? "Trash" : entry.name;
    const badge = archiveFolder
      ? `<span class="badge">Archive</span>`
      : trashFolder
        ? `<span class="badge trash">Trash</span>`
        : "";
    const cachedSize = entry.dir
      ? (state.folderSizes.get(entry.path)
        || (entry.measuredSize != null
          ? { bytes: entry.measuredSize, truncated: !!entry.measuredTruncated }
          : null))
      : null;
    const sub = trashFolder
      ? "OwnNAS trash"
      : archiveFolder
        ? "OwnNAS archive"
        : entry.original
          ? `From ${esc(entry.original)}`
          : entry.dir
            ? esc(folderSubText(entry, cachedSize))
            : esc(formatSize(entry.size, false));
    const createdLabel = formatDateShort(entry.created || entry.modified);
    const modifiedLabel = formatDateShort(entry.modified);
    const dates = (!trashFolder && !archiveFolder && (createdLabel || modifiedLabel))
      ? `<div class="meta-dates">
          ${createdLabel ? `<span title="Created ${esc(formatDate(entry.created || entry.modified))}">Created ${esc(createdLabel)}</span>` : ""}
          ${modifiedLabel ? `<span title="Modified ${esc(formatDate(entry.modified))}">Modified ${esc(modifiedLabel)}</span>` : ""}
        </div>`
      : "";
    const lock = entry.protected
      ? `<svg class="protected-mark" viewBox="0 0 16 16" width="12" height="12" role="img" aria-label="Protected from deletion"><title>${entry.protected === "inside" ? "In a folder protected from deletion" : "Protected from deletion"}</title><path d="${ICON_LOCK}" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>`
      : "";
    const historyMark = entry.history
      ? `<svg class="protected-mark history-mark" viewBox="0 0 16 16" width="12" height="12" role="img" aria-label="Keeps its history"><title>Keeps its history (right-click: History…)</title><path d="${MENU_ICONS.history}" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>`
      : "";
    const lockAndShare = lock + historyMark + agentMark(entry);
    const tags = entry.tags || [];
    const shownTags = tags.slice(0, 3);
    const tagStack = shownTags.length
      ? `<div class="tag-stack">${shownTags.map((tag) => {
          const color = tagColor(tag);
          return `<button type="button" class="tag-badge" data-filter-tag="${esc(tag)}" title="${esc(tag)}" data-css="--tag-bg:${color}">${esc(tagInitials(tag))}</button>`;
        }).join("")}${tags.length > 3 ? `<span class="tag-badge more-tags" title="${esc(tags.slice(3).join(", "))}">+${tags.length - 3}</span>` : ""}</div>`
      : "";
    if (state.view === "list") {
      return `<article class="card details-row${selected ? " selected" : ""}${cut ? " cut" : ""}" role="row" data-path="${esc(entry.path)}" data-dir="${entry.dir ? "1" : "0"}" aria-selected="${selected ? "true" : "false"}">
        <div class="detail-name" role="cell"><div class="thumb">${thumb}</div><span class="name" title="${esc(entry.path)}">${esc(displayName)}</span>${lockAndShare}</div>
        <div class="sub detail-size" role="cell">${sub}</div>
        <div class="detail-cell" role="cell">${esc(fileTypeLabel(entry))}</div>
        <div class="detail-cell" role="cell" title="${esc(formatDate(entry.modified))}">${esc(modifiedLabel || "—")}</div>
        <div class="detail-cell" role="cell" title="${entry.created ? esc(formatDate(entry.created)) : ""}">${esc(entry.created ? formatDateShort(entry.created) : "—")}</div>
        <div role="cell"><button class="more" type="button" data-menu-for="${esc(entry.path)}" aria-label="Actions for ${esc(displayName)}">···</button></div>
      </article>`;
    }
    return `<article class="card${selected ? " selected" : ""}${cut ? " cut" : ""}${archiveFolder ? " archive-folder" : ""}${trashFolder ? " trash-folder" : ""}${mediaCard ? " media-card" : ""}" data-path="${esc(entry.path)}" data-dir="${entry.dir ? "1" : "0"}" aria-selected="${selected ? "true" : "false"}">
      <div class="thumb">${thumb}${badge}${tagStack}</div>
      <div class="card-body">
        <div class="name" title="${esc(entry.path)}">${lockAndShare}${esc(displayName)}</div>
        <div class="sub" title="${entry.original ? esc(entry.original) : ""}">${sub}</div>
        ${dates}
      </div>
      <button class="more" type="button" data-menu-for="${esc(entry.path)}" aria-label="Actions for ${esc(displayName)}">···</button>
    </article>`;
  };
  host.innerHTML = (state.view === "list" ? detailHeader() : "") + groupEntries(items).map((group) => {
    if (!group.label) return group.items.map(renderCard).join("");
    const key = `${state.groupBy}:${group.label}`;
    const collapsed = state.collapsedGroups.has(key);
    return `<section class="file-group" ${state.view === "list" ? 'role="rowgroup"' : ""}>
      <button class="file-group-heading" type="button" data-file-group="${esc(key)}" aria-expanded="${!collapsed}"><span aria-hidden="true">${collapsed ? "▸" : "▾"}</span> ${esc(group.label)} <span class="muted">${group.items.length}</span></button>
      <div class="file-group-items" ${collapsed ? "hidden" : ""}>${collapsed ? "" : group.items.map(renderCard).join("")}</div>
    </section>`;
  }).join("");
  host.querySelectorAll("img").forEach((img) => {
    img.addEventListener("error", () => {
      const wrap = document.createElement("span");
      wrap.className = "glyph kind-file";
      wrap.setAttribute("aria-hidden", "true");
      wrap.innerHTML = typeIcon("file");
      img.replaceWith(wrap);
    });
  });
  host.querySelectorAll(".card").forEach(card => { card.draggable = !!state.me && !state.me.readonly; });
  observeModelThumbnails(host);
  updateSelectionSummary();
}

async function load(path, options = {}) {
  if (!options.keepPreview && state.editor && state.editor.dirty) {
    if (!window.confirm("You have unsaved edits. Discard them?")) return;
    state.editor.dirty = false;
  }
  const gen = ++loadGen;
  const loading = beginFilesLoading();
  try {
    await showListing(path, options, gen);
  } finally {
    endFilesLoading(loading);
  }
}

async function showListing(path, options, gen) {
  const hidden = state.hidden ? "&hidden=1" : "";
  const data = await api(`/api/list?path=${encodeURIComponent(path)}${hidden}`);
  if (gen !== loadGen) return;
  state.listed = true;
  const changedFolder = state.path !== (data.path || "");
  if (changedFolder || options.resetSearch) resetSearch();
  state.path = data.path || "";
  state.entries = data.entries || [];
  state.note = data.note || null;
  state.historyOf = data.historyOf || null;
  state.truncated = !!data.truncated;
  state.total = data.total || state.entries.length;
  if (data.rootName) state.me.rootName = data.rootName;
  if (options.keepSelection && !changedFolder) {
    // A refresh: what is still there stays selected.
    const present = new Set(state.entries.map((entry) => entry.path));
    state.selected = new Set([...state.selected].filter((path) => present.has(path)));
    if (!present.has(state.anchor)) state.anchor = "";
    if (!present.has(state.focus)) state.focus = "";
  } else {
    state.selected = new Set();
    state.anchor = "";
    state.focus = "";
  }
  if (!options.keepPreview) closePreview(true);
  renderCrumbs();
  syncUndo();
  renderFolderNote();
  renderFiles();
  refreshStorage().catch(() => {});
  refreshAgentMarks().catch(() => {});
  if (changedFolder) document.querySelector(".explorer-content").scrollTop = 0;
  $("zip-link").href = `/api/zip?path=${encodeURIComponent(state.path)}`;
  syncBookmarkBtn();
  $("empty-trash-btn").hidden = !(state.me && !state.me.readonly && inTrashPath(state.path));
  scheduleFolderSizes();
  refreshFolderTotals();
  // An item to show selected once its folder is in (from the search's "open the folder").
  const reveal = state.reveal;
  state.reveal = "";
  if (reveal && parentPath(reveal) === state.path && findEntry(reveal)) {
    selectOnly(reveal);
    scrollSelectedIntoView(reveal);
  }
}

/// How long a load runs before it shows "Loading…", so quick ones don't flash it.
const LOADING_DELAY = 180;

function loadingPill(label) {
  const pill = document.createElement("span");
  pill.className = "loading-pill";
  const spinner = document.createElement("span");
  spinner.className = "spinner";
  spinner.setAttribute("aria-hidden", "true");
  pill.append(spinner, label);
  return pill;
}

/// A place for "Loading…", to put where content is on its way. It stays empty (and
/// silent) for a moment; whatever replaces it once the content is in cancels it.
function loadingStatus(label = "Loading…") {
  const status = document.createElement("div");
  status.className = "loading-status";
  status.setAttribute("role", "status");
  status.setAttribute("aria-live", "polite");
  setTimeout(() => { if (status.isConnected) status.append(loadingPill(label)); }, LOADING_DELAY);
  return status;
}

/// A load of the files starts: "Loading…" over them if it takes a moment. A newer load
/// takes over the indicator (one already showing stays up, without a flicker).
function beginFilesLoading() {
  const token = ++loadingToken;
  clearTimeout(loadingTimer);
  if (!$("files-loading").firstChild) {
    loadingTimer = setTimeout(() => { if (token === loadingToken) showFilesLoading(true); }, LOADING_DELAY);
  }
  return token;
}

/// The load is done (or failed): unless a newer one took over, the indicator goes.
function endFilesLoading(token) {
  if (token !== loadingToken) return;
  clearTimeout(loadingTimer);
  showFilesLoading(false);
}

/// While a folder loads: a spinner over the files, and the folder being left dimmed.
function showFilesLoading(on) {
  const status = $("files-loading");
  if (on !== !!status.firstChild) status.replaceChildren(...(on ? [loadingPill("Loading…")] : []));
  $("files").classList.toggle("is-loading", on);
  $("files").setAttribute("aria-busy", on ? "true" : "false");
  if (on) $("empty").hidden = true;
}

function applyFolderSize(path, info) {
  const card = [...$("files").querySelectorAll('.card[data-dir="1"]')]
    .find((el) => el.dataset.path === path);
  if (!card) return;
  const sub = card.querySelector(".sub");
  if (!sub) return;
  const text = sub.textContent || "";
  if (text === "OwnNAS trash" || text === "OwnNAS archive" || text.startsWith("From ")) return;
  const entry = state.entries.find((item) => item.path === path);
  sub.textContent = folderSubText(entry, info);
  sub.title = [folderItemsTitle(entry), info && info.truncated ? "Size count stopped early" : ""].filter(Boolean).join("; ");
  if (entry) {
    entry.size = (info && info.bytes) || 0;
    entry.measuredSize = (info && info.bytes) || 0;
    entry.measuredTruncated = !!(info && info.truncated);
  }
  if (state.selected.has(path)) updateSelectionSummary();
}

// The status bar's "In all": files, folders and bytes at every level inside the open folder,
// from the server's index (shown only when it knows the folder).
async function refreshFolderTotals() {
  const path = state.path;
  if (state.folderTotals && state.folderTotals.path !== path) state.folderTotals = null;
  try {
    const usage = await api(`/api/usage?path=${encodeURIComponent(path)}&slow=1`);
    if (state.path !== path) return;
    state.folderTotals = usage.allFiles == null ? null : { path, files: usage.allFiles, folders: usage.allFolders, bytes: usage.bytes || 0, truncated: !!usage.truncated };
  } catch {
    if (state.path === path) state.folderTotals = null;
  }
  updateSelectionSummary();
}

function scheduleFolderSizes() {
  const gen = ++state.folderSizeGen;
  const folders = state.entries.filter((entry) => {
    if (!entry.dir) return false;
    if (entry.kind === "archive-folder" || entry.kind === "trash-folder") return false;
    return true;
  });
  (async () => {
    for (const entry of folders) {
      if (gen !== state.folderSizeGen) return;
      if (entry.measuredSize != null) {
        const info = {
          bytes: entry.measuredSize,
          truncated: !!entry.measuredTruncated,
          files: 0,
        };
        state.folderSizes.set(entry.path, info);
        applyFolderSize(entry.path, info);
        continue;
      }
      // Stamp mismatch or never measured — drop any stale memory cache and scan.
      state.folderSizes.delete(entry.path);
      applyFolderSize(entry.path, null);
      try {
        const usage = await api(`/api/usage?path=${encodeURIComponent(entry.path)}&slow=1`);
        if (gen !== state.folderSizeGen) return;
        const info = {
          bytes: usage.bytes || 0,
          truncated: !!usage.truncated,
          files: usage.files || 0,
        };
        state.folderSizes.set(entry.path, info);
        entry.measuredSize = info.bytes;
        entry.measuredTruncated = info.truncated;
        applyFolderSize(entry.path, info);
        if (!usage.cached) await sleep(150);
      } catch {
        // Leave the placeholder; another pass can retry later.
      }
      if (gen !== state.folderSizeGen) return;
    }
  })();
}

function syncBookmarkBtn() {
  const marked = state.bookmarks.includes(state.path);
  const btn = $("bookmark-btn");
  const label = marked ? "Remove bookmark" : "Bookmark this folder";
  btn.title = label;
  btn.setAttribute("aria-label", label);
  btn.setAttribute("aria-pressed", marked ? "true" : "false");
}

async function go(path) {
  closeLibrary();
  closeSettings();
  const next = pathToHash(path);
  if (location.hash !== next) location.hash = next;
  else await load(path, { resetSearch: true });
}

function findEntry(path) {
  return state.entries.find((entry) => entry.path === path) || columnEntries.get(path);
}

const IMAGE_CONVERT_FORMATS = [
  ["jpeg", "JPEG"],
  ["png", "PNG"],
  ["webp", "WebP"],
  ["gif", "GIF"],
  ["bmp", "BMP"],
  ["tiff", "TIFF"],
];
// What the server can unpack (src/archives.rs `extractable`).
function isExtractable(entry) {
  if (!entry || entry.dir) return false;
  const name = String(entry.name || "").toLowerCase();
  if (/\.(zip|cbz|tar|tgz|tbz2?|txz|7z|cb7|rar|cbr|iso)$/.test(name)) return true;
  return /[^.]\.(gz|bz2|xz)$/.test(name);
}

const COMPRESS_FORMATS = [
  ["zip", "ZIP"],
  ["tar", "TAR"],
  ["tar.gz", "TAR.GZ"],
  ["tar.xz", "TAR.XZ"],
];

function closeMenuSub() {
  const sub = $("menu-sub");
  if (sub) sub.hidden = true;
  state.menuSub = "";
}

function closeMenu() {
  closeMenuSub();
  $("menu").hidden = true;
}

function positionMenuSub(anchorButton) {
  const menu = $("menu");
  const sub = $("menu-sub");
  sub.style.left = "0";
  sub.style.top = "0";
  sub.hidden = false;
  sub.scrollTop = 0;
  const menuRect = menu.getBoundingClientRect();
  const anchorRect = anchorButton.getBoundingClientRect();
  const subRect = sub.getBoundingClientRect();
  let left = menuRect.right + 6;
  let top = anchorRect.top;
  if (left + subRect.width > window.innerWidth - 8) {
    left = menuRect.left - subRect.width - 6;
  }
  if (top + subRect.height > window.innerHeight - 8) {
    top = Math.max(8, window.innerHeight - subRect.height - 8);
  }
  sub.style.left = `${Math.max(8, left)}px`;
  sub.style.top = `${Math.max(8, top)}px`;
}

// Icons for menu entries, by their action (16×16, drawn with strokes).
const ICON_FOLDER = "M1.5 4.5h4l1.2 1.5H14.5v7.5a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1v-8a1 1 0 0 1 1-1z";
const ICON_FILE = "M4.5 2.5h5L12.5 5.5V13a1 1 0 0 1-1 1h-7a1 1 0 0 1-1-1V3.5a1 1 0 0 1 1-1z M9.5 2.5V5.5H12.5";
const ICON_COPY = "M5.5 5.5h7a.5.5 0 0 1 .5.5v7a.5.5 0 0 1-.5.5h-7a.5.5 0 0 1-.5-.5v-7a.5.5 0 0 1 .5-.5z M3.5 10.5H3a.5.5 0 0 1-.5-.5V3a.5.5 0 0 1 .5-.5h7a.5.5 0 0 1 .5.5v.5";
const ICON_TRASH = "M2.5 4.5h11 M6 4.5V3a.5.5 0 0 1 .5-.5h3a.5.5 0 0 1 .5.5v1.5 M4 4.5l.7 9a1 1 0 0 0 1 .9h4.6a1 1 0 0 0 1-.9l.7-9 M6.75 7v4.5 M9.25 7v4.5";
const ICON_OPEN = "M9 2.5h4.5V7 M13.5 2.5 7.5 8.5 M11.5 9.5v3a1 1 0 0 1-1 1h-7a1 1 0 0 1-1-1v-7a1 1 0 0 1 1-1h3";
const ICON_TERMINAL = "M2.5 3h11a1 1 0 0 1 1 1v8a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1z M4.5 6.5l2 1.5-2 1.5 M8 10h3";
const ICON_RENAME = "M10.5 2.5l3 3-8 8H2.5v-3z M9 4l3 3";
const ICON_SCISSORS = "M4.5 10.5a2 2 0 1 1 0 4a2 2 0 1 1 0-4z M11.5 10.5a2 2 0 1 1 0 4a2 2 0 1 1 0-4z M5.9 11 11 2.5 M10.1 11 5 2.5";
const ICON_ROTATE = "M13 8a5 5 0 1 1-1.5-3.55 M13.5 2.5v2.5H11";
const ICON_ARCHIVE = "M2.5 3.5h11v3h-11z M3.5 6.5v6a1 1 0 0 0 1 1h7a1 1 0 0 0 1-1v-6 M6.5 9h3";
const ICON_CONVERT = "M2.5 5.5h10 M10 3l2.5 2.5L10 8 M13.5 10.5h-10 M6 8l-2.5 2.5L6 13";
const ICON_GRID = "M2.5 2.5h4.5v4.5H2.5z M9 2.5h4.5v4.5H9z M2.5 9h4.5v4.5H2.5z M9 9h4.5v4.5H9z";
const ICON_LOCK = "M4.75 7V5.25a3.25 3.25 0 0 1 6.5 0V7 M3.5 7h9v7h-9z M8 9.75v1.5";

const MENU_ICONS = {
  open: ICON_OPEN,
  refresh: "M13 8a5 5 0 1 1-1.46-3.54 M13 2.5v2.5h-2.5",
  popout: ICON_OPEN,
  download: "M8 2.5v8 M5 8l3 3 3-3 M2.5 12.5v1a1 1 0 0 0 1 1h9a1 1 0 0 0 1-1v-1",
  finder: "M6.5 3h-3a1 1 0 0 0-1 1v8.5a1 1 0 0 0 1 1h8.5a1 1 0 0 0 1-1v-3 M9 2.5h4.5V7 M13.5 2.5L7.5 8.5",
  downloadZip: "M4 2.5h5.5L13.5 6v7.5a1 1 0 0 1-1 1h-8.5a1 1 0 0 1-1-1v-10a1 1 0 0 1 1-1z M9.5 2.5V6H13.5 M7 4.5v1 M7 6.5v1 M7 8.5v1 M6 10.5h2v2H6z",
  upload: "M8 11.5V3.5 M5 6l3-3 3 3 M2.5 12.5v1a1 1 0 0 0 1 1h9a1 1 0 0 0 1-1v-1",
  uploadFolder: `${ICON_FOLDER} M8 12V7.5 M5.75 9.25 8 7l2.25 2.25`,
  uploadsLog: "M3 8.5 6.5 12 13 4",
  mkdir: `${ICON_FOLDER} M8 8v5 M5.5 10.5H10.5`,
  folderWith: `${ICON_FOLDER} M8 8v5 M5.5 10.5H10.5`,
  newfile: `${ICON_FILE} M8 8v4 M6 10h4`,
  describeFolder: "M3 4.5h10 M3 8h10 M3 11.5h6",
  history: "M2.75 8a5.25 5.25 0 1 0 1.54-3.71 M2.5 2.75v2h2 M8 5v3.25l2 1.25",
  keepHistory: "M2.75 8a5.25 5.25 0 1 0 1.54-3.71 M2.5 2.75v2h2 M8 5v3.25l2 1.25",
  addReadme: "M4 2.5h5.5l2.5 2.5v8.5H4z M6 8h4 M6 10.5h4",
  folderAppearance: "M8 2a6 6 0 1 0 0 12c1 0 1.5-.6 1.5-1.4 0-.9-.8-1.1-.8-2 0-.8.7-1.3 1.6-1.3H12a2.5 2.5 0 0 0 2.5-2.5C14.5 4.3 11.6 2 8 2z M5 7.5h.01 M7 4.75h.01 M10 5h.01",
  protect: ICON_LOCK,
  protectMenu: ICON_LOCK,
  agentShare: "M11.5 2.5a2 2 0 1 1 0 4a2 2 0 1 1 0-4z M4.5 6a2 2 0 1 1 0 4a2 2 0 1 1 0-4z M11.5 9.5a2 2 0 1 1 0 4a2 2 0 1 1 0-4z M6.3 7.1l3.4-1.7 M6.3 8.9l3.4 1.7",
  agentAccess: "M8 1.75 13.5 4v4c0 3-2.4 5.3-5.5 6.25C4.9 13.3 2.5 11 2.5 8V4z M6 8l1.5 1.5L10.5 6.5",
  unprotect: "M4.75 7V5.25a3.25 3.25 0 0 1 6.3-1.1 M3.5 7h9v7h-9z M8 9.75v1.5",
  search: "M7 2.75a4.25 4.25 0 1 1 0 8.5a4.25 4.25 0 1 1 0-8.5z M10.25 10.25 13.5 13.5",
  library: "M2.5 2.5h3v11h-3z M6.5 2.5h3v11h-3z M10.5 3.5l3 1v9l-3-1z",
  gallery: "M2.5 3h11a1 1 0 0 1 1 1v8a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1z M1.5 10.5l3.5-3.5 3 3 2-2 4.5 4 M10.5 5.5h.01",
  workspace: "M2 3.5h5v4H2z M9 3.5h5v4H9z M2 9.5h5v4H2z M9 9.5h5v4H9z",
  newWorkspace: "M2 3.5h5v4H2z M9 3.5h5v4H9z M2 9.5h5v4H2z M11.5 9.5v4 M9.5 11.5h4",
  findSimilar: "M7 2.75a4.25 4.25 0 1 1 0 8.5a4.25 4.25 0 1 1 0-8.5z M10.25 10.25 13.5 13.5 M5.5 7h3 M7 5.5v3",
  addToAlbum: "M1.5 4.5h9a1 1 0 0 1 1 1v7a1 1 0 0 1-1 1h-8a1 1 0 0 1-1-1z M3.5 2.5h9.5a1 1 0 0 1 1 1V10 M6 7v4 M4 9h4",
  lowQuality: "M2.5 2.5h11v11h-11z M2.5 10.5l3-3 2.5 2.5 M9 9l1.5-1.5 3 3 M10.5 4.5l1 1 M11.5 4.5l-1 1",
  album: "M1.5 4.5h9a1 1 0 0 1 1 1v7a1 1 0 0 1-1 1h-8a1 1 0 0 1-1-1z M3.5 2.5h9.5a1 1 0 0 1 1 1V10 M1.5 11l2.75-2.75 2 2 1.5-1.5 2.75 2.75",
  newAlbum: "M1.5 4.5h9a1 1 0 0 1 1 1v7a1 1 0 0 1-1 1h-8a1 1 0 0 1-1-1z M3.5 2.5h9.5a1 1 0 0 1 1 1V10 M6 7v4 M4 9h4",
  removeFromAlbum: "M1.5 4.5h9a1 1 0 0 1 1 1v7a1 1 0 0 1-1 1h-8a1 1 0 0 1-1-1z M3.5 2.5h9.5a1 1 0 0 1 1 1V10 M4 9h4",
  cover: "M2.5 3h11a1 1 0 0 1 1 1v8a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1z M1.5 10.5l3.5-3.5 3 3 2-2 4.5 4 M10.5 5.5h.01",
  check: "M3 8.5l3 3 7-7",
  bookmark: "M4 2.5h8v11l-4-2.5-4 2.5z",
  usage: `${ICON_FOLDER} M4.5 9.25h7v2.5h-7z M4.75 10.5h3.75`,
  reindex: `${ICON_FOLDER} M10.5 9.5a2.25 2.25 0 1 1-.66-1.6 M10.5 7.25v1.5H9`,
  versions: "M2.75 8a5.25 5.25 0 1 0 1.54-3.71 M2.5 2.75v2h2 M8 5v3.25l2 1.25",
  duplicates: "M2.5 3.5h6v6h-6z M7.5 6.5h6v6h-6z",
  activity: "M8 2.5a5.5 5.5 0 1 1 0 11a5.5 5.5 0 1 1 0-11z M8 5v3.25L10.25 10",
  toggleHidden: "M1.5 8s2.5-4.5 6.5-4.5S14.5 8 14.5 8s-2.5 4.5-6.5 4.5S1.5 8 1.5 8z M8 6a2 2 0 1 1 0 4a2 2 0 1 1 0-4z",
  terminal: ICON_TERMINAL,
  "new-here": ICON_TERMINAL,
  duplicate: "M2.5 2.5h7v7h-7z M6.5 6.5v7h7v-7h-3 M10 9v3 M8.5 10.5h3",
  terminals: ICON_GRID,
  overview: ICON_GRID,
  emptyTrash: ICON_TRASH,
  delete: ICON_TRASH,
  deleteBlock: `${ICON_TRASH} M10.5 10.5l4 4 M14.5 10.5l-4 4`,
  resize: "M2.5 6.5v-4h4 M2.5 2.5l4.5 4.5 M13.5 9.5v4h-4 M13.5 13.5L9 9",
  photoDate: "M2.5 3.5h11v10h-11z M2.5 6.5h11 M5.5 2v3 M10.5 2v3 M5 9h1.5 M8.25 9h1.5 M5 11.25h1.5",
  convertVideo: "M2.5 4h7a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1h-7a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1z M10.5 7l4-2v6l-4-2",
  paste: "M5.5 3h-1a1 1 0 0 0-1 1v9.5a1 1 0 0 0 1 1h7a1 1 0 0 0 1-1V4a1 1 0 0 0-1-1h-1 M6 2h4v2H6z",
  restore: "M3 8a5 5 0 1 0 1.5-3.55 M2.5 2.5v2.5H5",
  copy: ICON_COPY,
  cut: ICON_SCISSORS,
  move: "M1.5 8h8 M7 5.5 9.5 8 7 10.5 M11.5 3h2a1 1 0 0 1 1 1v8a1 1 0 0 1-1 1h-2",
  bulkTag: "M2.5 2.5h5.2l6 6-5.2 5.2-6-6z M5.25 5.25h.01",
  convertMenu: ICON_CONVERT,
  convert: ICON_CONVERT,
  pdfMenu: `${ICON_FILE} M6 8.5h4 M6 11h4`,
  pdfMerge: "M2.5 2.5h5v7h-5z M8.5 6.5h5v7h-5z M6 11.5h2.5",
  pdfExtract: `${ICON_FILE} M8 7.5v4.5 M6 10l2 2 2-2`,
  pdfSplit: ICON_SCISSORS,
  pdfRotate: ICON_ROTATE,
  compressMenu: ICON_ARCHIVE,
  compress: ICON_ARCHIVE,
  extract: `${ICON_ARCHIVE} M8 1.5v4 M6.3 3.8 8 5.5l1.7-1.7`,
  extractHere: `${ICON_ARCHIVE} M8 1.5v4 M6.3 3.8 8 5.5l1.7-1.7`,
  rename: ICON_RENAME,
  folder: ICON_FOLDER,
  edited: `${ICON_FILE} M6 8.5h4 M6 11h2.5`,
  changes: "M5 3.5a1.5 1.5 0 1 1 0 .01 M5 12.5a1.5 1.5 0 1 1 0 .01 M11 5.5a1.5 1.5 0 1 1 0 .01 M5 5v6 M11 7a3 3 0 0 1-3 3H5",
  hide: "M2 2l12 12 M6.5 3.7A6.6 6.6 0 0 1 8 3.5c4 0 6.5 4.5 6.5 4.5a11 11 0 0 1-1.7 2.2 M4.2 5.2A11 11 0 0 0 1.5 8s2.5 4.5 6.5 4.5a6 6 0 0 0 2.6-.6",
  close: "M4 4l8 8 M12 4l-8 8",
  playFolder: "M6 12.25V3.5l7-1.5v8.75 M4.25 10.5a1.75 1.75 0 1 1 0 3.5a1.75 1.75 0 1 1 0-3.5z M11.25 9a1.75 1.75 0 1 1 0 3.5a1.75 1.75 0 1 1 0-3.5z",
  playSongs: "M5 3.5v9l7.5-4.5z",
  playPlaylist: "M2.5 4h8 M2.5 8h8 M2.5 12h4 M9.5 10v4.5l3.5-2.25z",
  shuffleFolder: "M2 4.5h2.5c3 0 4 7 7 7H14 M2 11.5h2.5c1.3 0 2.2-1.3 3-2.8 M9.6 6.3c.7-1 1.4-1.8 2-1.8H14 M12 2.5l2 2-2 2 M12 9.5l2 2-2 2",
  shufflePlaylist: "M2 4.5h2.5c3 0 4 7 7 7H14 M2 11.5h2.5c1.3 0 2.2-1.3 3-2.8 M9.6 6.3c.7-1 1.4-1.8 2-1.8H14 M12 2.5l2 2-2 2 M12 9.5l2 2-2 2",
  queueSongs: "M2.5 4h8 M2.5 8h8 M2.5 12h5 M12 9.5v5 M9.5 12h5",
  queuePlaylist: "M2.5 4h8 M2.5 8h8 M2.5 12h5 M12 9.5v5 M9.5 12h5",
};

function isPlaylistFile(entry) {
  return /\.(m3u8?|pls|xspf)$/i.test(entry.name);
}

/// The music actions of the right-click menu.
async function playMusic(action, entries) {
  const player = await music();
  const one = entries.length === 1 ? entries[0] : null;
  if (action === "playFolder" || action === "shuffleFolder") {
    await player.playFolder(one && one.dir ? one.path : state.path, { shuffled: action === "shuffleFolder" });
  } else if (action === "playSongs") {
    // One song plays on into the rest of its folder, as a music player would.
    const songs = entries.length === 1 ? state.entries.filter((entry) => !entry.dir && entry.kind === "audio") : entries;
    player.playSongs(songs, Math.max(0, songs.findIndex((entry) => entry.path === entries[0].path)));
  } else if (action === "queueSongs") {
    player.addToQueue(entries);
  } else if (one) {
    await player.playPlaylist(one.path, { shuffled: action === "shufflePlaylist", append: action === "queuePlaylist" });
  }
}

function menuIcon(name) {
  const path = MENU_ICONS[name] || "M8 7.25a.75.75 0 1 1 0 1.5a.75.75 0 1 1 0-1.5z";
  const icon = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  icon.setAttribute("class", "menu-icon");
  icon.setAttribute("viewBox", "0 0 16 16");
  icon.setAttribute("width", "16");
  icon.setAttribute("height", "16");
  icon.setAttribute("aria-hidden", "true");
  icon.innerHTML = `<path d="${path}" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>`;
  return icon;
}

/// Gives every entry of a menu its icon and sorts the entries alphabetically. The heading stays
/// on top and actions that remove things (in red) stay last, apart from the rest.
function decorateMenu(menu) {
  const label = menu.querySelector(":scope > .menu-label");
  const items = [...menu.querySelectorAll(":scope > button")];
  for (const item of items) {
    if (item.querySelector(".menu-icon")) continue;
    const action = item.dataset.menu || item.dataset.tabAction || "";
    item.prepend(menuIcon(action));
  }
  // Menus whose order means something (a list of choices) keep it.
  if (menu.dataset.keepOrder) return;
  const byName = (a, b) => a.textContent.trim().localeCompare(b.textContent.trim(), undefined, { numeric: true, sensitivity: "base" });
  const safe = items.filter((item) => !item.classList.contains("danger")).sort(byName);
  const risky = items.filter((item) => item.classList.contains("danger")).sort(byName);
  menu.replaceChildren(...[label, ...safe, ...risky].filter(Boolean));
}

function openMenuSub(kind, anchorButton) {
  let buttons = [];
  if (kind === "protect") {
    buttons = [
      `<div class="menu-label">Protect from deletion</div>`,
      `<button type="button" data-menu="protect" data-format="self">Only the folder itself</button>`,
      `<button type="button" data-menu="protect" data-format="contents">The folder and everything in it</button>`,
    ];
  } else if (kind === "pdf") {
    buttons = [
      `<div class="menu-label">PDF</div>`,
      `<button type="button" data-menu="pdfExtract">Extract pages…</button>`,
      `<button type="button" data-menu="pdfSplit">Split into pages</button>`,
      `<button type="button" data-menu="pdfRotate">Rotate…</button>`,
    ];
  } else {
    const title = kind === "convert" ? "Convert to" : "Compress to";
    const formats = kind === "convert" ? IMAGE_CONVERT_FORMATS : COMPRESS_FORMATS;
    const action = kind === "convert" ? "convert" : "compress";
    buttons = [`<div class="menu-label">${title}</div>`];
    for (const [format, label] of formats) {
      buttons.push(
        `<button type="button" data-menu="${action}" data-format="${esc(format)}">${esc(label)}</button>`,
      );
    }
  }
  $("menu-sub").innerHTML = buttons.join("");
  decorateMenu($("menu-sub"));
  state.menuSub = kind;
  positionMenuSub(anchorButton);
}

function parentPath(path) {
  const index = path.lastIndexOf("/");
  return index === -1 ? "" : path.slice(0, index);
}

function selectedEntries() {
  return [...state.selected].map(findEntry).filter(Boolean);
}

function entryKnownBytes(entry) {
  if (!entry) return null;
  if (!entry.dir) return entry.size || 0;
  if (entry.kind === "archive-folder" || entry.kind === "trash-folder") return null;
  const cached = state.folderSizes.get(entry.path);
  if (cached) return cached.bytes || 0;
  if (entry.measuredSize != null) return entry.measuredSize;
  return null;
}

function updateSelectionSummary() {
  const visible = sortedEntries().length;
  const itemCount = !state.listed ? "Loading…" : `${visible} ${visible === 1 ? "item" : "items"}`;
  const folderTotal = state.truncated ? state.total : state.entries.length;
  let summary = visible === folderTotal ? itemCount : `${itemCount} of ${folderTotal}`;
  if (state.listed && visible) {
    const shown = sortedEntries();
    const folders = shown.filter((entry) => entry.dir).length;
    const files = shown.length - folders;
    if (folders && files) summary += ` (${folders.toLocaleString()} ${folders === 1 ? "folder" : "folders"}, ${files.toLocaleString()} ${files === 1 ? "file" : "files"})`;
  }
  $("folder-summary").textContent = summary;
  const totals = state.folderTotals && state.folderTotals.path === state.path ? state.folderTotals : null;
  const totalsEl = $("folder-totals");
  if (totalsEl) {
    totalsEl.hidden = !totals;
    if (totals) {
      const part = (n, one, many) => `${n.toLocaleString()} ${n === 1 ? one : many}`;
      totalsEl.textContent = `In all: ${part(totals.files, "file", "files")}, ${part(totals.folders, "folder", "folders")} · ${formatSize(totals.bytes, false)}${totals.truncated ? "+" : ""}`;
      totalsEl.title = "Everything inside this folder, at every level (hidden items left out of the counts)";
    }
  }
  const el = $("selection-summary");
  if (!el) return;
  const entries = selectedEntries();
  if (!entries.length) {
    el.hidden = true;
    el.textContent = "";
    return;
  }
  let total = 0;
  let unknown = 0;
  for (const entry of entries) {
    const bytes = entryKnownBytes(entry);
    if (bytes == null) unknown += 1;
    else total += bytes;
  }
  const count = entries.length === 1 ? "1 selected" : `${entries.length} selected`;
  let text = `${count} · ${formatSize(total, false)}`;
  if (unknown) {
    text += unknown === entries.length ? " · sizing…" : " · partial";
  }
  el.hidden = false;
  el.textContent = text;
}

function paintSelection() {
  document.querySelectorAll("#files .card, #files [data-column-entry]").forEach((card) => {
    const selected = state.selected.has(card.dataset.path || card.dataset.columnEntry);
    card.classList.toggle("selected", selected);
    card.setAttribute("aria-selected", selected ? "true" : "false");
    const cut = state.clipboard && state.clipboard.mode === "cut" && state.clipboard.items.some((item) => !item.remote && item.path === (card.dataset.path || card.dataset.columnEntry));
    card.classList.toggle("cut", !!cut);
  });
  updateSelectionSummary();
}

function selectOnly(path) {
  state.selected = new Set([path]);
  state.anchor = path;
  state.focus = path;
  paintSelection();
}

function toggleSelected(path) {
  if (state.selected.has(path)) state.selected.delete(path);
  else state.selected.add(path);
  state.anchor = path;
  state.focus = path;
  paintSelection();
}

function selectRange(path) {
  const items = displayedEntries();
  const from = items.findIndex((entry) => entry.path === (state.anchor || path));
  const to = items.findIndex((entry) => entry.path === path);
  if (from < 0 || to < 0) {
    selectOnly(path);
    return;
  }
  const [start, end] = from < to ? [from, to] : [to, from];
  state.selected = new Set(items.slice(start, end + 1).map((entry) => entry.path));
  state.focus = path;
  paintSelection();
}

function gridColumnCount() {
  const cards = [...document.querySelectorAll("#files .card")];
  if (cards.length < 2 || state.view === "list") return 1;
  const top = cards[0].getBoundingClientRect().top;
  let cols = 1;
  for (let i = 1; i < cards.length; i += 1) {
    if (Math.abs(cards[i].getBoundingClientRect().top - top) > 2) break;
    cols += 1;
  }
  return Math.max(1, cols);
}

function scrollSelectedIntoView(path) {
  const card = document.querySelector(`#files .card[data-path="${CSS.escape(path)}"]`);
  if (card) card.scrollIntoView({ block: "nearest", inline: "nearest" });
}

function moveSelection(deltaX, deltaY, extend) {
  const items = displayedEntries();
  if (!items.length) return;
  let index = items.findIndex((entry) => entry.path === state.focus);
  if (index < 0) index = items.findIndex((entry) => entry.path === state.anchor);
  if (index < 0) {
    for (let i = items.length - 1; i >= 0; i -= 1) {
      if (state.selected.has(items[i].path)) { index = i; break; }
    }
  }
  let next = index < 0 ? 0 : Math.max(0, Math.min(items.length - 1, index + deltaX + deltaY));
  if (index >= 0 && state.view !== "list") {
    const origin = document.querySelector(`#files .card[data-path="${CSS.escape(items[index].path)}"]`);
    if (origin) {
      const bounds = origin.getBoundingClientRect();
      const x = bounds.left + bounds.width / 2;
      const y = bounds.top + bounds.height / 2;
      let best = Infinity;
      next = index;
      items.forEach((entry, i) => {
        if (i === index) return;
        const card = document.querySelector(`#files .card[data-path="${CSS.escape(entry.path)}"]`);
        if (!card) return;
        const rect = card.getBoundingClientRect();
        const dx = rect.left + rect.width / 2 - x;
        const dy = rect.top + rect.height / 2 - y;
        const forward = deltaX ? dx * deltaX : dy * deltaY;
        if (forward <= 2) return;
        const sideways = Math.abs(deltaX ? dy : dx);
        const score = forward + sideways * 3;
        if (score < best) { best = score; next = i; }
      });
    }
  }
  const entry = items[next];
  if (extend) selectRange(entry.path);
  else selectOnly(entry.path);
  scrollSelectedIntoView(entry.path);
  if (!$("preview").hidden && !entry.dir) openEntry(entry).catch((err) => toast(err.message, true));
}

function renderClipboard() {
  const box = $("clipboard");
  const clip = state.clipboard;
  if (!clip || !clip.items.length) {
    box.hidden = true;
    return;
  }
  const verb = clip.mode === "cut" ? "Moving" : "Copying";
  const from = clip.items[0].remote ? ` from ${clip.items[0].remote}` : "";
  $("clipboard-title").textContent = clip.items.length === 1 ? `${verb} 1 item${from}` : `${verb} ${clip.items.length} items${from}`;
  $("clipboard-list").innerHTML = clip.items.map((item) => `<li>${esc(item.name)}</li>`).join("");
  $("clipboard-paste").hidden = !(state.me && !state.me.readonly);
  box.hidden = false;
}

function setClipboard(mode, entries) {
  if (!entries.length) return;
  state.clipboard = {
    mode,
    // `remote`: the rclone remote an item is on ("" in the library).
    items: entries.map((entry) => ({ path: entry.path, name: entry.name, dir: !!entry.dir, remote: entry.remote || "" })),
  };
  renderClipboard();
  paintSelection();
}

function clearClipboard() {
  state.clipboard = null;
  renderClipboard();
  paintSelection();
}

/// Pastes the clipboard into a folder of a remote, or (`remote` "") of the library, when a remote
/// is on either side: the server copies through rclone in the background, followed in the jobs
/// panel, where it can be stopped.
async function pasteToPlace(dest) {
  const clip = state.clipboard;
  if (!clip || !clip.items.length) return;
  const answer = await api("/api/remotes/transfer", {
    method: "POST",
    json: { mode: clip.mode === "cut" ? "move" : "copy", items: clip.items.map((item) => ({ remote: item.remote || "", path: item.path })), dest },
  });
  if (!answer.id) {
    toast(answer.message || "Already in this folder");
    return;
  }
  // As in the library, a paste empties the clipboard.
  state.clipboard = null;
  renderClipboard();
  paintSelection();
  remotesApi?.repaint();
  trackRemoteTransfer(answer.id);
}

const trackedTransfers = new Set();

function transferPlace(remote, path) {
  if (!remote) return `“${path ? path.split("/").pop() : (state.me?.rootName || "Library")}”`;
  return `${remote}:${path ? `/${path}` : ""}`;
}

/// Shows a copy to or from a remote in the jobs panel until it finishes, then shows the folders
/// again.
function trackRemoteTransfer(id) {
  if (trackedTransfers.has(id)) return;
  trackedTransfers.add(id);
  const jobId = `remote-${id}`;
  const stop = () => {
    api("/api/remotes/transfers/stop", { method: "POST", json: { id } }).catch((err) => toast(err.message, true));
  };
  const tick = async () => {
    let transfer;
    try {
      transfer = (await api("/api/remotes/transfers")).transfers.find((item) => item.id === id);
    } catch {
      setTimeout(tick, 3000);
      return;
    }
    if (!transfer) {
      removeJob(jobId);
      trackedTransfers.delete(id);
      return;
    }
    const where = transferPlace(transfer.destRemote, transfer.destPath);
    const count = transfer.items === 1 ? "1 item" : `${transfer.items} items`;
    if (transfer.state === "running") {
      const fraction = transfer.totalBytes ? Math.min(1, transfer.bytes / transfer.totalBytes) : 0;
      const stats = [
        transfer.totalBytes ? `${formatSize(transfer.bytes)} of ${formatSize(transfer.totalBytes)}` : "",
        transfer.speed > 0 ? `${formatSize(Math.round(transfer.speed))}/s` : "",
        transfer.items > 1 ? `item ${Math.min(transfer.done + 1, transfer.items)} of ${transfer.items}` : "",
      ].filter(Boolean).join(" · ");
      upsertJob(jobId, {
        title: `${transfer.mode === "move" ? "Moving" : "Copying"} ${count} to ${where}`,
        detail: transfer.current,
        stats,
        percent: ((transfer.done + fraction) / transfer.items) * 100,
        cancelable: true,
        onCancel: stop,
      });
      setTimeout(tick, 800);
      return;
    }
    removeJob(jobId);
    trackedTransfers.delete(id);
    const verb = transfer.mode === "move" ? "Moved" : "Copied";
    if (transfer.state === "done") toast(`${verb} ${count} to ${where}`);
    else if (transfer.state === "stopped") toast(`Stopped: ${transfer.done} of ${transfer.items} ${transfer.mode === "move" ? "moved" : "copied"}`);
    else toast(transfer.error || "The copy failed", true);
    if (remotesOpen()) remotesApi?.refresh();
    else if (state.me) {
      invalidateFolderSizes();
      load(state.path).catch((err) => toast(err.message, true));
    }
  };
  tick();
}

/// Copies to or from remotes still running (after the page was loaded again, say).
function resumeRemoteTransfers() {
  api("/api/remotes/transfers")
    .then((data) => data.transfers.filter((item) => item.state === "running").forEach((item) => trackRemoteTransfer(item.id)))
    .catch(() => {});
}

/// The context menu with another view's own entries (Remotes'): `html` is its buttons, and
/// `onAction(action, button)` runs the one chosen.
function openCustomMenu(x, y, html, onAction) {
  closeMenuSub();
  state.menuHandler = onAction;
  const menu = $("menu");
  menu.innerHTML = html;
  decorateMenu(menu);
  menu.hidden = false;
  menu.scrollTop = 0;
  const rect = menu.getBoundingClientRect();
  menu.style.left = `${Math.max(8, Math.min(x, window.innerWidth - rect.width - 8))}px`;
  menu.style.top = `${Math.max(8, Math.min(y, window.innerHeight - rect.height - 8))}px`;
}

const FINDER_KEY = "ownnas-finder-links";

/// A Mac (not an iPhone or iPad, which can say they are one).
function onMac() {
  return IS_MAC && !/iphone|ipad/i.test(navigator.userAgent) && navigator.maxTouchPoints < 2;
}

/// Whether this browser offers to open places in Finder, through OwnNAS for Mac (Settings → Appearance).
function finderLinks() {
  if (!onMac()) return false;
  try { return localStorage.getItem(FINDER_KEY) !== "0"; } catch { return true; }
}

function finderButton(dir) {
  if (!finderLinks() || !state.me?.serverId) return [];
  return [`<button type="button" data-menu="finder" title="Through the OwnNAS app on this Mac">${dir ? "Open folder in Finder" : "Show in Finder"}</button>`];
}

/// Hands a path to OwnNAS for Mac, which shows it in Finder. A page can't know whether the app is
/// there: when nothing takes the focus from the page (the browser's question, or Finder), it says
/// what is needed.
function openInFinder(path) {
  const query = Object.entries({ server: state.me.serverId, address: location.origin, user: state.me.username, path })
    .map(([name, value]) => `${name}=${encodeURIComponent(value)}`).join("&");
  let answered = false;
  const left = () => { answered = true; };
  window.addEventListener("blur", left, { once: true });
  location.href = `ownnas://open?${query}`;
  setTimeout(() => {
    window.removeEventListener("blur", left);
    if (!answered && document.hasFocus()) toast("If nothing opened: this needs OwnNAS for Mac (0.9.35 or later), signed in to this server. Settings → Appearance can hide this entry.", true);
  }, 3000);
}

function openSelectionMenu(x, y, pasteInto) {
  state.menuHandler = null;
  const entries = selectedEntries();
  const write = state.me && !state.me.readonly;
  const clip = state.clipboard && state.clipboard.items.length;
  // Empty-space menu: folder actions. Selection menu needs at least one item.
  if (!entries.length && !write && !state.me) return;
  state.menuEntries = entries;
  state.pasteInto = pasteInto;
  const one = entries.length === 1 ? entries[0] : null;
  const allInTrash = entries.length > 0 && entries.every((entry) => inTrashPath(entry.path));
  const inTrash = inTrashPath(state.path);
  const bookmarked = state.bookmarks.includes(state.path);
  const buttons = [];
  if (entries.length) {
    buttons.push(`<div class="menu-label">${entries.length === 1 ? esc(entries[0].name) : `${entries.length} items`}</div>`);
  } else {
    buttons.push(`<div class="menu-label">${esc(state.path || "Library")}</div>`);
  }
  if (!entries.length) {
    if (write) {
      buttons.push(`<button type="button" data-menu="mkdir">New folder</button>`);
      buttons.push(`<button type="button" data-menu="newfile">New file…</button>`);
      buttons.push(`<button type="button" data-menu="upload">Upload files…</button>`);
      buttons.push(`<button type="button" data-menu="uploadFolder">Upload folder…</button>`);
      buttons.push(`<button type="button" data-menu="uploadsLog">Recent uploads…</button>`);
    }
    if (write && customizableFolder({ path: state.path, dir: true, kind: 'folder' })) buttons.push('<button type="button" data-menu="folderAppearance">Customize folder…</button>');
    if (write && customizableFolder({ path: state.path, dir: true, kind: 'folder' })) buttons.push('<button type="button" data-menu="describeFolder">Describe this folder…</button>');
    if (state.historyOf) buttons.push('<button type="button" data-menu="history">History…</button>');
    else if (write && customizableFolder({ path: state.path, dir: true, kind: 'folder' })) buttons.push('<button type="button" data-menu="keepHistory">Keep history…</button>');
    if (write && !inTrash && !folderReadme()) buttons.push('<button type="button" data-menu="addReadme" title="A README.md page shown at the top of the folder, for people and AI agents">Add a README</button>');
    if (state.me && state.me.admin && state.workspaceCount && state.path && !inTrash) buttons.push(`<button type="button" data-menu="showFolderInWorkspace">Show this folder in workspace…</button>`);
    if (write && !inTrash) buttons.push(`<button type="button" data-menu="sortFolder" title="Into sub-folders by date, kind, extension…">Sort into folders…</button>`);
    if (!inTrash) buttons.push(...finderButton(true));
    buttons.push(`<button type="button" data-menu="downloadZip">Download folder zip</button>`);
    buttons.push(`<button type="button" data-menu="search">Search…</button>`);
    buttons.push(`<button type="button" data-menu="library">Library</button>`);
    buttons.push(`<button type="button" data-menu="gallery">Gallery</button>`);
    buttons.push(`<button type="button" data-menu="playFolder">Play music in this folder</button>`);
    if (write) {
      buttons.push(`<button type="button" data-menu="bookmark">${bookmarked ? "Remove bookmark" : "Bookmark this folder"}</button>`);
    }
    buttons.push(`<button type="button" data-menu="usage">Folder size</button>`);
    buttons.push(`<button type="button" data-menu="reindex">Reindex this folder</button>`);
    buttons.push(`<button type="button" data-menu="duplicates">Find duplicates…</button>`);
    buttons.push(`<button type="button" data-menu="nearDuplicates" title="Burst shots, resized or re-saved copies">Find photos that look alike…</button>`);
    buttons.push(`<button type="button" data-menu="tidy" title="Largest files, empty folders, photo dates, comparing with another folder">Tidy up…</button>`);
    buttons.push(`<button type="button" data-menu="activity">Activity</button>`);
    buttons.push(`<button type="button" data-menu="toggleHidden">${state.hidden ? "Hide dotfiles" : "Show hidden files"}</button>`);
    if (state.me && state.me.terminal && !inTrash) {
      buttons.push(`<button type="button" data-menu="terminal">Open terminal here</button>`);
      buttons.push(...agentButtons());
      buttons.push(`<button type="button" data-menu="terminals">Terminals</button>`);
    }
    if (write && inTrash) {
      buttons.push(`<button type="button" data-menu="emptyTrash" class="danger">Empty Trash</button>`);
    }
    if (write && clip) buttons.push(`<button type="button" data-menu="paste">Paste</button>`);
  } else {
    if (one) buttons.push(`<button type="button" data-menu="open">Open</button>`);
    if (one && !allInTrash) buttons.push(...finderButton(one.dir));
    if (one && one.dir && state.me && state.me.terminal && !allInTrash) {
      buttons.push(`<button type="button" data-menu="terminal">Open terminal here</button>`);
      buttons.push(...agentButtons());
    }
    if (one && one.dir) buttons.push(`<button type="button" data-menu="reindex">Reindex</button>`);
    if (one && one.dir && !allInTrash) {
      buttons.push(`<button type="button" data-menu="playFolder">Play music</button>`);
      buttons.push(`<button type="button" data-menu="shuffleFolder">Shuffle music</button>`);
    }
    if (entries.length && entries.every((entry) => !entry.dir && entry.kind === "audio")) {
      buttons.push(`<button type="button" data-menu="playSongs">Play</button>`);
      buttons.push(`<button type="button" data-menu="queueSongs">Add to queue</button>`);
    }
    if (one && !one.dir && isPlaylistFile(one)) {
      buttons.push(`<button type="button" data-menu="playPlaylist">Play playlist</button>`);
      buttons.push(`<button type="button" data-menu="shufflePlaylist">Shuffle playlist</button>`);
      buttons.push(`<button type="button" data-menu="queuePlaylist">Add to queue</button>`);
    }
    if (one && !one.dir) buttons.push(`<button type="button" data-menu="versions">Versions…</button>`);
    if (one && canFindSimilar(one)) buttons.push(`<button type="button" data-menu="findSimilar">Find similar photos</button>`);
    if (write && entries.every(customizableFolder)) buttons.push(`<button type="button" data-menu="folderAppearance">${entries.length === 1 ? 'Customize folder…' : 'Customize folders…'}</button>`);
    if (write && one && customizableFolder(one)) buttons.push(`<button type="button" data-menu="describeFolder">Describe this folder…</button>`);
    if (one && one.dir && one.history) buttons.push(`<button type="button" data-menu="history">History…</button>`);
    else if (write && one && customizableFolder(one) && !state.historyOf) buttons.push(`<button type="button" data-menu="keepHistory">Keep history…</button>`);
    if (write && entries.length && !allInTrash) {
      if (entries.every((entry) => entry.protected === "self" || entry.protected === "contents")) {
        buttons.push(`<button type="button" data-menu="unprotect">Allow deletion</button>`);
      } else if (entries.some((entry) => entry.dir)) {
        buttons.push(`<button type="button" class="menu-has-sub" data-menu="protectMenu">Protect from deletion</button>`);
      } else {
        buttons.push(`<button type="button" data-menu="protect">Protect from deletion</button>`);
      }
    }
    if (entries.length) buttons.push(`<button type="button" data-menu="download">Download</button>`);
    if (write && allInTrash) buttons.push(`<button type="button" data-menu="restore">Restore</button>`);
    if (entries.length) buttons.push(`<button type="button" data-menu="copy">Copy</button>`);
    if (write && entries.length && !allInTrash) {
      buttons.push(`<button type="button" data-menu="cut">Cut</button>`);
    }
    if (write && clip) buttons.push(`<button type="button" data-menu="paste">Paste</button>`);
    if (write && entries.length && !allInTrash) {
      buttons.push(`<button type="button" data-menu="duplicate">Duplicate</button>`);
      buttons.push(`<button type="button" data-menu="move">Move</button>`);
      buttons.push(`<button type="button" data-menu="bulkTag">Tag…</button>`);
    }
    const convertibles = entries.filter((entry) => entry.kind === "image");
    if (write && convertibles.length && convertibles.length === entries.length && !allInTrash) {
      buttons.push(`<button type="button" class="menu-has-sub" data-menu="convertMenu">Convert to…</button>`);
    }
    if (write && entries.length && entries.every(isResizable) && !allInTrash) {
      buttons.push(`<button type="button" data-menu="resize">Resize…</button>`);
    }
    if (write && state.me && state.me.ffmpeg && entries.length && entries.every((entry) => !entry.dir && entry.kind === "video") && !allInTrash) {
      buttons.push(`<button type="button" data-menu="convertVideo">Convert video…</button>`);
    }
    const pdfs = entries.filter((entry) => entry.kind === "pdf");
    if (write && pdfs.length && pdfs.length === entries.length && !allInTrash) {
      if (pdfs.length === 1) {
        buttons.push(`<button type="button" class="menu-has-sub" data-menu="pdfMenu">PDF…</button>`);
      } else {
        buttons.push(`<button type="button" data-menu="pdfMerge">Join PDFs</button>`);
      }
    }
    if (write && entries.length && !allInTrash) {
      buttons.push(`<button type="button" class="menu-has-sub" data-menu="compressMenu">Compress to…</button>`);
    }
    if (write && entries.length && entries.every(isExtractable) && !allInTrash) {
      buttons.push(`<button type="button" data-menu="extract" title="Into a folder named after the archive">Extract in folder</button>`);
      buttons.push(`<button type="button" data-menu="extractHere" title="Straight into this folder">Extract here</button>`);
    }
    if (write && entries.length >= 2 && !allInTrash) {
      buttons.push(`<button type="button" data-menu="folderWith">New folder with selection</button>`);
    }
    if (write && !allInTrash && entries.every((entry) => !entry.dir && ["image", "video", "svg"].includes(entry.kind))) {
      buttons.push(`<button type="button" data-menu="addToAlbum">Add to album…</button>`);
      if (state.workspaceCount) buttons.push(`<button type="button" data-menu="showInWorkspace">Show in workspace…</button>`);
    }
    if (write && one && one.dir && !allInTrash) {
      buttons.push(`<button type="button" data-menu="sortFolder" title="Into sub-folders by date, kind, extension…">Sort into folders…</button>`);
    }
    if (one && one.dir && !allInTrash) {
      buttons.push(`<button type="button" data-menu="duplicates" title="Files with the same contents in it and its folders">Find duplicates in this folder…</button>`);
      buttons.push(`<button type="button" data-menu="nearDuplicates" title="Burst shots, resized or re-saved copies">Find photos that look alike…</button>`);
      buttons.push(`<button type="button" data-menu="tidy" title="Largest files, empty folders, photo dates, comparing with another folder">Tidy up…</button>`);
    }
    if (state.me && state.me.admin && entries.length && !allInTrash) {
      buttons.push(`<button type="button" data-menu="agentShare" title="Let an AI agent such as Claude use these over MCP">Share with AI agent…</button>`);
      buttons.push(`<button type="button" data-menu="agentAccess" title="Allow or exclude for every MCP key or chosen ones">AI agent access…</button>`);
    }
    if (state.me && state.me.admin && state.workspaceCount && !allInTrash && entries.length && entries.every((entry) => entry.dir)) {
      buttons.push(`<button type="button" data-menu="showFolderInWorkspace" title="Every photo and video in it, including ones added later">Show in workspace…</button>`);
    }
    if (write && entries.length && !allInTrash) {
      buttons.push(`<button type="button" data-menu="rename">Rename</button>`);
    }
    if (write && entries.length && !allInTrash && entries.every((entry) => !entry.dir)) {
      buttons.push(`<button type="button" data-menu="renameMany" title="By date, numbers, find and replace, or case">Rename by pattern…</button>`);
    }
    if (write && entries.length && !allInTrash && entries.every((entry) => !entry.dir && ["image", "video"].includes(entry.kind))) {
      buttons.push(`<button type="button" data-menu="photoDate" title="The day it shows on in the Gallery: a date and time, or moved by an amount">Set date in Gallery…</button>`);
    }
    if (write && entries.length && entries.every((entry) => !entry.dir && ["image", "video"].includes(entry.kind))) {
      buttons.push(`<button type="button" data-menu="deleteBlock" class="danger">Delete, never back up again…</button>`);
    }
    if (write && entries.length) {
      buttons.push(`<button type="button" data-menu="delete" class="danger">${allInTrash ? "Delete forever" : "Move to Trash"}</button>`);
    }
  }
  closeMenuSub();
  const menu = $("menu");
  menu.innerHTML = buttons.join("");
  decorateMenu(menu);
  menu.hidden = false;
  menu.scrollTop = 0;
  const rect = menu.getBoundingClientRect();
  menu.style.left = `${Math.max(8, Math.min(x, window.innerWidth - rect.width - 8))}px`;
  menu.style.top = `${Math.max(8, Math.min(y, window.innerHeight - rect.height - 8))}px`;
}

function closePreview(force = false) {
  if (!force && state.editor && state.editor.dirty) {
    if (!window.confirm("You have unsaved edits. Discard them?")) return false;
  }
  clearEditor();
  disposeActiveModelViewer();
  setPreviewFullscreen(false);
  $("preview").hidden = true;
  state.current = null;
  setupExif(null);
  // A note may have changed in the editor.
  if (notesOpen()) notesApi?.refresh();
  if (wikiOpen()) wikiApi?.refresh();
  $("preview-body").innerHTML = "";
  $("preview-path").hidden = true;
  $("preview-path").textContent = "";
  renderAlbumBadge([]);
  $("preview-low-quality").hidden = true;
  $("preview-edit-image").hidden = true;
  $("preview-notes").hidden = true;
  $("notes-changed").hidden = true;
  setNotesExpanded(false);
  $("preview-tags").innerHTML = "";
  $("preview-comments").innerHTML = "";
  $("notes-summary-tags").innerHTML = "";
  $("notes-summary-comments").hidden = true;
  $("tag-input").value = "";
  $("comment-input").value = "";
  return true;
}

function clearEditor() {
  state.editor?.destroy?.();
  state.editor = null;
  $("preview-changed").hidden = true;
}

// A file open in an editor and changed somewhere else (an agent, another person, a program on
// the disk): the change feed says so, and the file's hash, unlike the one the editor opened (or
// last saved), says it is not this page's own save.
async function checkOpenFile(path) {
  const editor = state.editor;
  if (!editor || editor.path !== path || !editor.hash) return;
  if (editor.saving) { setTimeout(() => checkOpenFile(path), 1500); return; }
  const known = typeof editor.hash === "function" ? editor.hash() : editor.hash;
  let now = null;
  try { now = (await api(`/api/hash?path=${encodeURIComponent(path)}`)).sha256; } catch { return; }
  if (state.editor !== editor || editor.saving || !known || !now) return;
  const current = typeof editor.hash === "function" ? editor.hash() : editor.hash;
  if (now.toLowerCase() !== String(current).toLowerCase()) $("preview-changed").hidden = false;
}

$("preview-reopen").addEventListener("click", () => {
  const editor = state.editor, entry = state.current;
  if (!entry) return;
  if (editor?.dirty && !window.confirm("Open the new version, and discard your unsaved edits?")) return;
  closePreview(true);
  openFileByPath(entry.path).catch((err) => toast(err.message, true));
});

function setPreviewFullscreen(on) {
  const preview = $("preview");
  const btn = $("preview-expand");
  preview.classList.toggle("is-fullscreen", !!on);
  btn.setAttribute("aria-pressed", on ? "true" : "false");
  btn.title = `${on ? "Collapse preview" : "Expand preview"} (${shortcutLabel("↵")})`;
  btn.setAttribute("aria-label", on ? "Collapse preview" : "Expand preview");
}

function closeLibrary() {
  $("library").hidden = true;
}

let settingsTiled = false;

function closeSettings() {
  if (settingsTiled) {
    settingsTiled = false;
    // Back from the tiles into the page, where it opens next time if tiling is not available.
    const settings = terminalModule && terminalModule.closeWindow("settings");
    if (settings) document.body.append(settings);
    $("settings").classList.remove("is-window");
  }
  $("settings").hidden = true;
}

function setSettingsTab(tab) {
  const theme = tab === "theme";
  const updates = tab === "updates";
  const users = tab === "users";
  const terminal = tab === "terminal";
  const galleryTab = tab === "gallery";
  const storageTab = tab === "storage";
  const indexingTab = tab === "indexing";
  const healthTab = tab === "health";
  const backupTab = tab === "backup";
  const agentsTab = tab === "agents";
  $("settings-tab-agents").setAttribute("aria-selected", agentsTab ? "true" : "false");
  $("settings-agents").hidden = !agentsTab;
  if (agentsTab) {
    agentKeysModule()
      .then((module) => module.renderSettings($("settings-agents")))
      .catch((err) => toast(err.message, true));
  }
  $("settings-tab-backup").setAttribute("aria-selected", backupTab ? "true" : "false");
  $("settings-backup").hidden = !backupTab;
  if (backupTab) {
    nasBackupModule()
      .then((module) => module.renderSettings($("settings-backup")))
      .catch((err) => toast(err.message, true));
  }
  $("settings-tab-health").setAttribute("aria-selected", healthTab ? "true" : "false");
  $("settings-health").hidden = !healthTab;
  if (healthTab) refreshHealth(false).catch((err) => toast(err.message, true));
  $("settings-tab-indexing").setAttribute("aria-selected", indexingTab ? "true" : "false");
  $("settings-indexing").hidden = !indexingTab;
  clearTimeout(indexingTimer);
  if (indexingTab) {
    refreshIndexing().catch((err) => toast(err.message, true));
    refreshHelpers().catch(() => {});
  }
  $("settings-tab-storage").setAttribute("aria-selected", storageTab ? "true" : "false");
  $("settings-storage").hidden = !storageTab;
  if (storageTab) refreshStorage(true).catch((err) => toast(err.message, true));
  $("settings-tab-gallery").setAttribute("aria-selected", galleryTab ? "true" : "false");
  $("settings-gallery").hidden = !galleryTab;
  clearTimeout(indexStatusTimer);
  if (galleryTab) refreshIndexSettings().catch((err) => toast(err.message, true));
  $("settings-tab-theme").setAttribute("aria-selected", theme ? "true" : "false");
  $("settings-tab-updates").setAttribute("aria-selected", updates ? "true" : "false");
  $("settings-tab-users").setAttribute("aria-selected", users ? "true" : "false");
  $("settings-tab-terminal").setAttribute("aria-selected", terminal ? "true" : "false");
  $("settings-theme").hidden = !theme;
  $("settings-updates").hidden = !updates;
  $("settings-users").hidden = !users;
  $("settings-terminal").hidden = !terminal;
  if (updates) refreshUpdatePanel().catch((err) => toast(err.message, true));
  if (terminal) {
    terminalPanel()
      .then((module) => module.renderSettings($("settings-terminal")))
      .catch((err) => toast(err.message, true));
  }
}

let indexStatusTimer = 0;

function describeIndexStatus(status) {
  const text = describeIndexWork(status);
  const working = status.scanning || status.analyzing || (status.thumbnailing && status.thumbsDone < status.thumbsTotal);
  return status.pausedForBackup && working ? `${text} Waiting for the backup to finish.` : text;
}

function describeIndexWork(status) {
  const count = `${Number(status.total).toLocaleString()} photos and videos indexed`;
  if (status.scanning) return `Looking through the library… ${Number(status.seen).toLocaleString()} found so far.`;
  if (status.analyzing) {
    const what = status.analyzing === "faces" ? "Looking for faces" : "Describing photos for search";
    return `${count}. ${what}: ${Number(status.analysisDone).toLocaleString()} of ${Number(status.analysisTotal).toLocaleString()}.`;
  }
  if (status.thumbnailing && status.thumbsDone < status.thumbsTotal) {
    return `${count}. Making thumbnails: ${Number(status.thumbsDone).toLocaleString()} of ${Number(status.thumbsTotal).toLocaleString()}.`;
  }
  if (status.error) return `The last scan stopped: ${status.error}`;
  return status.finishedAt ? `${count}. Last scan finished ${formatDate(status.finishedAt)}.` : count;
}

function megabytes(bytes) {
  return `${Math.round(bytes / 1_000_000).toLocaleString()} MB`;
}

/// What the smart features can do (from /api/ml): decides where "Find similar photos" shows.
let smartStatus = null;

async function refreshSmartStatus() {
  try {
    smartStatus = await api("/api/ml");
  } catch {
    smartStatus = { available: false };
  }
  return smartStatus;
}

/// Photos and videos get "Find similar photos" wherever smart search can exist, even while it
/// is off: choosing it then explains how to switch it on.
function canFindSimilar(entry) {
  return !!(smartStatus && smartStatus.available && entry && !entry.dir && ["image", "video"].includes(entry.kind) && !inTrashPath(entry.path));
}

/// Shows the photos that look like this one in the Gallery, or how to switch smart search on.
async function findSimilar(path) {
  const smart = await refreshSmartStatus();
  if (!smart.available) {
    toast("Finding similar photos is not available on this server", true);
    return;
  }
  if (smart.search.enabled && smart.search.ready) {
    if (!$("preview").hidden && !closePreview()) return;
    // From the Gallery, look in the workspace it shows (All, Not in any workspace, or one), even
    // for a photo picked into it from elsewhere; from the files, the Gallery decides.
    const scope = galleryOpen() ? (location.hash.match(/^#gallery\/(all|none|w\d+)(?=\/|$)/) || [])[1] : "";
    location.hash = `#gallery/${scope ? `${scope}/` : ""}similar/${encodeURIComponent(path)}`;
    return;
  }
  if (smart.search.enabled) {
    toast(`Finding similar photos is getting ready. ${smartState(smart.search, smart, "search")}`);
    return;
  }
  if (!(state.me && state.me.admin)) {
    toast("To find similar photos, an administrator can switch on “Search by what photos show” in Settings → Gallery.");
    return;
  }
  const open = await askConfirm("Finding similar photos needs “Search by what photos show”. It downloads its model once and then looks at your photos on this computer: no photo leaves it. Open the setting?", "Open Settings");
  if (open) openSettings("gallery");
}

/// One smart feature's line: off, downloading its models, describing photos, or ready.
function smartState(feature, data, stage) {
  if (!feature.enabled) return "";
  const d = feature.download;
  if (d && d.downloading) return `Downloading the model… ${Math.floor((d.done / Math.max(1, d.total)) * 100)}%`;
  if (d && d.error) return `Could not download the model: ${d.error}`;
  if (!feature.ready) return "Waiting to download the model…";
  if (data.counting) return "Counting the photos…";
  const done = stage === "faces" ? data.scanned : data.described;
  const all = stage === "faces" ? data.images : data.photos;
  if (done < all) return `${Number(done).toLocaleString()} of ${Number(all).toLocaleString()} photos done${data.status.analyzing === stage ? "" : " (waiting for the scan and thumbnails)"}`;
  return `Ready: all ${Number(all).toLocaleString()} photos done`;
}

function renderSmartSettings(data) {
  smartStatus = data;
  $("smart-settings").hidden = !data.available;
  if (!data.available) return;
  $("smart-search").checked = data.search.enabled;
  $("smart-faces").checked = data.faces.enabled;
  $("smart-search-size").textContent = `Downloads ${megabytes(data.search.size)}.`;
  $("smart-faces-size").textContent = `Downloads ${megabytes(data.faces.size)}.`;
  $("smart-search-state").textContent = smartState(data.search, data, "search");
  $("smart-faces-state").textContent = smartState(data.faces, data, "faces");
}

/// The Gallery tab of Settings: indexing speed and progress (refreshed while it shows).
async function refreshIndexSettings() {
  const [data, smart, backup] = await Promise.all([
    api("/api/gallery/settings"),
    api("/api/ml").catch(() => ({ available: false })),
    api("/api/backup").catch(() => ({ folder: null })),
  ]);
  renderSmartSettings(smart);
  renderBackupFolder(backup.folder);
  refreshBlocked().catch(() => {});
  clearTimeout(indexStatusTimer);
  if (!$("settings").hidden && !$("settings-gallery").hidden) {
    const busy = data.status.scanning || data.status.thumbnailing || data.status.analyzing
      || (smart.available && [smart.search, smart.faces].some((feature) => feature.download && feature.download.downloading));
    indexStatusTimer = setTimeout(() => refreshIndexSettings().catch(() => {}), busy ? 2000 : 10000);
  }
}

$("index-speed").addEventListener("change", async (event) => {
  const speed = event.target.value;
  try {
    await api("/api/gallery/settings", { method: "POST", json: { speed } });
    toast(`Indexing speed: ${speed}`);
  } catch (err) {
    toast(err.message, true);
  }
  refreshIndexing().catch(() => {});
});

// ---- The search index (Settings → Indexing, and Reindex on a folder) ----

let indexingTimer = 0;

function describeFilesIndex(files) {
  const count = (n) => Number(n).toLocaleString();
  if (files.scanning) {
    const where = files.scope ? `“${libraryPath(files.scope)}”` : "the library";
    if (!files.ready && !files.scope) return `Indexing the library for the first time… ${count(files.folders)} folders so far. Until it finishes, searches look through the folders directly, which is slower.`;
    if (files.full) return `Reading ${where} again… ${count(files.folders)} folders so far.`;
    return `${count(files.entries)} files and folders indexed. Looking for changes… ${count(files.folders)} folders checked.`;
  }
  if (files.error) return `The last indexing stopped: ${files.error}`;
  if (!files.ready) return "Not indexed yet: searches look through the folders directly.";
  const took = files.tookMs != null ? ` (took ${files.tookMs < 1000 ? "under a second" : `${Math.round(files.tookMs / 1000).toLocaleString()} s`})` : "";
  return `${count(files.entries)} files and folders indexed. Last checked for changes ${formatDate(files.finishedAt)}${took}.`;
}

/// Settings → Indexing: which outside programs (tesseract, ffmpeg, …) are installed.
async function refreshHelpers() {
  const { tools } = await api("/api/helpers");
  const list = $("helpers-list");
  list.replaceChildren(...tools.map((tool) => {
    const item = document.createElement("li");
    item.className = `helper ${tool.found ? (tool.restart ? "helper-restart" : "helper-found") : "helper-missing"}`;
    const head = document.createElement("div");
    head.className = "helper-head";
    const name = document.createElement("code");
    name.textContent = tool.name;
    const status = document.createElement("span");
    status.className = "helper-status";
    status.textContent = !tool.found ? "Not installed" : tool.restart ? "Installed: restart OwnNAS to use it" : "Installed";
    head.append(name, status);
    const lines = [tool.purpose];
    if (tool.found) lines.push([tool.version, tool.path && `(${tool.path})`].filter(Boolean).join(" "));
    if (!tool.found) lines.push(tool.without);
    if (tool.note) lines.push(tool.note);
    item.append(head, ...lines.map((text) => {
      const line = document.createElement("p");
      line.className = "muted";
      line.textContent = text;
      return line;
    }));
    if (!tool.found && tool.install) {
      const how = document.createElement("p");
      how.className = "helper-install";
      const command = document.createElement("code");
      command.textContent = tool.install;
      how.append("To install: ", command);
      item.append(how);
    }
    return item;
  }));
}

$("helpers-recheck").addEventListener("click", () => {
  refreshHelpers().then(() => toast("Checked the helper programs")).catch((err) => toast(err.message, true));
});

function describeTextIndex(text) {
  if (!text) return "";
  const count = (n) => Number(n).toLocaleString();
  if (!text.available) return "This build of OwnNAS cannot keep the words of files: searches read them as they go.";
  const photos = text.ocr ? "" : " Photos are not read: install tesseract (see Helper programs below).";
  if (text.reading) {
    const where = text.current ? ` Now: “${libraryPath(text.current)}”.` : "";
    return `Reading the words inside files… ${count(text.done)} of ${count(text.waiting)}.${where}${photos}`;
  }
  if (text.error) return `The last reading stopped: ${text.error}`;
  if (!text.finishedAt) return `Starts once the names are indexed.${photos}`;
  return `${count(text.files)} files read. Last read new and changed files ${formatDate(text.finishedAt)}.${photos}`;
}

async function refreshIndexing() {
  const data = await api("/api/index");
  const admin = !!(state.me && state.me.admin);
  for (const input of document.querySelectorAll('input[name="index-speed"]')) {
    input.checked = input.value === data.speed;
    input.disabled = !admin;
  }
  $("index-speed-admin").hidden = admin;
  $("files-index-status").textContent = describeFilesIndex(data.files);
  $("text-index-status").textContent = describeTextIndex(data.text);
  refreshAskSettings().catch(() => {});
  $("index-status").textContent = describeIndexStatus(data.media);
  clearTimeout(indexingTimer);
  if (!$("settings").hidden && !$("settings-indexing").hidden) {
    const busy = data.files.scanning || (data.text && data.text.reading) || data.media.scanning || data.media.thumbnailing;
    indexingTimer = setTimeout(() => refreshIndexing().catch(() => {}), busy ? 1000 : 10000);
  }
}

/// Reads a folder (`""` for the whole library) into the search index again, and says when done.
async function reindexFolder(path) {
  const where = path ? `“${libraryPath(path)}”` : "the library";
  const first = await api("/api/index/reindex", { method: "POST", json: { path } });
  if (!$("settings-indexing").hidden) refreshIndexing().catch(() => {});
  toast(`Reindexing ${where}…`);
  const before = first.files.finishedAt || 0;
  const deadline = Date.now() + 30 * 60 * 1000;
  // Done when a scan that covers it has finished after the request.
  while (Date.now() < deadline) {
    await new Promise((resolve) => setTimeout(resolve, 1000));
    const data = await api("/api/index").catch(() => null);
    if (!data) continue;
    const files = data.files;
    const covers = files.full && (files.scope === "" || files.scope === path || path.startsWith(`${files.scope}/`));
    if (!files.scanning && covers && (files.finishedAt || 0) >= before) {
      toast(path ? `${where} reindexed` : "Library reindexed");
      return;
    }
  }
}

for (const [id, key] of [["smart-search", "search"], ["smart-faces", "faces"]]) {
  $(id).addEventListener("change", async (event) => {
    try {
      renderSmartSettings(await api("/api/ml", { method: "POST", json: { [key]: event.target.checked } }));
      refreshIndexSettings().catch(() => {});
    } catch (err) {
      toast(err.message, true);
      refreshIndexSettings().catch(() => {});
    }
  });
}

function renderBackupFolder(folder) {
  const label = $("backup-folder-label");
  label.textContent = folder ? libraryPath(folder) : "Off: no media upload folder";
  label.classList.toggle("muted", !folder);
  $("backup-choose").textContent = folder ? "Change…" : "Choose folder…";
  $("backup-off").hidden = !folder;
  $("backup-choose").dataset.folder = folder || "";
}

async function saveBackupFolder(folder) {
  try {
    const data = await api("/api/backup", { method: "POST", json: { folder } });
    renderBackupFolder(data.folder);
    toast(data.folder ? `Phones back up to “${data.folder}”` : "Phone backups are off");
  } catch (err) {
    toast(err.message, true);
  }
}

$("backup-choose").addEventListener("click", async () => {
  const folder = await pickFolder({ title: "Media upload folder", ok: "Use this folder", start: $("backup-choose").dataset.folder || "" });
  if (folder === null) return;
  if (!folder) {
    toast("Choose a folder inside the library, not the library itself", true);
    return;
  }
  await saveBackupFolder(folder);
});

$("backup-off").addEventListener("click", async () => {
  if (!(await askConfirm("Turn phone backups off? Photos already backed up stay where they are; phones stop sending new ones.", "Turn off"))) return;
  await saveBackupFolder("");
});

/// A dialog to pick a folder in the library: browse into folders, go back up with the path at
/// the top, or make a new one. Resolves with the folder's path ("" for the library itself), or
/// null when cancelled.
/// Asks for a folder (or, with `files`, a folder or a single file: clicking a file picks it).
function pickFolder({ title = "Choose a folder", ok = "Choose", start = "", files = false } = {}) {
  return new Promise((resolve) => {
    const dialog = document.createElement("dialog");
    dialog.className = "folder-picker";
    dialog.innerHTML = `
      <h3></h3>
      <nav class="folder-picker-crumbs" aria-label="Folder"></nav>
      <div class="folder-picker-list" role="listbox" aria-label="Folders"></div>
      <div class="dialog-actions">
        <button type="button" data-picker="new">New folder</button>
        <span class="spacer"></span>
        <button type="button" data-picker="cancel">Cancel</button>
        <button type="button" data-picker="ok" class="primary"></button>
      </div>`;
    dialog.querySelector("h3").textContent = title;
    dialog.querySelector('[data-picker="ok"]').textContent = ok;
    document.body.append(dialog);
    const crumbs = dialog.querySelector(".folder-picker-crumbs");
    const list = dialog.querySelector(".folder-picker-list");
    let current = "";
    let result = null;
    let generation = 0;

    async function open(path) {
      const mine = ++generation;
      list.innerHTML = `<p class="muted">Loading…</p>`;
      let data;
      try {
        data = await api(`/api/list?path=${encodeURIComponent(path)}`);
      } catch (err) {
        // The folder is gone (or never was): start from the top instead.
        if (path) return open("");
        list.innerHTML = `<p class="muted">${esc(err.message)}</p>`;
        return;
      }
      if (mine !== generation) return;
      current = data.path || "";
      const parts = current ? current.split("/") : [];
      let walked = "";
      crumbs.innerHTML = `<button type="button" data-go="">${esc(state.me.rootName || "Library")}</button>` + parts.map((part) => {
        walked = walked ? `${walked}/${part}` : part;
        return `<span class="muted">/</span><button type="button" data-go="${esc(walked)}">${esc(part)}</button>`;
      }).join("");
      const folders = (data.entries || []).filter((entry) => entry.dir && !inTrashPath(entry.path) && !entry.name.startsWith("."));
      const plain = files ? (data.entries || []).filter((entry) => !entry.dir && !entry.name.startsWith(".")) : [];
      list.innerHTML = folders.length || plain.length
        ? folders.map((entry) => `<button type="button" class="folder-picker-row" data-go="${esc(entry.path)}">
            <svg viewBox="0 0 16 16" width="18" height="18" aria-hidden="true"><path d="M1.5 4.5h4l1.2 1.5H14.5v7.5a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1v-8a1 1 0 0 1 1-1z" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"/></svg>
            <span>${esc(entry.name)}</span><span class="folder-picker-open" aria-hidden="true">›</span></button>`).join("")
          + plain.map((entry) => `<button type="button" class="folder-picker-row" data-file="${esc(entry.path)}" title="Choose this file">
            <svg viewBox="0 0 16 16" width="18" height="18" aria-hidden="true"><path d="M4 1.5h5.5L13 5v9.5H4z M9.5 1.5V5H13" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round"/></svg>
            <span>${esc(entry.name)}</span></button>`).join("")
        : `<p class="muted">No folders in here. Choose this one, or make a new one.</p>`;
      dialog.querySelector('[data-picker="ok"]').title = current ? `Use “${current}”` : "Use the library itself";
    }

    dialog.addEventListener("click", async (event) => {
      const go = event.target.closest("[data-go]");
      if (go) {
        open(go.dataset.go);
        return;
      }
      const file = event.target.closest("[data-file]");
      if (file) {
        result = file.dataset.file;
        dialog.close();
        return;
      }
      const action = event.target.closest("[data-picker]")?.dataset.picker;
      if (action === "cancel") dialog.close();
      if (action === "ok") {
        result = current;
        dialog.close();
      }
      if (action === "new") {
        const name = ((await askText("New folder", "Folder name", "", "Create")) || "").trim();
        if (!name) return;
        try {
          await api("/api/mkdir", { method: "POST", json: { path: current, name } });
          invalidateFolderSizes();
          open(current ? `${current}/${name}` : name);
        } catch (err) {
          toast(err.message, true);
        }
      }
    });
    dialog.addEventListener("close", () => {
      dialog.remove();
      resolve(result);
    });
    dialog.showModal();
    // Open where it was (or at the top, if that folder is gone).
    open(start);
  });
}

$("smart-forget").addEventListener("click", async () => {
  if (!(await askConfirm("Delete every face and person OwnNAS has found, and the face model? Your photos are not touched; faces are found again only if you switch Faces back on.", "Delete face data"))) return;
  try {
    await api("/api/ml/forget-faces", { method: "POST" });
    toast("Face data deleted");
    refreshIndexSettings().catch(() => {});
  } catch (err) {
    toast(err.message, true);
  }
});

$("index-rescan").addEventListener("click", () => {
  reindexFolder("").catch((err) => toast(err.message, true));
});
$("gallery-index-link").addEventListener("click", () => setSettingsTab("indexing"));
$("settings-tab-indexing").addEventListener("click", () => setSettingsTab("indexing"));
$("settings-tab-health").addEventListener("click", () => setSettingsTab("health"));
$("settings-tab-backup").addEventListener("click", () => setSettingsTab("backup"));
$("settings-tab-agents").addEventListener("click", () => setSettingsTab("agents"));

$("settings-tab-gallery").addEventListener("click", () => setSettingsTab("gallery"));
$("settings-tab-storage").addEventListener("click", () => setSettingsTab("storage"));
$("storage-meter").addEventListener("click", () => openSettings("storage"));
$("storage-measure").addEventListener("click", () => {
  api("/api/storage/measure", { method: "POST" }).then(paintStorage).catch((err) => toast(err.message, true));
});

// ---- Disk space: how full the library's disk is, and what OwnNAS takes of it ----

let storageFetched = 0;
let storageTimer = 0;

/// Asks the server about the disk (cheap: the folders are measured in the background). At most
/// every 30 seconds unless `force`; again in a moment while a measurement is under way.
async function refreshStorage(force = false) {
  // The disk is not shown to an account limited to some folders.
  if (!state.me || state.me.folders || (!force && Date.now() - storageFetched < 30000)) return;
  storageFetched = Date.now();
  paintStorage(await api("/api/storage"));
}

function paintStorage(data) {
  clearTimeout(storageTimer);
  if (data.measuring) storageTimer = setTimeout(() => refreshStorage(true).catch(() => {}), 2000);
  const disk = data.disk;
  const meter = $("storage-meter");
  meter.hidden = !disk;
  if (!disk) return;
  const lib = data.library;
  const share = (bytes) => `${Math.max(0, Math.min(100, (bytes / disk.total) * 100)).toFixed(2)}%`;
  const libraryBytes = lib ? lib.bytes : 0;
  const dataBytes = lib ? lib.dataBytes : 0;
  const otherBytes = Math.max(0, disk.used - libraryBytes - dataBytes);
  const low = disk.available / disk.total < 0.1;
  meter.classList.toggle("is-low", low);
  meter.querySelector(".storage-bar-library").dataset.css = `width:${share(libraryBytes + dataBytes)}`;
  meter.querySelector(".storage-bar-other").dataset.css = `width:${share(otherBytes)}`;
  $("storage-text").textContent = `${formatSize(disk.available)} free`;
  meter.title = [
    `Disk: ${formatSize(disk.total)}, ${formatSize(disk.used)} used, ${formatSize(disk.available)} free`,
    lib ? `OwnNAS library: ${formatSize(lib.bytes)} (${lib.files.toLocaleString()} files)${lib.trashBytes ? `, of which Trash ${formatSize(lib.trashBytes)}` : ""}` : "OwnNAS library: measuring…",
    lib && lib.dataBytes ? `OwnNAS data (database, thumbnails): ${formatSize(lib.dataBytes)}` : "",
    "Click for details",
  ].filter(Boolean).join("\n");

  // Settings → Storage.
  $("storage-disk-line").textContent = `${formatSize(disk.used)} of ${formatSize(disk.total)} used · ${formatSize(disk.available)} free${low ? " — the disk is almost full" : ""}`;
  $("storage-disk-line").classList.toggle("form-error", low);
  const bar = $("settings-storage");
  bar.querySelector(".storage-seg-library").dataset.css = `width:${share(Math.max(0, libraryBytes - (lib ? lib.trashBytes : 0)))}`;
  bar.querySelector(".storage-seg-trash").dataset.css = `width:${share(lib ? lib.trashBytes : 0)}`;
  bar.querySelector(".storage-seg-data").dataset.css = `width:${share(dataBytes)}`;
  bar.querySelector(".storage-seg-other").dataset.css = `width:${share(otherBytes)}`;
  const row = (swatch, label, note, bytes) => `<dt><span class="swatch ${swatch}"></span><span class="label">${esc(label)}${note ? `<small>${esc(note)}</small>` : ""}</span></dt><dd>${bytes === null ? "…" : esc(formatSize(bytes))}</dd>`;
  const pct = (bytes) => {
    const share = (bytes / disk.total) * 100;
    return share < 0.1 ? "under 0.1% of the disk" : `${share.toFixed(1)}% of the disk`;
  };
  $("storage-legend").innerHTML = [
    row("storage-seg-library", "OwnNAS library", lib ? `${lib.files.toLocaleString()} files, ${pct(lib.bytes)}` : "Measuring…", lib ? Math.max(0, lib.bytes - lib.trashBytes) : null),
    row("storage-seg-trash", "Trash", lib && lib.trashFiles ? `${lib.trashFiles.toLocaleString()} files; emptying it frees this` : "Empty", lib ? lib.trashBytes : null),
    row("storage-seg-data", "OwnNAS data", "Database, thumbnails, and caches", lib ? lib.dataBytes : null),
    row("storage-seg-other", "Everything else on the disk", "The system, apps, and other files", lib ? otherBytes : null),
    row("swatch-free", "Free", "", disk.available),
  ].join("");
  $("storage-measured").textContent = data.measuring
    ? `Measuring the library… ${formatSize(data.measuredSoFar || 0)} so far`
    : lib ? `The library was measured ${formatDate(lib.measuredAt)} (it took ${(lib.tookMs / 1000).toFixed(1)} s). The disk numbers are live.` : "";
  $("storage-measure").disabled = !!data.measuring;
}

let terminalModule = null;

let musicModule = null;

/// Loads the music player on first use.
async function music() {
  if (!musicModule) {
    musicModule = await import("/assets/music.js");
    musicModule.init({
      api,
      toast,
      askText,
      currentPath: () => state.path,
      canWrite: () => !!(state.me && !state.me.readonly),
      refresh: () => load(state.path).catch(() => {}),
    });
  }
  return musicModule;
}

let agentKeys = null;

// For administrators: which items are shared with AI agent keys or excluded from them, by path,
// with the keys' names, for marks beside their names (in `state.agentMarks`).

async function refreshAgentMarks() {
  if (!(state.me && state.me.admin)) {
    state.agentMarks = null;
    return;
  }
  const marks = await api("/api/agent-keys/marks");
  const before = JSON.stringify(state.agentMarks);
  state.agentMarks = { shared: marks.shared || {}, excluded: marks.excluded || {}, every: marks.excludedForEveryKey || [] };
  if (JSON.stringify(state.agentMarks) !== before) renderFiles();
}

/// The mark beside an item shared with AI agent keys, or excluded from them.
function agentMark(entry) {
  if (!state.agentMarks) return "";
  const icon = (path, cls, label) => `<svg class="agent-mark ${cls}" viewBox="0 0 16 16" width="12" height="12" role="img" aria-label="${esc(label)}"><title>${esc(label)}</title><path d="${path}" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>`;
  const forEvery = state.agentMarks.every.includes(entry.path);
  const out = forEvery ? ["every key"] : state.agentMarks.excluded[entry.path];
  const shared = !forEvery && state.agentMarks.shared[entry.path];
  // Shared with some keys and excluded from others: shown as shared, with both in the tooltip.
  if (shared) return icon(MENU_ICONS.agentShare, "agent-mark-shared", `Shared with AI agents: ${shared.join(", ")}${out ? `. Excluded from: ${out.join(", ")}` : ""}`);
  if (out) return icon(MENU_ICONS.agentAccess.replace(/ M6 8.*$/, " M5.5 5.5l5 5 M10.5 5.5l-5 5"), "agent-mark-excluded", `Excluded from AI agents: ${out.join(", ")}`);
  return "";
}

/// Loads Settings → AI agents on first use.
async function agentKeysModule() {
  if (!agentKeys) {
    agentKeys = await import("/assets/agent-keys.js");
    agentKeys.init({ api, toast, askConfirm, pickFolder, onAgentAccessChange: () => refreshAgentMarks().catch(() => {}), onAgentChangesDecided: () => pollAgentChanges(), openSettings: () => openSettings("agents") });
  }
  return agentKeys;
}

let nasBackup = null;

/// Loads Settings → Backup on first use.
async function nasBackupModule() {
  if (!nasBackup) {
    nasBackup = await import("/assets/nas-backup.js");
    nasBackup.init({
      api,
      toast,
      askText,
      askConfirm,
      formatSize,
      goToFolder: (path) => {
        closeSettings();
        go(path).catch((err) => toast(err.message, true));
      },
    });
  }
  return nasBackup;
}

/// Loads the terminal panel on first use.
async function terminalPanel() {
  if (!terminalModule) {
    const module = await import("/assets/terminal-panel.js");
    module.init({
      api,
      toast,
      askText,
      askConfirm,
      currentPath: () => state.path,
      runShortcut: (name, from) => runShortcut(name, from),
      shortcutLabel: (key) => shortcutLabel(key),
      selectLabel: (number) => selectLabel(number),
      focusFiles: () => $("files").focus({ preventScroll: true }),
      decorateMenu: (menu) => decorateMenu(menu),
      rootName: () => state.me && state.me.rootName,
      refreshMe: async () => {
        Object.assign(state.me, await api("/api/me"));
        syncTerminalButton();
        refreshAgentLaunchers();
      },
      agentsChanged: () => refreshAgentLaunchers(),
      openFile: (path) => {
        closeSettings();
        openFileByPath(path).catch((err) => toast(err.message, true));
      },
      openSettings: (tab) => openSettings(tab),
      goToFolder: (path) => {
        closeSettings();
        go(path).catch((err) => toast(err.message, true));
      },
      setBadge: (count) => {
        $("terminals-badge").hidden = !count;
        $("terminals-badge").textContent = count > 9 ? "9+" : String(count);
        terminalsWaiting = count;
        syncTitle();
      },
    });
    terminalModule = module;
  }
  return terminalModule;
}

let terminalsWaiting = 0;
let agentChangesWaiting = 0;

/// The tab's title counts what waits for the person: terminals, and changes agents ask for.
function syncTitle() {
  const count = terminalsWaiting + agentChangesWaiting;
  document.title = count ? `(${count}) OwnNAS` : "OwnNAS";
}

function syncTerminalButton() {
  const on = !!(state.me && state.me.terminal);
  $("terminals-btn").hidden = !on;
  if (on) {
    terminalPanel().then((module) => module.background()).catch(() => {});
  } else {
    $("terminals-badge").hidden = true;
    terminalsWaiting = 0;
    syncTitle();
  }
}

// Page-wide shortcuts: ⇧⌘ and a key on Macs, Ctrl+Shift elsewhere. Terminals forward them
// too (terminal.js), so they work wherever the keyboard is.
const PAGE_SHORTCUTS = { KeyK: "shortcuts", KeyH: "library", KeyL: "terminals", KeyE: "new-terminal", KeyU: "hide-terminal", KeyX: "close-terminal", Enter: "expand-terminal" };
const TILE_MOVES = { ArrowLeft: "left", ArrowRight: "right", ArrowUp: "up", ArrowDown: "down" };

function shortcutLabel(key) {
  return IS_MAC ? `⇧⌘${key}` : `Ctrl+Shift+${key}`;
}

function selectLabel(number) {
  return IS_MAC ? `⌃${number}` : `Alt+${number}`;
}

function commandLabel(key) {
  return IS_MAC ? `⌘${key}` : `Ctrl+${key}`;
}

function pageShortcut(event) {
  const command = IS_MAC ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
  // ⌃1…⌃9 on Macs (⇧⌘3 and up take screenshots there), Alt+1… elsewhere: pick a terminal.
  const picker = IS_MAC ? event.ctrlKey && !event.metaKey && !event.altKey : event.altKey && !event.ctrlKey && !event.metaKey;
  if (picker && !event.shiftKey && /^Digit[1-9]$/.test(event.code)) return `select-${event.code.slice(5)}`;
  if (!command || !event.shiftKey || event.altKey) return "";
  if (PAGE_SHORTCUTS[event.code]) return PAGE_SHORTCUTS[event.code];
  if (TILE_MOVES[event.code] && terminalModule && terminalModule.isTiled()) return `focus-${TILE_MOVES[event.code]}`;
  return "";
}

/// `from` is "terminal" when a terminal passed the keys on.
function runShortcut(name, from = "") {
  if (!state.me || $("app-view").hidden) return;
  if (name === "shortcuts") {
    showShortcuts();
    return;
  }
  // ⇧⌘H, as Home in Finder: the library's top folder, as the OwnNAS button at the top does.
  if (name === "library") {
    $("brand-home").click();
    return;
  }
  // ⇧⌘↵ outside a terminal expands (or collapses) the open preview.
  if (name === "expand-terminal" && from !== "terminal" && !$("preview").hidden) {
    setPreviewFullscreen(!$("preview").classList.contains("is-fullscreen"));
    return;
  }
  if (!state.me.terminal) {
    toast("Terminals are turned off. An admin can turn them on in Settings.", true);
    return;
  }
  if (name === "terminals") terminalPanel().then((module) => module.toggle()).catch((err) => toast(err.message, true));
  if (name === "new-terminal") openTerminalAt(inTrashPath(state.path) ? "" : state.path);
  if (name === "expand-terminal") terminalPanel().then((module) => module.toggleExpanded()).catch(() => {});
  if (name === "hide-terminal") terminalPanel().then((module) => module.hideActive()).catch(() => {});
  if (name === "close-terminal") terminalPanel().then((module) => module.closeActive()).catch((err) => toast(err.message, true));
  if (name.startsWith("select-")) terminalPanel().then((module) => module.select(Number(name.slice(7)))).catch((err) => toast(err.message, true));
  if (name.startsWith("focus-")) terminalPanel().then((module) => module.moveFocus(name.slice(6))).catch(() => {});
}

window.addEventListener("keydown", (event) => {
  const name = pageShortcut(event);
  if (!name) return;
  event.preventDefault();
  event.stopPropagation();
  if (!event.repeat) runShortcut(name);
}, true);

function showShortcuts() {
  const dialog = $("shortcuts-dialog");
  if (dialog.open) {
    dialog.close();
    return;
  }
  const terminal = !!(state.me && state.me.terminal);
  const groups = [
    ["Layout and terminals", [
      [shortcutLabel("K"), "Show these shortcuts"],
      terminal && [`${shortcutLabel("L")}, Ctrl+\``, "Show or hide the terminals, tiled beside the files"],
      terminal && [shortcutLabel("E"), "New terminal in this folder"],
      [shortcutLabel("↵"), terminal ? "Expand the preview, or the terminal you are typing in; again to put it back" : "Expand the preview, or put it back"],
      terminal && [shortcutLabel("U"), "Hide this terminal (it keeps running; its tab brings it back)"],
      terminal && [shortcutLabel("X"), "Close this terminal and stop what runs in it"],
      terminal && [IS_MAC ? "⇧⌘ ← ↑ ↓ →" : "Ctrl+Shift+arrows", "Move between the files and the terminals"],
      terminal && [`${selectLabel(1)} … ${selectLabel(9)}`, "Go to the terminal with that number"],
    ]],
    ["Files", [
      [shortcutLabel("H"), "Go to the library's top folder"],
      ["Type", "Filter this folder"],
      ["← ↑ ↓ →", "Move the selection (with Shift to extend it)"],
      [`Enter, ${commandLabel("↓")}`, "Open"],
      ["F2", "Rename"],
      [IS_MAC ? commandLabel("↑") : `${commandLabel("↑")}, Alt+↑`, "Go to the parent folder"],
      [commandLabel("A"), "Select everything"],
      [`${commandLabel("C")}, ${commandLabel("X")}, ${commandLabel("V")}`, "Copy, cut, paste"],
      [IS_MAC ? "⌘⌫, Delete" : "Delete", "Delete the selection"],
      [commandLabel("Z"), "Undo the last file change"],
      [commandLabel("S"), "Save in the editor"],
      ["Esc", "Close, or clear the selection"],
    ]],
    ["Gallery", [
      ["← ↑ ↓ →", "Move between photos (with Shift to select a range)"],
      ["Enter", "Open the photo"],
      [IS_MAC ? "⌘ click" : "Ctrl+click", "Add a photo to the selection, or take it out"],
      ["Shift+click", "Select a range of photos"],
      [IS_MAC ? "Drag, ⌘ drag" : "Drag, Ctrl+drag", "Select with a rubber band (adding to the selection)"],
      [commandLabel("A"), "Select every photo shown"],
      ["Esc", "Clear the selection"],
    ]],
  ];
  const list = $("shortcuts-list");
  list.replaceChildren();
  for (const [title, rows] of groups) {
    const section = document.createElement("section");
    const heading = document.createElement("h4");
    heading.textContent = title;
    const table = document.createElement("dl");
    for (const row of rows.filter(Boolean)) {
      const keys = document.createElement("dt");
      const kbd = document.createElement("kbd");
      kbd.textContent = row[0];
      keys.append(kbd);
      const what = document.createElement("dd");
      what.textContent = row[1];
      table.append(keys, what);
    }
    section.append(heading, table);
    list.append(section);
  }
  // Opened from a terminal: give it the keyboard back afterwards.
  const before = document.activeElement;
  dialog.addEventListener("close", () => {
    if (before && before.tagName === "IFRAME") before.contentWindow?.postMessage({ type: "ownnas-terminal-focus" }, location.origin);
  }, { once: true });
  dialog.showModal();
}

let galleryModule = null;
let galleryApi = null;

function galleryOpen() {
  return document.body.classList.contains("is-gallery");
}

/// Loads the Gallery on first use.
async function gallery() {
  if (!galleryApi) {
    galleryModule = galleryModule || await import("/assets/gallery.js");
    const toEntry = (item) => ({ path: item.path, name: item.path.split("/").pop(), dir: false, size: item.size || 0, modified: item.takenAt || 0, kind: item.kind || "image" });
    galleryApi = galleryModule.mountGallery($("gallery"), {
      api,
      toast,
      loadingStatus,
      workspacesChanged: (count) => { state.workspaceCount = count; },
      askText,
      askConfirm,
      canWrite: () => !!(state.me && !state.me.readonly),
      openPreview: (item, list) => {
        state.gallerySequence = list.map(toEntry);
        openEntry(toEntry(item)).catch((err) => toast(err.message, true));
      },
      download: (paths) => downloadEntries(paths.map((path) => toEntry({ path }))).catch((err) => toast(err.message, true)),
      tag: (paths) => bulkTagEntries(paths.map((path) => toEntry({ path }))).catch((err) => toast(err.message, true)),
      showInFolder: (path) => openFileByPath(path).catch((err) => toast(err.message, true)),
      decorateMenu: (menu) => decorateMenu(menu),
      deleteAndBlock,
      resize: (paths) => resizeImages(paths),
      setDates: (paths, options) => openPhotoDateDialog(paths, options),
      convertVideos: (paths, focus) => convertVideos(paths, focus),
      canConvertVideos: () => !!(state.me && state.me.ffmpeg),
      findSimilar: (path) => findSimilar(path).catch((err) => toast(err.message, true)),
      isAdmin: () => !!(state.me && state.me.admin),
      pickFolder: (options) => pickFolder(options),
    });
  }
  return galleryApi;
}

let notesModule = null;
let notesApi = null;

function notesOpen() {
  return document.body.classList.contains("is-notes");
}

/// Loads Notes on first use (once, however many ask at the same time).
let notesLoading = null;
function notes() {
  notesLoading = notesLoading || loadNotes().catch((err) => { notesLoading = null; throw err; });
  return notesLoading;
}

async function loadNotes() {
  if (!notesApi) {
    notesModule = notesModule || await import("/assets/notes.js");
    notesApi = notesModule.mountNotes($("notes-view"), {
      api,
      toast,
      askText,
      canWrite: () => !!(state.me && !state.me.readonly),
      isAdmin: () => !!(state.me && state.me.admin),
      pickFolder: (options) => pickFolder(options),
      tag: (paths) => bulkTagEntries(paths.map((path) => ({ path, name: path.split("/").pop(), dir: false, size: 0, modified: 0, kind: "text" }))),
      showInFolder: (path) => openFileByPath(path).catch((err) => toast(err.message, true)),
      openVersions: (path) => openVersions(path).catch((err) => toast(err.message, true)),
      openFolder: (path) => { location.hash = `#/${path.split("/").map(encodeURIComponent).join("/")}`; },
      openNote: async (path, edit) => {
        await openEntry({ path, name: path.split("/").pop(), dir: false, size: 0, modified: 0, kind: "text" });
        if (edit) document.querySelector('#preview [data-editor="mode"][data-mode="edit"]')?.click();
      },
    });
  }
  return notesApi;
}

let wikiModule = null;
let wikiApi = null;

function wikiOpen() {
  return document.body.classList.contains("is-wiki");
}

/// Loads the wiki on first use.
async function wiki() {
  wikiModule = wikiModule || await import("/assets/wiki.js");
  wikiApi = wikiApi || wikiModule.mountWiki($("wiki-view"), {
    api,
    toast,
    askText,
    renderMarkdown,
    canWrite: () => !!(state.me && !state.me.readonly),
    showInFolder: (path) => openFileByPath(path).catch((err) => toast(err.message, true)),
    openVersions: (path) => openVersions(path).catch((err) => toast(err.message, true)),
    openPage: async (path, edit) => {
      await openEntry({ path, name: path.split("/").pop(), dir: false, size: 0, modified: 0, kind: "text" });
      if (edit) document.querySelector('#preview [data-editor="mode"][data-mode="edit"]')?.click();
    },
  });
  return wikiApi;
}

/// The wiki page a [[link]] on `from` (a library path) leads to, or null when there is none.
async function wikiPageNamed(name, from = "") {
  try {
    const list = await api("/api/wiki");
    const inside = list.exists && from.startsWith(`${list.folder}/`) ? from.slice(list.folder.length + 1) : "";
    const page = await api(`/api/wiki/page?topic=${encodeURIComponent(name)}&from=${encodeURIComponent(inside)}`);
    return { topic: page.topic, inside: !!inside };
  } catch (err) {
    if (err.status === 404) return null;
    throw err;
  }
}

let remotesApi = null;

function remotesOpen() {
  return document.body.classList.contains("is-remotes");
}

/// Loads Remotes (rclone's servers and clouds) on first use.
async function remotes() {
  if (!remotesApi) {
    const module = await import("/assets/remotes.js");
    remotesApi = module.mountRemotes($("remotes-view"), {
      api,
      toast,
      isAdmin: () => !!(state.me && state.me.admin),
      canWrite: () => !!(state.me && !state.me.readonly),
      openMenu: openCustomMenu,
      closeMenu,
      clipboard: () => state.clipboard,
      setClipboard,
      paste: pasteToPlace,
      askText,
      askConfirm,
    });
  }
  return remotesApi;
}

/// An MCP client (Claude, say) asking to connect with OAuth: an administrator chooses what it
/// may reach and do, or says no. Either way the browser goes back to the client.
async function showOAuthApproval(query) {
  const params = Object.fromEntries(new URLSearchParams(query));
  document.querySelector("dialog.oauth-dialog")?.remove();
  const dialog = document.createElement("dialog");
  dialog.className = "sort-dialog oauth-dialog";
  document.body.append(dialog);
  const leave = () => { history.replaceState(null, "", "/#/"); dialog.close(); };
  dialog.addEventListener("close", () => dialog.remove());
  if (!(state.me && state.me.admin)) {
    dialog.innerHTML = `<form method="dialog"><h3>Connect an app</h3><p>Only an administrator can connect apps to this OwnNAS. Sign in as one and try again.</p><div class="dialog-actions"><span class="spacer"></span><button value="cancel" type="submit">Close</button></div></form>`;
    dialog.showModal();
    return;
  }
  let client;
  try {
    client = await api(`/api/oauth/client?${new URLSearchParams(params)}`);
  } catch (err) {
    dialog.innerHTML = `<form method="dialog"><h3>Connect an app</h3><p class="sort-problem">${esc(err.message)}</p><div class="dialog-actions"><span class="spacer"></span><button value="cancel" type="submit">Close</button></div></form>`;
    dialog.addEventListener("close", leave, { once: true });
    dialog.showModal();
    return;
  }
  // The same choices as making a key: Files, Journal, Organise, Write, and which folders.
  dialog.addEventListener("cancel", (event) => event.preventDefault());
  (await agentKeysModule()).connectForm(dialog, client, params);
  dialog.showModal();
}

/// Shows what the address names: the Gallery (#gallery…), Notes (#notes…), the wiki (#wiki…), or a
/// folder (#/path).
async function route() {
  if (location.hash.startsWith("#oauth?")) {
    await showOAuthApproval(location.hash.slice("#oauth?".length));
    return;
  }
  if (wikiOpen() && !location.hash.startsWith("#wiki")) {
    document.body.classList.remove("is-wiki");
    wikiApi?.hide();
  }
  if (location.hash.startsWith("#remotes")) {
    if (galleryOpen()) {
      document.body.classList.remove("is-gallery");
      galleryApi?.hide();
    }
    if (notesOpen()) {
      document.body.classList.remove("is-notes");
      notesApi?.hide();
    }
    const api = await remotes();
    closeMenu();
    state.selected = new Set();
    document.body.classList.add("is-remotes");
    $("crumbs").innerHTML = `<button type="button" data-go="">${esc(state.me.rootName || "Library")}</button><span class="muted">/</span><button type="button" aria-current="page">Remotes</button>`;
    await api.show(location.hash);
    return;
  }
  if (remotesOpen()) {
    document.body.classList.remove("is-remotes");
    remotesApi?.hide();
  }
  if (location.hash.startsWith("#notes")) {
    if (galleryOpen()) {
      document.body.classList.remove("is-gallery");
      galleryApi?.hide();
    }
    const api = await notes();
    closeMenu();
    state.selected = new Set();
    document.body.classList.add("is-notes");
    $("crumbs").innerHTML = `<button type="button" data-go="">${esc(state.me.rootName || "Library")}</button><span class="muted">/</span><button type="button" aria-current="page">Notes</button>`;
    api.show(location.hash);
    return;
  }
  if (notesOpen()) {
    document.body.classList.remove("is-notes");
    notesApi?.hide();
  }
  if (location.hash.startsWith("#wiki")) {
    if (galleryOpen()) {
      document.body.classList.remove("is-gallery");
      state.gallerySequence = null;
      galleryApi?.hide();
    }
    const api = await wiki();
    closeMenu();
    state.selected = new Set();
    document.body.classList.add("is-wiki");
    $("crumbs").innerHTML = `<button type="button" data-go="">${esc(state.me.rootName || "Library")}</button><span class="muted">/</span><button type="button" aria-current="page">Wiki</button>`;
    await api.show(location.hash);
    return;
  }
  if (location.hash.startsWith("#gallery")) {
    const api = await gallery();
    closeMenu();
    state.selected = new Set();
    document.body.classList.add("is-gallery");
    $("crumbs").innerHTML = `<button type="button" data-go="">${esc(state.me.rootName || "Library")}</button><span class="muted">/</span><button type="button" aria-current="page" data-gallery-home>Gallery</button>`;
    api.show(location.hash);
    return;
  }
  if (galleryOpen()) {
    document.body.classList.remove("is-gallery");
    state.gallerySequence = null;
    galleryApi?.hide();
  }
  await load(hashToPath());
}

/// Opens a terminal in `path`, starting the enabled agent `agent` (such as "claude") in it.
function openTerminalAt(path, agent) {
  terminalPanel()
    .then((module) => module.open(path, agent))
    .catch((err) => toast(err.message, true));
}

function openSettings(tab) {
  if (!closePreview()) return;
  closeLibrary();
  const admin = !!(state.me && state.me.admin);
  $("settings-tab-users").hidden = !admin;
  $("settings-tab-terminal").hidden = !admin;
  $("settings-tab-gallery").hidden = !admin;
  $("settings-tab-backup").hidden = !admin;
  $("settings-tab-agents").hidden = !admin;
  // Kept to some folders: the disk and the server's health are not its business.
  const limited = !!(state.me && state.me.folders);
  $("settings-tab-storage").hidden = limited;
  $("settings-tab-health").hidden = limited;
  if (!admin && (tab === "users" || tab === "terminal" || tab === "gallery" || tab === "agents" || tab === "backup")) tab = "theme";
  if (limited && (tab === "storage" || tab === "health")) tab = "theme";
  if (!tab) tab = "theme";
  setSettingsTab(tab);
  renderThemeGrid();
  if (admin && tab === "users") loadUsers().catch((err) => toast(err.message, true));
  if (settingsTiled) return;
  // On wide screens Settings opens as a window tiled with the terminals; otherwise it slides in.
  const canTile = state.me && state.me.terminal && !window.matchMedia("(max-width: 820px)").matches;
  if (!canTile) {
    $("settings").hidden = false;
    return;
  }
  const settings = $("settings");
  terminalPanel()
    .then((module) => module.openWindow("settings", "Settings", settings, closeSettings))
    .catch(() => false)
    .then((tiledNow) => {
      settingsTiled = !!tiledNow;
      settings.classList.toggle("is-window", settingsTiled);
      settings.hidden = false;
    });
}

async function refreshUpdatePanel() {
  const current = (state.me && state.me.version) || "—";
  $("update-current").textContent = current;
  $("update-target").textContent = (state.me && state.me.updateTarget) || "—";
  $("update-error").hidden = true;
  $("update-error").textContent = "";
  $("update-notes").hidden = true;
  $("update-apply-btn").hidden = true;
  const admin = !!(state.me && state.me.admin);
  $("update-check-btn").disabled = !admin;
  if (!admin) {
    $("update-status").textContent = "Only administrators can check or install updates.";
    return;
  }
  if (!state.me.updatesConfigured) {
    $("update-status").textContent = "Updates are not configured.";
    return;
  }
  try {
    const cached = await api("/api/update/status");
    if (cached.available) {
      $("update-status").textContent = `Version ${cached.latest} is available${cached.signed ? " (signature verified)" : ""}.`;
      $("update-apply-btn").hidden = false;
      $("update-notes").hidden = !cached.notes;
      $("update-notes").textContent = cached.notes || "";
    } else if (cached.error) {
      $("update-status").textContent = "The daily update check failed. You can try again now.";
    } else {
      $("update-status").textContent = cached.checkedAt ? `You’re on the latest version (${current}).` : "The daily update check is running. You can check now.";
    }
  } catch {
    $("update-status").textContent = "The daily update check is running. You can check now.";
  }
}

async function checkForUpdates() {
  $("update-error").hidden = true;
  $("update-check-btn").disabled = true;
  $("update-status").textContent = "Checking…";
  try {
    const data = await api("/api/update/check");
    if (!data.configured) {
      $("update-status").textContent = "Updates are not configured on this server.";
      return;
    }
    $("update-current").textContent = data.current || "—";
    $("update-target").textContent = data.target || "—";
    if (data.notes) {
      $("update-notes").hidden = false;
      $("update-notes").textContent = data.notes;
    } else {
      $("update-notes").hidden = true;
    }
    showUpdatePill(data);
    if (data.available) {
      const signed = data.signed ? " (signature verified)" : "";
      $("update-status").textContent = `Version ${data.latest} is available${signed}.`;
      $("update-apply-btn").hidden = false;
    } else {
      $("update-status").textContent = `You’re on the latest version (${data.current}).`;
      $("update-apply-btn").hidden = true;
    }
  } catch (err) {
    $("update-status").textContent = "Check failed.";
    $("update-error").hidden = false;
    $("update-error").textContent = err.message;
  } finally {
    $("update-check-btn").disabled = false;
  }
}

async function applyUpdate() {
  if (!await askConfirm("Download and install the new OwnNAS binary? The server will restart briefly.", "Install update")) {
    return;
  }
  $("update-apply-btn").disabled = true;
  $("update-check-btn").disabled = true;
  $("update-status").textContent = "Downloading and installing… OwnNAS will restart.";
  try {
    const data = await api("/api/update/apply", { method: "POST", json: {} });
    toast(`Updated to ${data.version || "new version"} — reconnecting…`);
    setTimeout(() => {
      location.reload();
    }, 1500);
  } catch (err) {
    $("update-error").hidden = false;
    $("update-error").textContent = err.message;
    $("update-status").textContent = "Install failed.";
    $("update-apply-btn").disabled = false;
    $("update-check-btn").disabled = false;
  }
}

/// The accounts as last listed in Settings → Users, by username.
let knownUsers = new Map();

async function loadUsers() {
  const data = await api("/api/users");
  const users = data.users || [];
  $("two-factor-rule").value = data.twoFactorRule || "nobody";
  $("two-factor-rule").dataset.saved = $("two-factor-rule").value;
  knownUsers = new Map(users.map((user) => [user.username, user]));
  const host = $("users-list");
  if (!users.length) {
    host.innerHTML = `<p class="muted">No accounts yet.</p>`;
    return;
  }
  host.innerHTML = `<table class="users-table">
    <thead><tr><th>User</th><th>Role</th><th></th></tr></thead>
    <tbody>
      ${users.map((user) => `
        <tr data-username="${esc(user.username)}">
          <td>${esc(user.username)}</td>
          <td>${user.isAdmin ? `<span class="pill">Admin</span>` : user.readOnly ? `<span class="muted">Read-only</span>` : `<span class="muted">Member</span>`}${user.limited ? ` <span class="muted" title="${esc(userFoldersTitle(user))}">· ${user.folders.length === 1 ? "1 folder" : `${user.folders.length} folders`}</span>` : ""}${user.twoFactor ? ` <span class="muted" title="Signs in with a code from an authenticator app">· two-factor</span>` : ""}</td>
          <td>
            <div class="user-actions">
              <button type="button" data-user-password="${esc(user.username)}">Reset password</button>
              <button type="button" data-user-admin="${esc(user.username)}" data-admin="${user.isAdmin ? "0" : "1"}">${user.isAdmin ? "Revoke admin" : "Make admin"}</button>
              ${user.isAdmin ? "" : `<button type="button" data-user-folders="${esc(user.username)}" title="Which library folders this account may see">Folders…</button>`}
              ${user.isAdmin ? "" : `<button type="button" data-user-read-only="${esc(user.username)}" data-read-only="${user.readOnly ? "0" : "1"}" title="${user.readOnly ? "Let this account change files again" : "This account can look at everything and change nothing"}">${user.readOnly ? "Allow changes" : "Make read-only"}</button>`}
              <button type="button" class="danger" data-user-remove="${esc(user.username)}">Remove</button>
            </div>
          </td>
        </tr>
      `).join("")}
    </tbody>
  </table>`;
}

/// The folders an account is limited to, one per line, for a tooltip.
function userFoldersTitle(user) {
  if (!user.folders.length) return "No folders: this account sees nothing";
  return user.folders.map((folder) => `${folder.path || "The whole library"}${folder.readOnly ? " (look only)" : ""}`).join("\n");
}

/// Settings → Users → Folders…: the whole library, or only some folders, each one where the
/// account may change things or only look. Resolves with true when saved.
function editUserFolders(user) {
  return new Promise((resolve) => {
    const dialog = document.createElement("dialog");
    dialog.className = "user-folders";
    dialog.innerHTML = `
      <h3></h3>
      <label class="user-folders-choice"><input type="radio" name="user-folders-scope" value="all"> The whole library</label>
      <label class="user-folders-choice"><input type="radio" name="user-folders-scope" value="some"> Only these folders, and nothing else</label>
      <div class="user-folders-list"></div>
      <p class="muted user-folders-note">It sees the folders above these only as the way to them. Folders inside a chosen one follow its choice unless chosen too.</p>
      <div class="dialog-actions">
        <button type="button" data-folders="add">Add a folder…</button>
        <span class="spacer"></span>
        <button type="button" data-folders="cancel">Cancel</button>
        <button type="button" data-folders="save" class="primary">Save</button>
      </div>`;
    dialog.querySelector("h3").textContent = `Folders for ${user.username}`;
    document.body.append(dialog);
    const folders = (user.folders || []).map((folder) => ({ path: folder.path, readOnly: !!folder.readOnly }));
    let limited = !!user.limited;
    let saved = false;
    const list = dialog.querySelector(".user-folders-list");
    const render = () => {
      dialog.querySelector(`input[value="${limited ? "some" : "all"}"]`).checked = true;
      dialog.querySelector('[data-folders="add"]').disabled = !limited;
      list.hidden = !limited;
      dialog.querySelector(".user-folders-note").hidden = !limited;
      list.innerHTML = folders.length
        ? folders.map((folder, index) => `<div class="user-folders-row">
            <span class="user-folders-path" title="${esc(folder.path || "The whole library")}">${esc(folder.path || state.me.rootName || "Library")}</span>
            <select data-folder-mode="${index}" aria-label="What ${esc(user.username)} may do in ${esc(folder.path || "the library")}">
              <option value="write"${folder.readOnly ? "" : " selected"}>Look and change</option>
              <option value="read"${folder.readOnly ? " selected" : ""}>Only look</option>
            </select>
            <button type="button" class="icon-btn" data-folder-remove="${index}" title="Take this folder away" aria-label="Take ${esc(folder.path || "the library")} away">✕</button>
          </div>`).join("")
        : `<p class="muted">No folders yet: until one is added, this account sees nothing.</p>`;
    };
    render();
    dialog.addEventListener("change", (event) => {
      if (event.target.name === "user-folders-scope") {
        limited = event.target.value === "some";
        render();
      }
      const mode = event.target.closest("[data-folder-mode]");
      if (mode) folders[Number(mode.dataset.folderMode)].readOnly = mode.value === "read";
    });
    dialog.addEventListener("click", async (event) => {
      const remove = event.target.closest("[data-folder-remove]");
      if (remove) {
        folders.splice(Number(remove.dataset.folderRemove), 1);
        render();
        return;
      }
      const action = event.target.closest("[data-folders]")?.dataset.folders;
      if (action === "cancel") dialog.close();
      if (action === "add") {
        const path = await pickFolder({ title: `A folder for ${user.username}`, ok: "Add" });
        if (path === null) return;
        if (!folders.some((folder) => folder.path === path)) folders.push({ path, readOnly: false });
        folders.sort((a, b) => a.path.localeCompare(b.path));
        render();
      }
      if (action === "save") {
        try {
          await api("/api/users/folders", { method: "POST", json: { username: user.username, folders: limited ? folders : null } });
          saved = true;
          dialog.close();
        } catch (err) {
          toast(err.message, true);
        }
      }
    });
    dialog.addEventListener("close", () => {
      dialog.remove();
      resolve(saved);
    });
    dialog.showModal();
  });
}

function setLibraryTab(tab) {
  const bookmarks = tab === "bookmarks";
  $("library-tab-bookmarks").setAttribute("aria-selected", bookmarks ? "true" : "false");
  $("library-tab-recent").setAttribute("aria-selected", bookmarks ? "false" : "true");
  $("library-bookmarks").hidden = !bookmarks;
  $("library-recent").hidden = bookmarks;
}

function openLibrary(tab) {
  if (!closePreview()) return;
  closeSettings();
  if (tab) setLibraryTab(tab);
  $("library").hidden = false;
  refreshLibrary().catch((err) => toast(err.message, true));
}

function libraryLabel(path) {
  if (!path) return state.me.rootName || "Library";
  const parts = path.split("/");
  return parts[parts.length - 1] || path;
}

function libraryPath(path) {
  const root = (state.me && state.me.rootName) || "Library";
  if (!path) return root;
  return `${root}/${path.split("/").map(specialFolderLabel).join("/")}`;
}

// ---- Photo details (EXIF) under the preview of a photo or video ----

const PHOTO_NAME = /\.(jpe?g|png|gif|webp|avif|heic|heif|jxl|bmp|tiff?|dng|cr2|cr3|nef|arw|raf|orf|rw2|pef|srw|mp4|m4v|mov|webm|mkv|avi|3gp|mts|m2ts)$/i;
let exifFor = null;

function exifOpen() {
  try { return localStorage.getItem("ownnas-exif-open") === "1"; } catch { return false; }
}

/// Shows (or hides) the photo details strip for what the preview shows; the details are read
/// when it is opened.
function setupExif(entry) {
  const section = $("preview-exif");
  const media = entry && !entry.dir && (["image", "video"].includes(entry.kind) || PHOTO_NAME.test(entry.name || entry.path || ""));
  section.hidden = !media;
  $("exif-details").replaceChildren();
  $("exif-summary").textContent = "";
  exifFor = media ? entry.path : null;
  const open = media && exifOpen();
  $("exif-toggle").setAttribute("aria-expanded", String(open));
  $("exif-details").hidden = !open;
  if (open) loadExif(entry.path).catch(() => {});
}

async function loadExif(path) {
  const details = $("exif-details");
  details.innerHTML = `<p class="muted">Reading…</p>`;
  const data = await api(`/api/gallery/details?path=${encodeURIComponent(path)}`);
  if (exifFor !== path) return;
  const rows = (rows) => `<dl class="exif-rows">${rows.map((row) => `<dt>${esc(row.label)}</dt><dd>${esc(row.value)}</dd>`).join("")}</dl>`;
  const place = data.location ? `<p class="exif-place">📍 <a href="https://www.openstreetmap.org/?mlat=${data.location.lat}&amp;mlon=${data.location.lon}#map=16/${data.location.lat}/${data.location.lon}" target="_blank" rel="noopener noreferrer">${data.location.lat.toFixed(5)}, ${data.location.lon.toFixed(5)}</a></p>` : "";
  details.innerHTML = place + (data.sections || []).map((section) => {
    const everything = /^All /.test(section.title);
    return everything
      ? `<details class="exif-section"><summary>${esc(section.title)} (${section.rows.length})</summary>${rows(section.rows)}</details>`
      : `<section class="exif-section"><h4>${esc(section.title)}</h4>${rows(section.rows)}</section>`;
  }).join("") || `<p class="muted">No details in this file.</p>`;
  const camera = (data.sections || []).flatMap((section) => section.rows).find((row) => row.label === "Model");
  const taken = (data.sections || []).flatMap((section) => section.rows).find((row) => row.label === "Taken");
  $("exif-summary").textContent = [taken?.value, camera?.value].filter(Boolean).join(" · ");
}

$("exif-toggle").addEventListener("click", () => {
  const open = $("exif-toggle").getAttribute("aria-expanded") !== "true";
  $("exif-toggle").setAttribute("aria-expanded", String(open));
  $("exif-details").hidden = !open;
  try { localStorage.setItem("ownnas-exif-open", open ? "1" : "0"); } catch { /* fine */ }
  if (open && exifFor) loadExif(exifFor).catch((err) => { $("exif-details").innerHTML = `<p class="muted">${esc(err.message)}</p>`; });
});

async function openEntry(entry) {
  if (!entry) return;
  if (entry.dir) {
    closeLibrary();
    await go(entry.path);
    return;
  }
  if (state.editor && state.editor.dirty && state.current && state.current.path !== entry.path) {
    if (!window.confirm("You have unsaved edits. Discard them?")) return;
    state.editor.dirty = false;
  }
  clearEditor();
  disposeActiveModelViewer();
  closeLibrary();
  state.current = entry;
  $("preview").hidden = false;
  setupExif(entry);
  $("preview-title").textContent = entry.name;
  $("preview-path").hidden = false;
  $("preview-path").textContent = libraryPath(entry.path);
  $("preview-path").title = `Show in folder: ${libraryPath(entry.path)}`;
  renderAlbumBadge([]);
  $("preview-low-quality").hidden = true;
  $("preview-meta").textContent = `${formatSize(entry.size, false)} · ${formatDate(entry.modified)}`;
  $("preview-hash").textContent = "SHA-256";
  $("preview-download").href = `/api/raw?download=1&path=${encodeURIComponent(entry.path)}`;
  $("preview-delete").textContent = inTrashPath(entry.path) ? "Delete forever" : "Move to Trash";
  const write = state.me && !state.me.readonly;
  $("tag-form").hidden = !write;
  $("comment-form").hidden = !write;
  const images = previewSequence();
  const imageIndex = images.findIndex((item) => item.path === entry.path);
  $("preview-prev").hidden = imageIndex <= 0;
  $("preview-next").hidden = imageIndex < 0 || imageIndex >= images.length - 1;
  const canEditImage = write && entry.kind === "image" && !inTrashPath(entry.path) && !NEEDS_DISPLAY.test(entry.name);
  $("preview-edit-image").hidden = !canEditImage;
  syncSimilarButton();
  if (!inTrashPath(entry.path)) {
    api("/api/recent", { method: "POST", json: { path: entry.path } }).then(() => refreshLibrary()).catch(() => {});
  }
  loadAnnotations(entry.path).catch((err) => toast(err.message, true));
  const body = $("preview-body");
  const raw = `/api/raw?path=${encodeURIComponent(entry.path)}`;
  if (entry.kind === "image" || entry.kind === "svg") {
    body.innerHTML = `<img alt="${esc(entry.name)}" src="${imageUrl(entry)}">`;
    const shown = body.querySelector("img");
    shown.addEventListener("error", () => {
      if (state.current === entry) body.innerHTML = `<p class="muted">This photo could not be shown. It can still be downloaded.</p>`;
    }, { once: true });
    if (/\.(jpe?g|heic|heif)$/i.test(entry.name)) showPhotoMotion(body, entry, shown);
  } else if (entry.kind === "video") {
    const poster = entry.thumb ? `/api/thumb?path=${encodeURIComponent(entry.path)}&v=${entry.modified}` : "";
    mountViewer(body, entry, (module) => module.mountVideo(body, entry, { poster }));
  } else if (entry.kind === "audio") {
    mountViewer(body, entry, (module) => module.mountAudio(body, entry));
  } else if (/\.(srt|vtt|ass|ssa)$/i.test(entry.name)) {
    mountViewer(body, entry, (module) => module.mountSubtitles(body, entry), () => openMetaPreview(body, entry));
  } else if (/\.(mid|midi|kar)$/i.test(entry.name)) {
    mountViewer(body, entry, (module) => module.mountMidi(body, entry), () => openMetaPreview(body, entry));
  } else if (/\.(gcode|gco|g)$/i.test(entry.name)) {
    mountViewer(body, entry, (module) => module.mountGcode(body, entry), () => openMetaPreview(body, entry));
  } else if (/\.lrc$/i.test(entry.name)) {
    mountViewer(body, entry, (module) => module.mountLyrics(body, entry), () => openMetaPreview(body, entry));
  } else if (/\.(m3u8?|pls|xspf)$/i.test(entry.name)) {
    mountViewer(body, entry, (module) => module.mountPlaylist(body, entry, { openPath: (path) => openFileByPath(path), playInPlayer: () => music().then((player) => player.playPlaylist(entry.path)).catch((err) => toast(err.message, true)) }), () => openMetaPreview(body, entry));
  } else if (/\.cue$/i.test(entry.name)) {
    mountViewer(body, entry, (module) => module.mountCue(body, entry), () => openMetaPreview(body, entry));
  } else if (/\.torrent$/i.test(entry.name)) {
    mountViewer(body, entry, (module) => module.mountTorrent(body, entry), () => openMetaPreview(body, entry));
  } else if (/\.(diff|patch)$/i.test(entry.name)) {
    mountViewer(body, entry, (module) => module.mountDiff(body, entry), () => openMetaPreview(body, entry));
  } else if (/\.(pem|crt|cer|der)$/i.test(entry.name)) {
    mountViewer(body, entry, (module) => module.mountCertificate(body, entry), () => openMetaPreview(body, entry));
  } else if (/\.(rss|atom|opml)$/i.test(entry.name)) {
    mountViewer(body, entry, (module) => module.mountFeed(body, entry), () => openMetaPreview(body, entry));
  } else if (/\.har$/i.test(entry.name)) {
    mountViewer(body, entry, (module) => module.mountHar(body, entry), () => openMetaPreview(body, entry));
  } else if (/\.plist$/i.test(entry.name)) {
    mountViewer(body, entry, (module) => module.mountPlist(body, entry), () => openMetaPreview(body, entry));
  } else if (/\.(url|webloc|desktop)$/i.test(entry.name)) {
    mountViewer(body, entry, (module) => module.mountShortcut(body, entry), () => openMetaPreview(body, entry));
  } else if (entry.kind === "pdf") {
    body.innerHTML = `<iframe title="${esc(entry.name)}" src="${raw}"></iframe>`;
  } else if (/\.ai$/i.test(entry.name)) {
    // Illustrator files are PDFs inside when saved with PDF compatibility (the default).
    const pdf = `/api/document/pdf?path=${encodeURIComponent(entry.path)}`;
    fetch(pdf, { method: "HEAD", credentials: "same-origin" }).then((response) => {
      if (state.current !== entry) return;
      if (response.ok) body.innerHTML = `<iframe title="${esc(entry.name)}" src="${pdf}"></iframe>`;
      else openMetaPreview(body, entry);
    }).catch(() => openMetaPreview(body, entry));
  } else if (/\.xlsx$/i.test(entry.name)) {
    body.innerHTML = '<p class="muted">Loading spreadsheet…</p>';
    try {
      if (entry.size > 50 * 1024 * 1024) throw new Error('Spreadsheets up to 50 MB are supported.');
      const [module, response] = await Promise.all([import('/assets/xlsx-editor.js'), fetch(`/api/xlsx?path=${encodeURIComponent(entry.path)}`, { credentials: 'same-origin', cache: 'no-store' })]);
      if (!response.ok) throw new Error('Could not load spreadsheet.');
      const bytes = new Uint8Array(await response.arrayBuffer());
      let expectedHash = response.headers.get('x-xlsx-hash');
      if (!expectedHash) throw new Error('Spreadsheet version is missing.');
      if (state.current !== entry) return;
      const editor = { dirty: false, destroy: null, path: entry.path, hash: () => expectedHash, saving: false };
      const mounted = module.mountXlsxEditor(body, bytes, {
        readonly: !write || inTrashPath(entry.path),
        name: entry.name,
        author: state.me?.username || '',
        onChange: dirty => { editor.dirty = dirty; },
        onSave: async data => {
          let binary = '';
          for (let i = 0; i < data.length; i += 8192) binary += String.fromCharCode(...data.subarray(i, i + 8192));
          editor.saving = true;
          try {
            const result = await api('/api/write-xlsx', { method: 'POST', json: { path: entry.path, data: btoa(binary), expected_hash: expectedHash } });
            expectedHash = result.hash;
          } finally { editor.saving = false; }
          if (state.editor === editor) {
            toast('Spreadsheet saved');
            invalidateFolderSizes();
            load(state.path, { keepPreview: true }).catch(err => toast(err.message, true));
          }
        },
      });
      editor.destroy = () => mounted.destroy(); editor.save = () => mounted.save(); state.editor = editor;
    } catch (err) {
      if (state.current === entry) body.innerHTML = `<p class="muted">${esc(err.message)}</p>`;
    }
  } else if (/\.odt$/i.test(entry.name)) {
    body.innerHTML = '<p class="muted">Loading document…</p>';
    try {
      if (entry.size > 25 * 1024 * 1024) throw new Error('Documents up to 25 MB are supported.');
      const [module, response] = await Promise.all([import('/assets/odt-editor.js'), fetch(`/api/odt?path=${encodeURIComponent(entry.path)}`, { credentials: 'same-origin', cache: 'no-store' })]);
      if (!response.ok) throw new Error('Could not load document.');
      const bytes = new Uint8Array(await response.arrayBuffer());
      let expectedHash = response.headers.get('x-odt-hash');
      if (!expectedHash) throw new Error('Document version is missing.');
      if (state.current !== entry) return;
      const editor = { dirty: false, destroy: null, path: entry.path, hash: () => expectedHash, saving: false };
      const mounted = module.mountOdtEditor(body, bytes, {
        readonly: !write || inTrashPath(entry.path),
        onChange: dirty => { editor.dirty = dirty; },
        onSave: async data => {
          let binary = '';
          for (let i = 0; i < data.length; i += 8192) binary += String.fromCharCode(...data.subarray(i, i + 8192));
          editor.saving = true;
          try {
            const result = await api('/api/write-odt', { method: 'POST', json: { path: entry.path, data: btoa(binary), expected_hash: expectedHash } });
            expectedHash = result.hash;
          } finally { editor.saving = false; }
          if (state.editor === editor) {
            toast('Document saved');
            invalidateFolderSizes();
            load(state.path, { keepPreview: true }).catch(err => toast(err.message, true));
          }
        },
      });
      editor.destroy = () => mounted.destroy(); editor.save = () => mounted.save(); state.editor = editor;
    } catch (err) {
      if (state.current === entry) body.innerHTML = `<p class="muted">${esc(err.message)}</p>`;
    }
  } else if (/\.docx$/i.test(entry.name)) {
    body.innerHTML = '<p class="muted">Loading document…</p>';
    try {
      if (entry.size > 25 * 1024 * 1024) throw new Error('Documents up to 25 MB are supported.');
      const [module, response] = await Promise.all([import('/assets/docx-editor.js'), fetch(`/api/docx?path=${encodeURIComponent(entry.path)}`, { credentials: 'same-origin', cache: 'no-store' })]);
      if (!response.ok) throw new Error('Could not load document.');
      const bytes = new Uint8Array(await response.arrayBuffer());
      let expectedHash = response.headers.get('x-docx-hash');
      if (!expectedHash) throw new Error('Document version is missing.');
      if (state.current !== entry) return;
      const editor = { dirty: false, destroy: null, path: entry.path, hash: () => expectedHash, saving: false };
      const mounted = module.mountDocxEditor(body, bytes, {
        readonly: !write || inTrashPath(entry.path),
        onChange: dirty => { editor.dirty = dirty; },
        onSave: async data => {
          let binary = '';
          for (let i = 0; i < data.length; i += 8192) binary += String.fromCharCode(...data.subarray(i, i + 8192));
          editor.saving = true;
          try {
            const result = await api('/api/write-docx', { method: 'POST', json: { path: entry.path, data: btoa(binary), expected_hash: expectedHash } });
            expectedHash = result.hash;
          } finally { editor.saving = false; }
          if (state.editor === editor) {
            toast('Document saved');
            invalidateFolderSizes();
            load(state.path, { keepPreview: true }).catch(err => toast(err.message, true));
          }
        },
      });
      editor.destroy = () => mounted.destroy(); editor.save = () => mounted.save(); state.editor = editor;
    } catch (err) {
      if (state.current === entry) body.innerHTML = `<p class="muted">${esc(err.message)}</p>`;
    }
  } else if (/\.mbox$/i.test(entry.name)) {
    mountViewer(body, entry, (module) => module.mountMailbox(body, entry), () => openMetaPreview(body, entry));
  } else if (/\.(eml|msg)$/i.test(entry.name)) {
    mountViewer(body, entry, (module) => module.mountMail(body, entry), () => openMetaPreview(body, entry));
  } else if (/\.(gpx|kml|kmz|geojson)$/i.test(entry.name)) {
    mountViewer(body, entry, (module) => module.mountTrack(body, entry), () => openMetaPreview(body, entry));
  } else if (/\.ics$/i.test(entry.name)) {
    mountViewer(body, entry, (module) => module.mountCalendar(body, entry), () => openMetaPreview(body, entry));
  } else if (/\.(vcf|vcard)$/i.test(entry.name)) {
    mountViewer(body, entry, (module) => module.mountContacts(body, entry), () => openMetaPreview(body, entry));
  } else if (/\.ipynb$/i.test(entry.name)) {
    mountViewer(body, entry, (module) => module.mountNotebook(body, entry, { renderMarkdown }), () => openMetaPreview(body, entry));
  } else if (/\.(ttf|otf|woff2?)$/i.test(entry.name)) {
    mountViewer(body, entry, (module) => module.mountFont(body, entry));
  } else if (/\.epub$/i.test(entry.name)) {
    mountViewer(body, entry, (module) => module.mountBook(body, entry), () => openMetaPreview(body, entry));
  } else if (/\.(djvu|djv)$/i.test(entry.name)) {
    mountViewer(body, entry, (module) => module.mountDjvu(body, entry), () => openMetaPreview(body, entry));
  } else if (/\.(cbz|cbr|cb7)$/i.test(entry.name)) {
    mountViewer(body, entry, (module) => module.mountComic(body, entry), () => openMetaPreview(body, entry));
  } else if (DOCUMENT_VIEW.test(entry.name)) {
    // A ".key" file is as often a private key as a Keynote presentation: shown as text then.
    const fallback = /\.key$/i.test(entry.name) ? () => openMetaPreview(body, entry) : null;
    mountViewer(body, entry, (module) => module.mountDocument(body, entry), fallback);
  } else if (entry.kind === "cad2d") {
    openCadPreview(body, entry, raw).catch((err) => {
      if (state.current && state.current.path === entry.path) {
        body.innerHTML = `<p class="muted">${esc(err.message || "Could not open CAD preview")}</p>`;
      }
    });
  } else if (/\.(db|sqlite|sqlite3|db3)$/i.test(entry.name)) {
    body.innerHTML = '<p class="muted">Opening database…</p>';
    try {
      const module = await import('/assets/sqlite-viewer.js');
      if (state.current !== entry) return;
      const viewer = module.mountSqliteViewer(body, { path: entry.path, api });
      state.editor = { dirty: false, destroy: () => viewer.destroy() };
    } catch (err) {
      if (state.current === entry) body.innerHTML = `<p class="muted">${esc(err.message)}</p>`;
    }
  } else if (entry.kind === "model3d") {
    openModelPreview(body, entry, raw).catch((err) => {
      if (state.current && state.current.path === entry.path) {
        body.innerHTML = `<p class="muted">${esc(err.message || "Could not open 3D preview")}</p>`;
      }
    });
  } else {
    await openMetaPreview(body, entry);
  }
}

/// The general preview: text, an archive's list, or the file's details.
async function openMetaPreview(body, entry) {
  body.innerHTML = `<p class="muted">Loading preview…</p>`;
  try {
    const meta = await api(`/api/meta?path=${encodeURIComponent(entry.path)}`);
    if (!state.current || state.current.path !== entry.path) return;
    renderMeta(body, entry, meta);
  } catch (err) {
    if (state.current && state.current.path === entry.path) {
      body.innerHTML = `<p class="muted">${esc(err.message)}</p>`;
    }
  }
}

/// A Live Photo or Motion Photo: a button under the photo plays its moment, then shows the photo again.
async function showPhotoMotion(body, entry, photo) {
  const motion = await api(`/api/photo/motion?path=${encodeURIComponent(entry.path)}`).catch(() => null);
  if (!motion || !motion.kind || state.current !== entry || !photo.isConnected) return;
  const button = document.createElement("button");
  button.type = "button";
  button.className = "motion-button";
  button.textContent = motion.kind === "live" ? "▶ Live Photo" : "▶ Motion Photo";
  const bar = document.createElement("div");
  bar.className = "motion-bar";
  bar.append(button);
  body.append(bar);
  let video = null;
  const back = () => {
    if (!video) return;
    video.pause();
    video.replaceWith(photo);
    video = null;
    button.textContent = motion.kind === "live" ? "▶ Live Photo" : "▶ Motion Photo";
  };
  button.addEventListener("click", () => {
    if (video) return back();
    video = document.createElement("video");
    video.src = motion.url;
    video.playsInline = true;
    video.autoplay = true;
    video.className = "motion-video";
    video.addEventListener("ended", back, { once: true });
    // A video this browser cannot play (iPhones film in HEVC): the moving thumbnail, which any can.
    video.addEventListener("error", () => {
      if (video && !video.dataset.clip) {
        video.dataset.clip = "1";
        video.src = `/api/photo/motion/clip?path=${encodeURIComponent(entry.path)}`;
        return;
      }
      back();
      toast("The moving part could not be played", true);
    });
    photo.replaceWith(video);
    button.textContent = "■ Photo";
  });
}

/// Documents, presentations, and spreadsheets the server reads for the preview.
const DOCUMENT_VIEW = /\.(docm|dotx|dotm|ott|ots|otp|xlsm|xltx|xltm|xlam|pptm|potx|potm|pptx|ppsx|odp|doc|ppt|pps|rtf|xls|xlsb|ods|pages|numbers|key|parquet|pq|arrow|feather|arrows|avro|jsonl|ndjson|mobi|azw|azw3|prc|fb2)$/i;

/// Opens a preview from the viewers module (formats the browser does not show by itself).
async function mountViewer(body, entry, mount, fallback = null) {
  try {
    const module = await import("/assets/viewers.js");
    if (state.current !== entry) return;
    const viewer = await mount(module);
    if (state.current !== entry) {
      if (viewer) viewer.destroy();
      return;
    }
    state.editor = { dirty: false, destroy: () => viewer && viewer.destroy() };
  } catch (err) {
    if (state.current !== entry) return;
    if (fallback) fallback();
    else body.innerHTML = `<p class="muted">${esc(err.message || "Could not open the preview")}</p>`;
  }
}

let modelViewerApi = null;
let dxfViewerApi = null;
const MODEL_VIEWER_URL = "/assets/model-viewer.js?v=4";
const DXF_VIEWER_URL = "/assets/dxf-viewer.js?v=1";

async function loadModelViewerApi() {
  if (modelViewerApi) return modelViewerApi;
  modelViewerApi = await import(MODEL_VIEWER_URL);
  return modelViewerApi;
}

async function loadDxfViewerApi() {
  if (dxfViewerApi) return dxfViewerApi;
  dxfViewerApi = await import(DXF_VIEWER_URL);
  return dxfViewerApi;
}

// A serial thumbnail queue keeps CAD conversion and GPU use bounded.
let modelThumbObserver = null;
const modelThumbQueue = [];
const queuedModelThumbs = new WeakSet();
const observedModelThumbs = new Set();
let modelThumbBusy = false;
let modelThumbDb = null;
const modelThumbMemo = new Map();
const modelThumbUrls = new Map();

function openModelThumbDb() {
  if (modelThumbDb) return modelThumbDb;
  modelThumbDb = new Promise((resolve) => {
    try {
      const request = indexedDB.open("ownnas-model-thumbnails", 1);
      request.onupgradeneeded = () => {
        const store = request.result.createObjectStore("thumbnails", { keyPath: "key" });
        store.createIndex("created", "created");
      };
      request.onsuccess = () => resolve(request.result);
      request.onerror = request.onblocked = () => resolve(null);
    } catch { resolve(null); }
  });
  return modelThumbDb;
}

async function cachedModelThumb(key) {
  const db = await openModelThumbDb();
  if (!db) return null;
  return new Promise((resolve) => {
    try {
      const request = db.transaction("thumbnails").objectStore("thumbnails").get(key);
      request.onsuccess = () => resolve(request.result?.blob || null);
      request.onerror = () => resolve(null);
    } catch { resolve(null); }
  });
}

async function storeModelThumb(key, blob) {
  const db = await openModelThumbDb();
  if (!db) return;
  try {
    const tx = db.transaction("thumbnails", "readwrite");
    const store = tx.objectStore("thumbnails");
    store.put({ key, blob, created: Date.now() });
    const count = store.count();
    count.onsuccess = () => {
      let excess = count.result - 256;
      if (excess <= 0) return;
      const cursor = store.index("created").openCursor();
      cursor.onsuccess = () => {
        if (!cursor.result || excess-- <= 0) return;
        cursor.result.delete();
        cursor.result.continue();
      };
    };
    // Storage may be unavailable or full; rendering still works without persistence.
    tx.onerror = () => {};
  } catch { /* Cache is optional. */ }
}

function modelThumbKey(el) {
  return JSON.stringify(["model-v2", state.me?.libraryId || state.me?.rootName, state.me?.username,
    el.dataset.modelPath, el.dataset.modelModified, el.dataset.modelSize]);
}

async function modelThumbBlob(el) {
  const key = modelThumbKey(el);
  if (modelThumbMemo.has(key)) return modelThumbMemo.get(key);
  const promise = (async () => {
    const cached = await cachedModelThumb(key);
    if (cached) return cached;
    const api = await loadModelViewerApi();
    const blob = await api.renderModelThumbnail({
      url: `/api/raw?path=${encodeURIComponent(el.dataset.modelPath)}`,
      name: el.dataset.modelName,
      size: Number(el.dataset.modelSize),
    });
    await storeModelThumb(key, blob);
    return blob;
  })();
  modelThumbMemo.set(key, promise);
  if (modelThumbMemo.size > 64) modelThumbMemo.delete(modelThumbMemo.keys().next().value);
  try { return await promise; }
  catch (err) { modelThumbMemo.delete(key); throw err; }
}

async function pumpModelThumbnails() {
  if (modelThumbBusy) return;
  modelThumbBusy = true;
  try {
    while (modelThumbQueue.length) {
      const el = modelThumbQueue.shift();
      if (!el.isConnected || !state.me || $("app-view").hidden) { queuedModelThumbs.delete(el); continue; }
      el.classList.add("thumbnail-loading");
      el.title = "Generating 3D thumbnail…";
      try {
        const blob = await modelThumbBlob(el);
        if (!el.isConnected) continue;
        const url = URL.createObjectURL(blob);
        modelThumbUrls.set(el, url);
        const image = document.createElement("img");
        image.alt = "";
        image.src = url;
        image.className = "model-thumbnail-image";
        el.replaceChildren(image);
        el.title = "";
      } catch (err) {
        if (el.isConnected) el.title = `3D thumbnail unavailable: ${err.message || "Could not render model"}`;
      } finally {
        el.classList.remove("thumbnail-loading");
      }
    }
  } finally { modelThumbBusy = false; }
}

function observeModelThumbnails(container) {
  for (let i = modelThumbQueue.length - 1; i >= 0; i--) {
    if (!modelThumbQueue[i].isConnected) modelThumbQueue.splice(i, 1);
  }
  for (const el of observedModelThumbs) {
    if (!el.isConnected) { modelThumbObserver?.unobserve(el); observedModelThumbs.delete(el); }
  }
  for (const [el, url] of modelThumbUrls) {
    if (!el.isConnected) { URL.revokeObjectURL(url); modelThumbUrls.delete(el); }
  }
  if (!modelThumbObserver && typeof IntersectionObserver !== "undefined") {
    modelThumbObserver = new IntersectionObserver((entries) => {
      for (const entry of entries) {
        if (!entry.isIntersecting || queuedModelThumbs.has(entry.target)) continue;
        queuedModelThumbs.add(entry.target);
        modelThumbObserver.unobserve(entry.target);
        observedModelThumbs.delete(entry.target);
        modelThumbQueue.push(entry.target);
      }
      pumpModelThumbnails();
    }, { root: document.querySelector(".explorer-content"), rootMargin: "150px" });
  }
  container.querySelectorAll("[data-model-path]").forEach((el) => {
    if (modelThumbObserver) { modelThumbObserver.observe(el); observedModelThumbs.add(el); }
    else { queuedModelThumbs.add(el); modelThumbQueue.push(el); }
  });
  if (!modelThumbObserver) pumpModelThumbnails();
}

function disposeActiveModelViewer() {
  if (modelViewerApi && modelViewerApi.disposeModelViewer) {
    modelViewerApi.disposeModelViewer();
  }
  if (dxfViewerApi && dxfViewerApi.disposeDxfViewer) {
    dxfViewerApi.disposeDxfViewer();
  }
}

function modelExt(name) {
  const lower = String(name || "").toLowerCase();
  const dot = lower.lastIndexOf(".");
  return dot >= 0 ? lower.slice(dot + 1) : "";
}

function canPreviewModel3d(name, apiMod) {
  if (apiMod && typeof apiMod.isViewableModel === "function" && apiMod.isViewableModel(name)) {
    return true;
  }
  return ["obj", "stl", "gltf", "glb", "ply", "3mf", "stp", "step", "iges", "igs"].includes(modelExt(name));
}

async function openModelPreview(body, entry, raw) {
  body.innerHTML = `<p class="muted">Loading 3D viewer…</p>`;
  const apiMod = await loadModelViewerApi();
  if (!state.current || state.current.path !== entry.path) return;
  if (!canPreviewModel3d(entry.name, apiMod)) {
    body.innerHTML = `<p class="muted">This 3D format cannot be previewed in the browser.</p>`;
    return;
  }
  body.innerHTML = "";
  await apiMod.mountModelViewer(body, { url: raw, name: entry.name });
}

async function openCadPreview(body, entry, raw) {
  body.innerHTML = `<p class="muted">Loading CAD viewer…</p>`;
  const apiMod = await loadDxfViewerApi();
  if (!state.current || state.current.path !== entry.path) return;
  body.innerHTML = "";
  await apiMod.mountDxfViewer(body, { url: raw, name: entry.name, size: entry.size });
}

async function loadAnnotations(path) {
  const notes = $("preview-notes");
  notes.hidden = false;
  setNotesExpanded(false);
  $("preview-tags").innerHTML = `<span class="notes-empty">Loading…</span>`;
  $("preview-comments").innerHTML = "";
  $("notes-summary-tags").innerHTML = `<span class="notes-empty-inline">Loading…</span>`;
  $("notes-summary-comments").hidden = true;
  const data = await api(`/api/annotations?path=${encodeURIComponent(path)}`);
  if (!state.current || state.current.path !== path) return;
  renderAnnotations(data);
}

function setNotesExpanded(expanded) {
  const notes = $("preview-notes");
  const details = $("notes-details");
  const toggle = $("notes-toggle");
  notes.dataset.expanded = expanded ? "true" : "false";
  details.hidden = !expanded;
  toggle.setAttribute("aria-expanded", expanded ? "true" : "false");
}

function renderAnnotations(data) {
  const write = state.me && !state.me.readonly;
  const tags = data.tags || [];
  const comments = data.comments || [];
  const changed = !!data.changed;
  $("notes-changed").hidden = !changed;
  $("notes-ack").hidden = !write;
  $("tag-form").hidden = !write;
  $("comment-form").hidden = !write;

  $("notes-summary-tags").innerHTML = tags.length
    ? tags.slice(0, 6).map((tag) => {
        const color = tagColor(tag);
        return `<span class="tag-badge" title="${esc(tag)}" data-css="--tag-bg:${color}">${esc(tagInitials(tag))}</span>`;
      }).join("") + (tags.length > 6 ? `<span class="notes-empty-inline">+${tags.length - 6}</span>` : "")
    : `<span class="notes-empty-inline">No tags</span>`;

  const hasComments = comments.length > 0;
  $("notes-summary-comments").hidden = !hasComments;
  $("notes-comment-count").textContent = hasComments ? String(comments.length) : "";

  $("preview-tags").innerHTML = tags.length
    ? tags.map((tag) => `<span class="tag-chip"><button type="button" class="tag-link" data-search-tag="${esc(tag)}">${esc(tag)}</button>${write ? `<button type="button" data-remove-tag="${esc(tag)}" aria-label="Remove tag ${esc(tag)}">×</button>` : ""}</span>`).join("")
    : `<span class="notes-empty">No tags yet</span>`;
  const albums = data.albums || [];
  $("preview-albums").innerHTML = albums.map((album) =>
    `<a class="tag-chip album-chip" href="#gallery/albums/${album.id}">${esc(album.name)}</a>`).join("")
    || `<span class="notes-empty">Not in any album</span>`;
  $("preview-add-album").hidden = !write || !["image", "video", "svg"].includes(state.current && state.current.kind);
  renderAlbumBadge(albums);
  renderLowQuality(write, !!data.lowQuality);
  renderVersions(data.versions);
  $("preview-comments").innerHTML = comments.length
    ? comments.map((item) => `<article class="comment-item" data-comment-id="${item.id}">
        <div class="comment-head">
          <span>${esc(item.username)} · ${esc(formatDate(item.createdAt))}</span>
          ${write ? `<button type="button" data-remove-comment="${item.id}">Remove</button>` : ""}
        </div>
        <div class="comment-body">${esc(item.body)}</div>
      </article>`).join("")
    : `<span class="notes-empty">No comments yet</span>`;
}

/// The viewer's Low quality button: marks the photo (left out of Photos, listed under Low
/// quality) or clears the mark.
function renderLowQuality(write, marked) {
  const button = $("preview-low-quality");
  const media = state.current && ["image", "video", "svg"].includes(state.current.kind) && !inTrashPath(state.current.path);
  button.hidden = !write || !media;
  button.marked = marked;
  button.textContent = marked ? "Not low quality" : "Mark as low quality";
  button.setAttribute("aria-pressed", String(marked));
  button.title = marked ? "Marked as low quality. Click to show it in Photos again" : "Mark as low quality: left out of Photos, listed under Low quality";
}

/// The album badge in the preview's head: how many albums the file is in, listed on a click.
function renderAlbumBadge(albums) {
  const badge = $("preview-album-badge");
  badge.albums = albums;
  badge.hidden = !albums.length;
  if (!albums.length) return badge.replaceChildren();
  const label = albums.length === 1 ? "In 1 album" : `In ${albums.length} albums`;
  badge.title = label;
  badge.setAttribute("aria-label", label);
  badge.replaceChildren(menuIcon("album"), Object.assign(document.createElement("span"), { textContent: String(albums.length) }));
}

/// Which photo this one was made from, and the smaller copies made from it (by SHA-256).
function renderVersions(versions) {
  const earlier = (versions && versions.earlier) || [];
  const later = (versions && versions.later) || [];
  $("preview-versions-block").hidden = !earlier.length && !later.length;
  const size = (w, h) => (w && h ? `${w} × ${h}` : "");
  const link = (path) => `<a href="#/${path.split("/").map(encodeURIComponent).join("/")}" data-open-version="${esc(path)}">${esc(path.split("/").pop())}</a>`;
  const when = (v) => `${esc(formatDate(v.createdAt))}${v.createdBy ? ` · ${esc(v.createdBy)}` : ""}`;
  $("preview-versions").innerHTML = [
    ...earlier.map(({ version: v, parentNow }) => `<div class="version">
        <span>${esc(v.operation)} from ${parentNow ? link(parentNow) : `<span title="${esc(v.parentPath)}">${esc(v.parentPath.split("/").pop())}</span> <span class="muted">(no longer in the library)</span>`} ${esc(size(v.parentWidth, v.parentHeight))}</span>
        <span class="muted">${when(v)}</span>
      </div>`),
    ...later.map(({ version: v, now }) => `<div class="version">
        <span>Smaller copy: ${now ? link(now) : `${esc(v.path.split("/").pop())} <span class="muted">(no longer in the library)</span>`} ${esc(size(v.width, v.height))}</span>
        <span class="muted">${esc(v.operation)} · ${when(v)}</span>
      </div>`),
  ].join("");
}

$("preview-versions").addEventListener("click", (event) => {
  const link = event.target.closest("[data-open-version]");
  if (!link) return;
  event.preventDefault();
  openFileByPath(link.dataset.openVersion).catch((err) => toast(err.message, true));
});

function renderMeta(body, entry, meta) {
  if (meta.text && !meta.text.binary) {
    mountTextEditor(body, entry, meta.text);
    return;
  }
  if (meta.archive) {
    mountArchiveBrowser(body, meta.archive, !!meta.archiveTruncated, entry.path);
    return;
  }
  if (meta.text?.binary && entry.size > 0) {
    mountViewer(body, entry, (module) => module.mountBytes(body, entry));
    return;
  }
  body.innerHTML = `<p class="muted">${esc(meta.note || "No inline preview for this file. Download it to open it locally.")}</p>`;
}

function mountArchiveBrowser(body, entries, truncated, archivePath) {
  const rootNode = { id: 0, name: "Contents", dir: true, children: new Map() };
  const nodes = new Map([[0, rootNode]]);
  let nextId = 1;
  for (const entry of entries || []) {
    const normalized = String(entry.name || "").replace(/\\/g, "/");
    if (!normalized || normalized.startsWith("/") || /^[a-z]:/i.test(normalized)) continue;
    const parts = normalized.split("/").filter(part => part && part !== ".");
    if (!parts.length || parts.some(part => part === "..")) continue;
    let parent = rootNode;
    for (let index = 0; index < parts.length; index++) {
      const part = parts[index];
      let child = parent.children.get(part);
      if (!child) {
        child = { id: nextId++, name: part, dir: index < parts.length - 1 || !!entry.dir, children: new Map(), size: 0 };
        parent.children.set(part, child); nodes.set(child.id, child);
      }
      if (index === parts.length - 1) {
        child.dir = !!entry.dir || child.children.size > 0;
        child.size = Number(entry.size) || 0;
        child.entry = entry.name;
      }
      parent = child;
    }
  }
  const shell = document.createElement("section"); shell.className = "archive-browser";
  const notice = document.createElement("div"); notice.className = "archive-notice";
  notice.textContent = "Archived contents · read-only · files remain compressed";
  const archiveName = String(archivePath || "").split("/").pop();
  if (state.me && !state.me.readonly && isExtractable({ name: archiveName }) && !inTrashPath(archivePath)) {
    const actions = document.createElement("div");
    actions.className = "archive-extract-actions";
    for (const [label, title, here] of [
      ["Extract in folder", "Into a folder named after the archive", false],
      ["Extract here", "Straight into the folder the archive is in", true],
    ]) {
      const unpack = document.createElement("button");
      unpack.type = "button";
      unpack.className = "archive-extract";
      unpack.textContent = label;
      unpack.title = title;
      unpack.addEventListener("click", () => {
        closePreview();
        extractEntries([{ name: archiveName, path: archivePath }], { here });
      });
      actions.append(unpack);
    }
    notice.append(actions);
  }
  const breadcrumbs = document.createElement("nav"); breadcrumbs.className = "archive-breadcrumbs"; breadcrumbs.setAttribute("aria-label", "Archive folder path");
  const list = document.createElement("ul"); list.className = "archive-list";
  const footnote = document.createElement("p"); footnote.className = "muted archive-footnote";
  shell.append(notice, breadcrumbs, list, footnote); body.replaceChildren(shell);
  let current = rootNode;
  function render() {
    breadcrumbs.replaceChildren();
    const path = [];
    let cursor = current;
    while (cursor && cursor !== rootNode) { path.unshift(cursor); cursor = cursor.parent; }
    const chain = [rootNode, ...path];
    chain.forEach((node, index) => {
      if (index) {
        const separator = document.createElement("span"); separator.textContent = "/"; separator.setAttribute("aria-hidden", "true"); breadcrumbs.append(separator);
      }
      const crumb = document.createElement("button"); crumb.type = "button"; crumb.textContent = node.name; crumb.disabled = index === chain.length - 1;
      crumb.addEventListener("click", () => { current = node; render(); }); breadcrumbs.append(crumb);
    });
    list.replaceChildren();
    const children = [...current.children.values()].sort((a, b) => Number(b.dir) - Number(a.dir) || a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: "base" }));
    if (current !== rootNode) {
      const parentRow = document.createElement("li"); parentRow.className = "archive-parent-row";
      const parentButton = document.createElement("button"); parentButton.type = "button"; parentButton.textContent = "↑ Parent folder";
      parentButton.addEventListener("click", () => { current = current.parent || rootNode; render(); });
      parentRow.append(parentButton); list.append(parentRow);
    }
    for (const child of children) {
      const row = document.createElement("li"); row.className = child.dir ? "archive-dir-row" : "archive-file-row";
      const fileUrl = !child.dir && child.entry ? `/api/archive/entry?path=${encodeURIComponent(archivePath)}&entry=${encodeURIComponent(child.entry)}` : "";
      const name = document.createElement(child.dir ? "button" : fileUrl ? "a" : "span");
      if (child.dir) {
        name.type = "button"; name.addEventListener("click", () => { current = child; render(); });
      } else if (fileUrl) {
        // Opens in a new tab: pictures, PDFs, and text show; anything else downloads.
        name.href = fileUrl; name.target = "_blank"; name.rel = "noopener"; name.title = "Open this file";
      }
      name.className = "archive-entry-name"; name.textContent = child.name; row.append(name);
      const detail = document.createElement("span"); detail.className = "muted"; detail.textContent = child.dir ? "Archived folder" : formatSize(child.size, false); row.append(detail);
      if (fileUrl) {
        const save = document.createElement("a"); save.className = "archive-entry-download"; save.href = `${fileUrl}&download=1`; save.textContent = "Download"; save.title = `Download ${child.name}`;
        row.append(save);
      }
      list.append(row);
    }
    if (!children.length) {
      const empty = document.createElement("li"); empty.className = "muted archive-empty"; empty.textContent = current === rootNode ? "This archive is empty." : "This archived folder is empty."; list.append(empty);
    }
    footnote.textContent = truncated ? "Showing the first entries only. Open a file to see it, without unpacking the rest." : "Open a folder to browse it, or a file to see it, without unpacking the rest.";
  }
  function linkParents(node, parent) {
    node.parent = parent;
    for (const child of node.children.values()) linkParents(child, node);
  }
  linkParents(rootNode, null); render();
}

function textFormat(name) {
  const lower = name.toLowerCase();
  if (lower.endsWith(".md") || lower.endsWith(".markdown")) return "markdown";
  if (/\.(ini|conf|cfg|toml|env|properties)$/.test(lower)) return "ini";
  if (lower.endsWith(".json")) return "json";
  if (lower.endsWith(".csv") || lower.endsWith(".tsv")) return "table";
  if (/\.(ya?ml|xml|html?|css|js|mjs|ts|tsx|jsx|py|rs|go|java|c|h|cpp|hpp|cs|sh|bash|zsh|ps1|sql|rb|php|lua|log|txt)$/.test(lower)) {
    return lower.endsWith(".log") ? "log" : "text";
  }
  return "text";
}

function formatLabel(format) {
  return {
    markdown: "Markdown",
    ini: "INI",
    json: "JSON",
    table: "Table",
    log: "Log",
    text: "Text",
  }[format] || "Text";
}

function tableSeparator(name, content = "") {
  if (String(name || "").toLowerCase().endsWith(".tsv")) return "\t";
  // Excel saves CSV with semicolons where the comma is the decimal mark (the agent tools read
  // them the same way): whichever is more common in the first line, outside quotes.
  let commas = 0, semicolons = 0, quoted = false;
  for (const ch of String(content || "")) {
    if (ch === '"') quoted = !quoted;
    else if (!quoted && (ch === "\n" || ch === "\r")) break;
    else if (!quoted && ch === ",") commas += 1;
    else if (!quoted && ch === ";") semicolons += 1;
  }
  return semicolons > commas ? ";" : ",";
}

function isEditableFormat(format) {
  return format === "markdown" || format === "table" || format === "text" || format === "json" || format === "ini" || format === "log";
}

function mountTextEditor(body, entry, text) {
  const format = textFormat(entry.name);
  const sep = tableSeparator(entry.name, text.content);
  state.editor = {
    path: entry.path,
    name: entry.name,
    format,
    original: text.content,
    content: text.content,
    truncated: !!text.truncated,
    mode: "view",
    dirty: false,
    sep,
    // How the file is written, so saving changes only what was edited: its character set
    // (when not UTF-8, such as a CSV from Excel on Windows) and, for tables, its layout.
    encoding: text.encoding || null,
    // The version opened (and then saved): a save over a newer file is refused.
    hash: text.hash || null,
    shape: format === "table" ? csvShape(text.content, sep) : null,
    saving: false,
  };
  paintTextEditor(body);
}

function paintTextEditor(body = $("preview-body")) {
  const ed = state.editor;
  if (!ed || !body) return;
  const write = state.me && !state.me.readonly && !ed.truncated && isEditableFormat(ed.format);
  const editing = write && ed.mode === "edit";
  const actions = [];
  if (write) {
    if (ed.format === "markdown") {
      actions.push(`<button type="button" data-editor="mode" data-mode="view" class="${ed.mode === "view" ? "is-active" : ""}">Preview</button>`);
      actions.push(`<button type="button" data-editor="mode" data-mode="edit" class="${ed.mode === "edit" ? "is-active" : ""}">Edit</button>`);
    } else if (!editing) {
      actions.push(`<button type="button" data-editor="mode" data-mode="edit">Edit</button>`);
    } else {
      actions.push(`<button type="button" data-editor="mode" data-mode="view">Done</button>`);
    }
    if (ed.format === "table" && editing) {
      actions.push(`<button type="button" data-editor="add-row">Add row</button>`);
      actions.push(`<button type="button" data-editor="add-col">Add column</button>`);
      actions.push(`<button type="button" data-editor="del-row">Remove row</button>`);
      actions.push(`<button type="button" data-editor="del-col">Remove column</button>`);
    }
    actions.push(`<button type="button" data-editor="save" ${ed.dirty && !ed.saving ? "" : "disabled"}>Save</button>`);
  }
  let main = "";
  if (editing && ed.format === "table") {
    main = renderCsvEditor(ed.content, ed.sep);
  } else if (editing) {
    main = `<textarea class="text-editor-area" data-editor-input spellcheck="true">${esc(ed.content)}</textarea>`;
  } else if (ed.format === "table") {
    main = renderTable(ed.content, ed.sep);
  } else if (ed.format === "json") {
    let pretty = ed.content;
    try { pretty = JSON.stringify(JSON.parse(pretty), null, 2); } catch { /* keep */ }
    main = `<pre class="text-code">${esc(pretty)}</pre>`;
  } else if (ed.format === "markdown") {
    main = `<div class="md-preview">${renderMarkdown(ed.content, parentPath(state.current?.path || ""))}</div>`;
  } else if (ed.format === "ini") {
    main = `<pre class="text-code ini-preview">${renderIni(ed.content)}</pre>`;
  } else {
    main = renderLinedText(ed.content, ed.format === "log");
  }
  const lines = ed.content ? ed.content.split(/\r?\n/).length : 0;
  body.innerHTML = `<div class="text-viewer format-${ed.format}${editing ? " is-editing" : ""}">
    <div class="text-viewer-bar">
      <div class="text-viewer-meta">
        <span class="pill">${esc(formatLabel(ed.format))}</span>
        <span class="muted">${lines} line${lines === 1 ? "" : "s"}</span>
        ${ed.dirty ? `<span class="editor-dirty">Unsaved</span>` : ""}
      </div>
      <div class="text-viewer-actions">${actions.join("")}</div>
    </div>
    ${main}
    ${ed.truncated ? `<p class="muted text-viewer-note">Preview truncated — editing is disabled for this file.</p>` : ""}
  </div>`;
}

function syncEditorFromDom() {
  const ed = state.editor;
  if (!ed || ed.mode !== "edit") return;
  if (ed.format === "table") {
    const wrap = $("preview-body").querySelector("[data-csv-editor]");
    if (!wrap) return;
    ed.content = serializeCsv(readCsvGrid(wrap), ed.sep, ed.shape);
  } else {
    const area = $("preview-body").querySelector("[data-editor-input]");
    if (!area) return;
    ed.content = area.value;
  }
  ed.dirty = ed.content !== ed.original;
}

function markEditorDirty() {
  const ed = state.editor;
  if (!ed) return;
  syncEditorFromDom();
  const dirty = ed.dirty;
  const saveBtn = $("preview-body").querySelector("[data-editor='save']");
  if (saveBtn) saveBtn.disabled = !dirty || ed.saving;
  const flag = $("preview-body").querySelector(".editor-dirty");
  if (dirty && !flag) {
    const meta = $("preview-body").querySelector(".text-viewer-meta");
    if (meta) meta.insertAdjacentHTML("beforeend", `<span class="editor-dirty">Unsaved</span>`);
  } else if (!dirty && flag) {
    flag.remove();
  }
}

async function saveEditor() {
  const ed = state.editor;
  if (!ed || ed.saving) return;
  if (ed.save) return ed.save();
  syncEditorFromDom();
  if (!ed.dirty) return;
  if (ed.content.length > 1024 * 1024) {
    toast("This file is too large to save in the editor (1 MB max)", true);
    return;
  }
  ed.saving = true;
  paintTextEditor();
  try {
    const result = await api("/api/write", { method: "POST", json: { path: ed.path, content: ed.content, ...(ed.encoding ? { encoding: ed.encoding } : {}), ...(ed.hash ? { expected_hash: ed.hash } : {}) } });
    if (result?.hash) ed.hash = result.hash;
    ed.original = ed.content;
    ed.dirty = false;
    ed.saving = false;
    toast("Saved");
    const path = ed.path;
    await load(state.path, { keepPreview: true });
    if (state.current && state.current.path === path) {
      const entry = state.entries.find((item) => item.path === path) || state.current;
      state.current = entry;
      $("preview-meta").textContent = `${formatSize(entry.size, false)} · ${formatDate(entry.modified)}`;
      paintTextEditor();
      loadAnnotations(path).catch(() => {});
    }
  } catch (err) {
    ed.saving = false;
    paintTextEditor();
    toast(err.message, true);
    if (/changed somewhere else/.test(err.message)) $("preview-changed").hidden = false;
  }
}

function parseCsv(text, sep) {
  const rows = readCsvRows(text, sep);
  if (!rows.length) rows.push([""]);
  const width = Math.max(1, ...rows.map((r) => r.length));
  return rows.map((r) => {
    const next = r.slice();
    while (next.length < width) next.push("");
    return next;
  });
}

/** The rows of a CSV text as written: each as wide as it is in the file. */
function readCsvRows(text, sep, raws = null) {
  const rows = [];
  let row = [];
  let cell = "";
  let i = 0;
  let inQuotes = false;
  const input = String(text || "").replace(/^\uFEFF/, "");
  // Each cell's text as the file has it (quotes included), in `raws` when asked for.
  let rawRow = [];
  let start = 0;
  const endCell = (lineEnd) => {
    if (!raws) return;
    let raw = input.slice(start, i);
    if (lineEnd && raw.endsWith("\r")) raw = raw.slice(0, -1);
    rawRow.push(raw);
    start = i + 1;
  };
  while (i < input.length) {
    const ch = input[i];
    if (inQuotes) {
      if (ch === '"') {
        if (input[i + 1] === '"') {
          cell += '"';
          i += 2;
          continue;
        }
        inQuotes = false;
        i += 1;
        continue;
      }
      cell += ch;
      i += 1;
      continue;
    }
    if (ch === '"') {
      inQuotes = true;
      i += 1;
      continue;
    }
    if (ch === sep) {
      row.push(cell);
      endCell(false);
      cell = "";
      i += 1;
      continue;
    }
    if (ch === "\n") {
      row.push(cell);
      rows.push(row);
      endCell(true);
      if (raws) raws.push(rawRow);
      rawRow = [];
      row = [];
      cell = "";
      i += 1;
      continue;
    }
    if (ch === "\r") {
      i += 1;
      continue;
    }
    cell += ch;
    i += 1;
  }
  if (cell.length || row.length) {
    row.push(cell);
    rows.push(row);
    endCell(true);
    if (raws) raws.push(rawRow);
  }
  return rows;
}

/** How a CSV text is written: its byte order mark, line breaks, whether it ends with one, and
 *  how wide each row is (the editor shows every row as wide as the widest). */
function csvShape(text, sep) {
  const input = String(text || "");
  const raws = [];
  const values = readCsvRows(input, sep, raws);
  const widths = values.map((row) => row.length);
  const firstBreak = input.indexOf("\n");
  return {
    bom: input.startsWith("\uFEFF") ? "\uFEFF" : "",
    eol: firstBreak > 0 && input[firstBreak - 1] === "\r" ? "\r\n" : "\n",
    finalBreak: /\n$/.test(input),
    widths,
    width: Math.max(1, ...widths),
    // Each cell as it was read and as it was written, so cells left alone are written the same.
    values,
    raws,
  };
}

/** Rows as CSV text. With the file's shape, it is written the same way: rows keep their own
 *  width (unless columns were added or removed), and the line breaks and BOM stay. */
function serializeCsv(rows, sep, shape) {
  const width = Math.max(0, ...rows.map((row) => row.length));
  const sameColumns = !!shape && width === shape.width;
  const lines = rows.map((row, index) => {
    let cells = row;
    if (sameColumns && index < shape.widths.length) {
      let end = row.length;
      while (end > shape.widths[index] && String(row[end - 1] ?? "") === "") end -= 1;
      cells = row.slice(0, end);
    }
    return cells.map((value, column) => {
      const cell = String(value ?? "");
      if (shape && shape.values[index]?.[column] === cell && shape.raws[index]?.[column] !== undefined) {
        return shape.raws[index][column];
      }
      if (/["\r\n]/.test(cell) || cell.includes(sep)) {
        return `"${cell.replace(/"/g, '""')}"`;
      }
      return cell;
    }).join(sep);
  });
  if (!shape) return lines.join("\n");
  return shape.bom + lines.join(shape.eol) + (shape.finalBreak && lines.length ? shape.eol : "");
}

function readCsvGrid(wrap) {
  return [...wrap.querySelectorAll("tr")].map((tr) =>
    [...tr.querySelectorAll("input")].map((input) => input.value)
  );
}

function renderCsvEditor(content, sep) {
  const rows = parseCsv(content, sep);
  const body = rows.map((row, r) =>
    `<tr>${row.map((cell, c) =>
      `<td><input type="text" data-r="${r}" data-c="${c}" value="${escAttr(cell)}" spellcheck="false"></td>`
    ).join("")}</tr>`
  ).join("");
  return `<div class="table-wrap csv-editor" data-csv-editor><table><tbody>${body}</tbody></table></div>`;
}

function escAttr(value) {
  return esc(value).replace(/`/g, "&#96;");
}

function mutateCsvGrid(action) {
  const ed = state.editor;
  if (!ed || ed.format !== "table") return;
  syncEditorFromDom();
  let rows = parseCsv(ed.content, ed.sep);
  const width = rows[0] ? rows[0].length : 1;
  if (action === "add-row") {
    rows.push(Array.from({ length: width }, () => ""));
  } else if (action === "add-col") {
    rows = rows.map((row) => row.concat([""]));
  } else if (action === "del-row") {
    if (rows.length > 1) rows.pop();
  } else if (action === "del-col") {
    if (width > 1) rows = rows.map((row) => row.slice(0, -1));
  }
  ed.content = serializeCsv(rows, ed.sep, ed.shape);
  ed.dirty = ed.content !== ed.original;
  paintTextEditor();
}

function renderLinedText(content, soft) {
  const lines = content.split(/\r?\n/);
  const rows = lines.map((line, index) => {
    const text = line.length ? esc(line) : " ";
    return `<div class="text-line${soft ? " soft" : ""}"><span class="ln">${index + 1}</span><code>${text}</code></div>`;
  }).join("");
  return `<div class="text-lines">${rows || `<div class="text-line"><span class="ln">1</span><code> </code></div>`}</div>`;
}

function renderIni(content) {
  return content.split(/\r?\n/).map((line) => {
    if (/^\s*$/.test(line)) return " ";
    if (/^\s*[#;]/.test(line)) return `<span class="tok-comment">${esc(line)}</span>`;
    if (/^\s*\[[^\]]*\]\s*$/.test(line)) return `<span class="tok-section">${esc(line)}</span>`;
    const match = line.match(/^(\s*)([^=]+?)(\s*=\s*)(.*)$/);
    if (!match) return esc(line);
    return `${esc(match[1])}<span class="tok-key">${esc(match[2])}</span><span class="tok-eq">${esc(match[3])}</span><span class="tok-value">${esc(match[4])}</span>`;
  }).join("\n");
}

/// `base` is the library folder the Markdown file is in, for its pictures (`![](attachments/a.png)`).
function renderMarkdown(source, base = "") {
  const lines = source.replace(/\r\n/g, "\n").split("\n");
  const out = [];
  let i = 0;
  // Front matter (colour, pinned, properties) is for apps, not for reading.
  if (lines[0] === "---") {
    const end = lines.indexOf("---", 1);
    if (end > 0) i = end + 1;
  }
  let inCode = false;
  let code = [];
  let list = null;

  function closeList() {
    if (!list) return;
    out.push(`</${list}>`);
    list = null;
  }

  function inlineMd(text) {
    let html = esc(text);
    html = html.replace(/`([^`]+)`/g, "<code>$1</code>");
    html = html.replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>");
    html = html.replace(/(^|[^*\w])\*([^*\n]+)\*(?!\*)/g, "$1<em>$2</em>");
    html = html.replace(/(^|\s)_([^_\s](?:[^_\n]*[^_\s])?)_(?=$|[\s.,;:!?)])/g, "$1<em>$2</em>");
    // Pictures in the library, relative to the file (only the library's: the page loads nothing else).
    html = html.replace(/!\[([^\]]*)\]\(([^)\s]+)\)/g, (whole, alt, src) => {
      const target = markdownPath(base, unescapeHtml(src));
      return target === null ? whole : `<img class="md-image" src="/api/raw?path=${encodeURIComponent(target)}" alt="${alt}" loading="lazy">`;
    });
    html = html.replace(/\[([^\]]+)\]\((https?:\/\/[^)\s]+)\)/g, '<a href="$2" target="_blank" rel="noopener noreferrer">$1</a>');
    // [[Note]], [[Note|shown as]], [[Note#part]]: opens that note.
    html = html.replace(/\[\[([^\]|#\n]+)(?:#[^\]|\n]*)?(?:\|([^\]\n]+))?\]\]/g, (_, target, shown) => `<a href="#" class="md-wikilink" data-wiki="${target.trim()}">${(shown || target).trim()}</a>`);
    return html;
  }

  while (i < lines.length) {
    const line = lines[i];
    if (line.startsWith("```")) {
      if (inCode) {
        out.push(`<pre class="text-code"><code>${esc(code.join("\n"))}</code></pre>`);
        code = [];
        inCode = false;
      } else {
        closeList();
        inCode = true;
      }
      i += 1;
      continue;
    }
    if (inCode) {
      code.push(line);
      i += 1;
      continue;
    }
    if (/^\s*$/.test(line)) {
      closeList();
      i += 1;
      continue;
    }
    // A table: a row of cells between |, then a line of dashes (with : for alignment).
    const separator = /^\s*\|?\s*:?-{3,}:?\s*(\|\s*:?-{3,}:?\s*)*\|?\s*$/;
    if (line.includes("|") && i + 1 < lines.length && separator.test(lines[i + 1]) && lines[i + 1].includes("-")) {
      closeList();
      const cells = (row) => row.trim().replace(/^\|/, "").replace(/(?<!\\)\|$/, "").split(/(?<!\\)\|/).map((cell) => cell.trim().replace(/\\\|/g, "|"));
      const aligns = cells(lines[i + 1]).map((cell) => (cell.startsWith(":") && cell.endsWith(":") ? "center" : cell.endsWith(":") ? "right" : cell.startsWith(":") ? "left" : ""));
      const cell = (tag, text, index) => `<${tag}${aligns[index] ? ` style="text-align:${aligns[index]}"` : ""}>${inlineMd(text)}</${tag}>`;
      const head = cells(line).map((text, index) => cell("th", text, index)).join("");
      const rows = [];
      i += 2;
      while (i < lines.length && lines[i].includes("|") && !/^\s*$/.test(lines[i])) {
        rows.push(`<tr>${cells(lines[i]).map((text, index) => cell("td", text, index)).join("")}</tr>`);
        i += 1;
      }
      out.push(`<div class="md-table-wrap"><table class="md-table"><thead><tr>${head}</tr></thead><tbody>${rows.join("")}</tbody></table></div>`);
      continue;
    }
    const heading = line.match(/^(#{1,3})\s+(.*)$/);
    if (heading) {
      closeList();
      const level = heading[1].length;
      out.push(`<h${level + 2}>${inlineMd(heading[2])}</h${level + 2}>`);
      i += 1;
      continue;
    }
    if (/^---+$/.test(line.trim())) {
      closeList();
      out.push("<hr>");
      i += 1;
      continue;
    }
    const quote = line.match(/^>\s?(.*)$/);
    if (quote) {
      closeList();
      out.push(`<blockquote>${inlineMd(quote[1])}</blockquote>`);
      i += 1;
      continue;
    }
    const unordered = line.match(/^\s*[-*+]\s+(.*)$/);
    if (unordered) {
      if (list !== "ul") {
        closeList();
        list = "ul";
        out.push("<ul>");
      }
      const task = unordered[1].match(/^\[( |x|X)\]\s+(.*)$/);
      out.push(task
        ? `<li class="md-task"><input type="checkbox" disabled${task[1] === " " ? "" : " checked"}> ${inlineMd(task[2])}</li>`
        : `<li>${inlineMd(unordered[1])}</li>`);
      i += 1;
      continue;
    }
    const ordered = line.match(/^\s*\d+\.\s+(.*)$/);
    if (ordered) {
      if (list !== "ol") {
        closeList();
        list = "ol";
        out.push("<ol>");
      }
      out.push(`<li>${inlineMd(ordered[1])}</li>`);
      i += 1;
      continue;
    }
    closeList();
    out.push(`<p>${inlineMd(line)}</p>`);
    i += 1;
  }
  if (inCode) out.push(`<pre class="text-code"><code>${esc(code.join("\n"))}</code></pre>`);
  closeList();
  return out.join("") || "<p class=\"muted\">Empty file</p>";
}

/// The library path a Markdown link points to, from the file's folder; null for one outside.
function markdownPath(base, src) {
  if (/^[a-z][a-z0-9+.-]*:/i.test(src) || src.startsWith("//")) return null;
  let decoded = src;
  try { decoded = decodeURIComponent(src); } catch { /* keep */ }
  const parts = decoded.startsWith("/") ? [] : (base ? base.split("/") : []);
  for (const part of decoded.split("/")) {
    if (!part || part === ".") continue;
    if (part === "..") {
      if (!parts.length) return null;
      parts.pop();
    } else parts.push(part);
  }
  return parts.join("/");
}

function unescapeHtml(text) {
  return text.replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&quot;/g, '"').replace(/&#39;/g, "'").replace(/&amp;/g, "&");
}

function renderTable(content, separator) {
  const rows = parseCsv(content, separator).slice(0, 200);
  const html = rows.map((row) => `<tr>${row.map((cell) => `<td>${esc(cell)}</td>`).join("")}</tr>`);
  return `<div class="table-wrap"><table>${html.join("")}</table></div>`;
}

function fileExtension(name) {
  const base = String(name || "");
  const index = base.lastIndexOf(".");
  // Leading-dot names like ".gitignore" have no extension unless another dot follows.
  if (index <= 0 || index === base.length - 1) return "";
  return base.slice(index + 1).toLowerCase();
}

function extensionLabel(ext) {
  return ext ? `.${ext}` : "(none)";
}

function askText(title, label, value, okLabel, options = {}) {
  $("text-title").textContent = title;
  $("text-label-copy").textContent = label;
  $("text-input").value = value || "";
  $("text-input").type = options.password ? "password" : "text";
  $("text-input").autocomplete = options.password ? "current-password" : "off";
  $("text-ok").textContent = okLabel || "Save";
  const warning = $("text-warning");
  const originalName = options.watchExtensionFrom || "";
  const updateWarning = () => {
    if (!originalName) {
      warning.hidden = true;
      warning.textContent = "";
      return;
    }
    const next = $("text-input").value.trim();
    const fromExt = fileExtension(originalName);
    const toExt = fileExtension(next);
    if (next && fromExt !== toExt) {
      warning.hidden = false;
      warning.textContent = `Extension changes from ${extensionLabel(fromExt)} to ${extensionLabel(toExt)}.`;
    } else {
      warning.hidden = true;
      warning.textContent = "";
    }
  };
  updateWarning();
  const dialog = $("text-dialog");
  // Avoid a previous OK/Cancel sticking around when Escape closes the dialog.
  dialog.returnValue = "";
  dialog.showModal();
  $("text-input").focus();
  $("text-input").select();
  $("text-input").addEventListener("input", updateWarning);
  return new Promise((resolve) => {
    const onCancel = () => {
      dialog.returnValue = "cancel";
    };
    dialog.addEventListener("cancel", onCancel, { once: true });
    dialog.addEventListener("close", () => {
      dialog.removeEventListener("cancel", onCancel);
      $("text-input").removeEventListener("input", updateWarning);
      warning.hidden = true;
      warning.textContent = "";
      resolve(dialog.returnValue === "ok" ? $("text-input").value : null);
    }, { once: true });
  });
}

function askConfirm(message, okLabel) {
  $("confirm-copy").textContent = message;
  $("confirm-ok").textContent = okLabel || "OK";
  const dialog = $("confirm-dialog");
  dialog.showModal();
  return new Promise((resolve) => {
    dialog.addEventListener("close", () => resolve(dialog.returnValue === "ok"), { once: true });
  });
}

/// Protects items from deletion (folders with `contents`: everything in them too), or allows it again.
async function setProtection(entries, protect, contents = false) {
  await api("/api/protect", { method: "POST", json: { paths: entries.map((entry) => entry.path), protect, contents } });
  const what = entries.length === 1 ? `“${entries[0].name}”` : `${entries.length} items`;
  toast(protect ? `${what} protected from deletion` : `${what} can be deleted again`);
  await load(state.path);
}

async function renameEntry(entry) {
  await renameEntries([entry]);
}

async function deleteEntry(entry) {
  await deleteEntries([entry]);
}

async function deleteEntries(entries) {
  if (!entries.length) return;
  const kept = entries.find((entry) => entry.protected);
  if (kept) {
    toast(kept.protected === "inside"
      ? `“${kept.name}” is in a folder protected from deletion`
      : `“${kept.name}” is protected from deletion. Choose Allow deletion first.`, true);
    return;
  }
  const forever = entries.every((entry) => inTrashPath(entry.path));
  const message = forever
    ? (entries.length === 1
      ? `Permanently delete “${entries[0].name}”? This cannot be undone.`
      : `Permanently delete ${entries.length} items? This cannot be undone.`)
    : (entries.length === 1
      ? `Move “${entries[0].name}” to the Trash?`
      : `Move ${entries.length} items to the Trash?`);
  if (!await askConfirm(message, forever ? "Delete forever" : "Move to Trash")) return;
  for (const entry of entries) {
    await api(`/api/entry?path=${encodeURIComponent(entry.path)}`, { method: "DELETE" });
  }
  toast(forever
    ? (entries.length === 1 ? "Deleted forever" : `Deleted ${entries.length} items forever`)
    : (entries.length === 1 ? "Moved to Trash" : `Moved ${entries.length} items to Trash`));
  invalidateFolderSizes();
  await load(state.path);
}

/// Deletes photos (into the Trash) and remembers their contents (SHA-256), so phones never back
/// them up again, even while they are still on a phone. Returns how many, or 0 when cancelled.
const RESIZABLE = /\.(jpe?g|png|webp|bmp|tiff?)$/i;

/// Photos the browser cannot show itself (camera RAW, JPEG XL, HEIC, AVIF): the server converts them.
const NEEDS_DISPLAY = /\.(cr2|cr3|crw|nef|nrw|arw|srf|sr2|dng|raf|orf|rw2|rwl|pef|srw|x3f|3fr|iiq|erf|mef|mos|kdc|dcr|jxl|heic|heif|avif|psd|xcf|kra|ora|afphoto|afdesign|sketch|procreate|cdr|eps|epsf|tga|dds|exr|hdr|qoi|pbm|pgm|ppm|pnm|pam|ff|icns)$/i;

/// Where the browser can load a photo from.
function imageUrl(entry) {
  const path = encodeURIComponent(entry.path);
  return NEEDS_DISPLAY.test(entry.name || entry.path || "")
    ? `/api/display?path=${path}&v=${entry.modified || 0}`
    : `/api/raw?path=${path}&t=${entry.modified || Date.now()}`;
}

function isResizable(entry) {
  return !!entry && !entry.dir && entry.kind === "image" && RESIZABLE.test(entry.name || entry.path || "");
}

const RESIZE_PRESETS = [
  ["Small", { mode: "long", long: 1280 }],
  ["Medium", { mode: "long", long: 1920 }],
  ["Large", { mode: "long", long: 2560 }],
  ["4K", { mode: "long", long: 3840 }],
  ["Half", { mode: "percent", percent: 50 }],
  ["Quarter", { mode: "percent", percent: 25 }],
];

/// Asks how to make photos smaller, then does it one photo at a time (in the jobs panel), as
/// copies beside them or in their place. Resolves with how many were resized.
async function resizeImages(paths) {
  paths = (paths || []).filter((path) => RESIZABLE.test(path));
  if (!paths.length) {
    toast("Only JPEG, PNG, WebP, BMP, and TIFF photos can be resized", true);
    return 0;
  }
  const dialog = $("resize-dialog");
  const one = paths.length === 1;
  const field = (id) => $(id);
  const mode = () => dialog.querySelector('input[name="resize-mode"]:checked').value;
  let shown = null;
  $("resize-title").textContent = one ? `Resize “${paths[0].split("/").pop()}”` : `Resize ${paths.length} photos`;
  $("resize-current").textContent = one ? "Reading the photo…" : "Each keeps its shape. Photos already that small are left as they are.";
  $("resize-presets").innerHTML = RESIZE_PRESETS.map(([label, preset], index) =>
    `<button type="button" data-resize-preset="${index}">${label}${preset.long ? ` · ${preset.long}` : ` · ${preset.percent}%`}</button>`).join("");

  // What the choice asks for, and (for one photo) the size it makes.
  const choice = () => {
    const number = (id) => Math.round(Number(field(id).value));
    if (mode() === "percent") return { percent: number("resize-percent") };
    if (mode() === "long") return { width: number("resize-long"), height: number("resize-long") };
    return { width: number("resize-width"), height: number("resize-height") };
  };
  const paint = () => {
    const wanted = choice();
    const result = $("resize-result");
    result.classList.remove("is-error");
    const presetIndex = RESIZE_PRESETS.findIndex(([, preset]) => preset.mode === mode()
      && (preset.mode === "percent" ? Number(field("resize-percent").value) === preset.percent : Number(field("resize-long").value) === preset.long));
    dialog.querySelectorAll("[data-resize-preset]").forEach((button) => button.setAttribute("aria-pressed", String(Number(button.dataset.resizePreset) === presetIndex)));
    $("resize-quality-value").value = field("resize-quality").value;
    const valid = wanted.percent !== undefined ? wanted.percent >= 1 && wanted.percent <= 99 : wanted.width >= 16 && wanted.height >= 16;
    $("resize-ok").disabled = !valid;
    if (!valid) {
      result.textContent = wanted.percent !== undefined ? "Choose 1% to 99%" : "Choose at least 16 pixels";
      result.classList.add("is-error");
      return;
    }
    if (!shown) {
      result.textContent = "";
      return;
    }
    const [w, h] = shown;
    const scale = wanted.percent !== undefined ? wanted.percent / 100 : Math.min(wanted.width / w, wanted.height / h);
    if (scale >= 1) {
      result.textContent = "It is that small already: choose a smaller size";
      result.classList.add("is-error");
      $("resize-ok").disabled = true;
      return;
    }
    result.textContent = `${w} × ${h} → ${Math.max(1, Math.round(w * scale))} × ${Math.max(1, Math.round(h * scale))}`;
  };
  if (one) {
    api(`/api/meta?path=${encodeURIComponent(paths[0])}`).then((meta) => {
      if (meta.width && meta.height) {
        shown = [meta.width, meta.height];
        $("resize-current").textContent = `Now ${meta.width} × ${meta.height}, ${formatSize(meta.size)}`;
      } else {
        $("resize-current").textContent = formatSize(meta.size);
      }
      paint();
    }).catch(() => { $("resize-current").textContent = ""; });
  }
  paint();
  dialog.returnValue = "";
  dialog.showModal();
  const ok = await new Promise((resolve) => {
    const click = (event) => {
      const preset = event.target.closest("[data-resize-preset]");
      if (!preset) return;
      const [, chosen] = RESIZE_PRESETS[Number(preset.dataset.resizePreset)];
      dialog.querySelector(`input[name="resize-mode"][value="${chosen.mode}"]`).checked = true;
      if (chosen.long) field("resize-long").value = chosen.long;
      if (chosen.percent) field("resize-percent").value = chosen.percent;
      paint();
    };
    // Typing a size picks its line.
    const input = (event) => {
      const row = event.target.closest(".resize-row");
      if (row && event.target.type === "number") row.querySelector('input[type="radio"]').checked = true;
      paint();
    };
    dialog.addEventListener("click", click);
    dialog.addEventListener("input", input);
    dialog.addEventListener("close", () => {
      dialog.removeEventListener("click", click);
      dialog.removeEventListener("input", input);
      resolve(dialog.returnValue === "ok");
    }, { once: true });
  });
  if (!ok) return 0;
  const wanted = choice();
  const replace = dialog.querySelector('input[name="resize-output"]:checked').value === "replace";
  const quality = Number(field("resize-quality").value);

  const id = `resize-${++jobState.seq}`;
  let cancelled = false;
  const job = (done) => upsertJob(id, {
    title: replace ? "Resize photos" : "Make smaller copies",
    detail: one ? paths[0].split("/").pop() : `${Math.min(done + 1, paths.length)} of ${paths.length}`,
    percent: (done / paths.length) * 100,
    cancelable: true,
    onCancel: () => { cancelled = true; },
  });
  let resized = 0;
  const problems = [];
  try {
    for (const [index, path] of paths.entries()) {
      if (cancelled) break;
      job(index);
      try {
        const data = await api("/api/images/resize", { method: "POST", json: { paths: [path], ...wanted, quality, replace } });
        resized += (data.resized || []).length;
        problems.push(...(data.problems || []));
      } catch (err) {
        problems.push({ path, error: err.message });
      }
    }
  } finally {
    removeJob(id);
  }
  if (resized) toast(`${replace ? "Resized" : "Made smaller copies of"} ${resized === 1 ? "1 photo" : `${resized} photos`}`);
  if (problems.length) {
    const first = problems[0];
    toast(`${problems.length === 1 ? first.path.split("/").pop() : `${problems.length} photos`}: ${first.error}`, true);
  }
  if (resized) {
    if (state.me && !location.hash.startsWith("#gallery")) await load(state.path, { keepPreview: true }).catch(() => {});
    galleryApi?.refresh();
    if (state.current && paths.includes(state.current.path)) loadAnnotations(state.current.path).catch(() => {});
  }
  return resized;
}

const VIDEO_SPEEDS = [0.5, 1, 1.5, 2, 4, 8, 16];

function clock(seconds) {
  const total = Math.max(0, Math.round(seconds));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = String(total % 60).padStart(2, "0");
  return h ? `${h}:${String(m).padStart(2, "0")}:${s}` : `${m}:${s}`;
}

/// Asks how to convert videos (format, size, speed, sound), then has the server make each one
/// beside its original, following them in the jobs panel. `focus` is "speed" or "format".
async function convertVideos(paths, focus = "format") {
  if (!paths.length) return 0;
  const dialog = $("video-dialog");
  const one = paths.length === 1;
  let info = null;
  $("video-title").textContent = focus === "speed"
    ? (one ? `Change the speed of “${paths[0].split("/").pop()}”` : `Change the speed of ${paths.length} videos`)
    : (one ? `Convert “${paths[0].split("/").pop()}”` : `Convert ${paths.length} videos`);
  $("video-current").textContent = one ? "Reading the video…" : "Each one becomes a new file beside it.";
  $("video-speed").value = focus === "speed" ? "2" : "1";
  $("video-format").value = focus === "speed" ? "same" : "mp4";
  $("video-height").value = "";
  $("video-fps").value = "";
  $("video-audio").checked = true;
  $("video-speeds").innerHTML = VIDEO_SPEEDS.map((speed) => `<button type="button" data-video-speed="${speed}">${speed}×</button>`).join("");
  const plan = () => ({
    speed: Number($("video-speed").value) || 1,
    format: $("video-format").value,
    height: $("video-height").value ? Number($("video-height").value) : null,
    fps: $("video-fps").value ? Number($("video-fps").value) : null,
    audio: $("video-audio").checked,
  });
  const paint = () => {
    const wanted = plan();
    dialog.querySelectorAll("[data-video-speed]").forEach((button) => button.setAttribute("aria-pressed", String(Number(button.dataset.videoSpeed) === wanted.speed)));
    const soundless = wanted.format === "gif";
    const soundOnly = wanted.format === "mp3" || wanted.format === "m4a";
    $("video-audio").disabled = soundless || soundOnly || (info && info.hasAudio === false);
    $("video-height").disabled = soundOnly;
    $("video-fps").disabled = soundOnly;
    const result = $("video-result");
    result.classList.remove("is-error");
    let problem = "";
    if (!(wanted.speed >= 0.25 && wanted.speed <= 16)) problem = "Choose a speed from 0.25× to 16×";
    else if (wanted.format === "same" && wanted.speed === 1 && !wanted.height && !wanted.fps && wanted.audio) problem = "Choose a speed, a format, a size, or a frame rate";
    else if (soundOnly && info && info.hasAudio === false) problem = "This video has no sound to keep";
    $("video-ok").disabled = !!problem;
    if (problem) {
      result.textContent = problem;
      result.classList.add("is-error");
    } else if (info && info.duration) {
      result.textContent = wanted.speed === 1 ? `${clock(info.duration)} long` : `${clock(info.duration)} → ${clock(info.duration / wanted.speed)}`;
    } else {
      result.textContent = "";
    }
  };
  if (one) {
    api(`/api/meta?path=${encodeURIComponent(paths[0])}`).then((meta) => {
      info = meta;
      $("video-current").textContent = [meta.duration ? `${clock(meta.duration)} long` : "", formatSize(meta.size), meta.hasAudio === false ? "no sound" : ""].filter(Boolean).join(", ");
      paint();
    }).catch(() => { $("video-current").textContent = ""; });
  }
  paint();
  dialog.returnValue = "";
  dialog.showModal();
  if (focus === "speed") $("video-speed").focus();
  const ok = await new Promise((resolve) => {
    const click = (event) => {
      const speed = event.target.closest("[data-video-speed]");
      if (!speed) return;
      $("video-speed").value = speed.dataset.videoSpeed;
      paint();
    };
    dialog.addEventListener("click", click);
    dialog.addEventListener("input", paint);
    dialog.addEventListener("change", paint);
    dialog.addEventListener("close", () => {
      dialog.removeEventListener("click", click);
      dialog.removeEventListener("input", paint);
      dialog.removeEventListener("change", paint);
      resolve(dialog.returnValue === "ok");
    }, { once: true });
  });
  if (!ok) return 0;
  const wanted = plan();
  if (wanted.format === "gif" || wanted.format === "mp3" || wanted.format === "m4a") wanted.audio = wanted.format !== "gif";
  if (wanted.format === "mp3" || wanted.format === "m4a") wanted.fps = null;
  let made = 0;
  const problems = [];
  for (const [index, path] of paths.entries()) {
    const id = `video-${++jobState.seq}`;
    const name = path.split("/").pop();
    let job;
    try {
      job = (await api("/api/videos/convert", { method: "POST", json: { path, ...wanted } })).job;
    } catch (err) {
      problems.push({ path, error: err.message });
      continue;
    }
    let cancelled = false;
    const show = (progress) => upsertJob(id, {
      title: paths.length > 1 ? `Convert videos (${index + 1} of ${paths.length})` : "Convert video",
      detail: `${name} → ${job.output.split("/").pop()}`,
      percent: progress * 100,
      cancelable: true,
      onCancel: () => {
        cancelled = true;
        api(`/api/videos/job?id=${encodeURIComponent(job.id)}`, { method: "DELETE" }).catch(() => {});
      },
    });
    show(0);
    try {
      while (!job.done) {
        await new Promise((resolve) => setTimeout(resolve, 1000));
        job = (await api(`/api/videos/job?id=${encodeURIComponent(job.id)}`)).job;
        show(job.progress || 0);
      }
    } catch (err) {
      job = { ...job, error: err.message };
    } finally {
      removeJob(id);
    }
    if (cancelled) break;
    if (job.error) problems.push({ path, error: job.error });
    else made += 1;
  }
  if (made) toast(made === 1 ? "The video is ready" : `${made} videos are ready`);
  if (problems.length) toast(`${problems.length === 1 ? problems[0].path.split("/").pop() : `${problems.length} videos`}: ${problems[0].error}`, true);
  if (made) {
    if (state.me && !location.hash.startsWith("#gallery")) await load(state.path, { keepPreview: true }).catch(() => {});
    galleryApi?.refresh();
  }
  return made;
}

async function deleteAndBlock(paths) {
  if (!paths.length) return 0;
  const what = paths.length === 1 ? `“${paths[0].split("/").pop()}”` : `${paths.length} photos and videos`;
  const ok = await askConfirm(
    `Delete ${what} and never back ${paths.length === 1 ? "it" : "them"} up again? ${paths.length === 1 ? "It goes" : "They go"} to the Trash, and phones skip ${paths.length === 1 ? "it" : "them"} even if still on the phone. You can allow ${paths.length === 1 ? "it" : "them"} again in Settings → Gallery → Phone backups.`,
    "Delete",
  );
  if (!ok) return 0;
  const data = await api("/api/backup/blocked", { method: "POST", json: { paths, delete: true } });
  const problems = data.problems || [];
  if (data.blocked) toast(`Deleted ${data.blocked === 1 ? "1 photo" : `${data.blocked} photos`}; phones won't back ${data.blocked === 1 ? "it" : "them"} up again`);
  if (problems.length) toast(`${problems[0].path}: ${problems[0].error}`, true);
  refreshBlocked(true).catch(() => {});
  return data.blocked;
}

let blockedLoadedAt = 0;

/// Settings → Gallery → Phone backups: photos deleted on the server that phones skip.
async function refreshBlocked(force = false) {
  if (!force && Date.now() - blockedLoadedAt < 30_000) return;
  blockedLoadedAt = Date.now();
  const data = await api("/api/backup/blocked");
  const photos = data.photos || [];
  const box = $("backup-blocked");
  box.hidden = photos.length === 0;
  $("backup-blocked-count").textContent = photos.length === 1
    ? "1 photo or video deleted here is not backed up again, even while it is still on a phone."
    : `${photos.length} photos and videos deleted here are not backed up again, even while they are still on a phone.`;
  const write = !!(state.me && !state.me.readonly);
  $("backup-blocked-list").replaceChildren(...photos.map((photo) => {
    const row = document.createElement("li");
    const img = document.createElement("img");
    img.alt = "";
    img.loading = "lazy";
    img.src = `/api/backup/blocked/preview?sha256=${encodeURIComponent(photo.sha256)}`;
    img.addEventListener("error", () => img.classList.add("missing"), { once: true });
    const text = document.createElement("div");
    text.className = "backup-blocked-text";
    const name = document.createElement("strong");
    name.textContent = photo.name;
    const detail = document.createElement("span");
    detail.className = "muted";
    detail.textContent = [
      formatSize(photo.size, false),
      photo.takenAt ? `taken ${new Date(photo.takenAt * 1000).toLocaleDateString(undefined, { timeZone: "UTC" })}` : "",
      `deleted ${formatDate(photo.blockedAt)}${photo.blockedBy ? ` by ${photo.blockedBy}` : ""}`,
    ].filter(Boolean).join(" · ");
    const where = document.createElement("span");
    where.className = "muted backup-blocked-path";
    where.textContent = photo.path;
    where.title = `SHA-256 ${photo.sha256}`;
    text.append(name, detail, where);
    row.append(img, text);
    if (write) {
      const allow = document.createElement("button");
      allow.type = "button";
      allow.textContent = "Allow again";
      allow.title = "Phones that still have it back it up again";
      allow.addEventListener("click", async () => {
        try {
          await api(`/api/backup/blocked?sha256=${encodeURIComponent(photo.sha256)}`, { method: "DELETE" });
          toast(`Phones can back up “${photo.name}” again`);
          refreshBlocked(true).catch(() => {});
        } catch (err) {
          toast(err.message, true);
        }
      });
      row.append(allow);
    }
    return row;
  }));
}

async function downloadEntries(entries) {
  if (!entries.length) {
    toast("Select a file or folder to download", true);
    return;
  }
  if (entries.length === 1 && !entries[0].dir) {
    location.href = `/api/raw?download=1&path=${encodeURIComponent(entries[0].path)}`;
    return;
  }
  const label = entries.length === 1
    ? entries[0].name
    : `${entries.length} items`;
  const fallbackName = entries.length === 1
    ? `${entries[0].name}.zip`
    : `ownnas-${entries.length}-items.zip`;
  await downloadZipBlob({
    url: "/api/download",
    method: "POST",
    body: JSON.stringify({ paths: entries.map((entry) => entry.path) }),
    preparing: `Compressing ${label}…`,
    fallbackName,
    doneToast: entries.length === 1 ? "Download started" : `Downloading ${entries.length} items`,
  });
}

function showStatus(title, detail = "", percent = null) {
  upsertJob("transfer", {
    title,
    detail,
    percent,
    cancelable: true,
    onCancel: () => cancelActiveTransfer(),
  });
}

function hideStatus() {
  removeJob("transfer");
}

const jobState = {
  items: new Map(),
  hidden: false,
  seq: 0,
};

function upsertJob(id, { title, detail = "", stats = "", percent = null, cancelable = false, onCancel = null, problem = false, lines = [], actions = [] }) {
  const existing = jobState.items.get(id) || {};
  jobState.items.set(id, {
    id,
    title,
    detail,
    stats,
    percent,
    cancelable,
    onCancel: onCancel || existing.onCancel || null,
    problem,
    lines,
    actions,
  });
  if (!jobState.hidden) renderJobsPanel(true);
  else syncJobsButton();
}

function removeJob(id) {
  jobState.items.delete(id);
  renderJobsPanel(!jobState.hidden);
}

function syncJobsButton() {
  const btn = $("jobs-btn");
  const count = jobState.items.size;
  btn.hidden = count === 0;
  const badge = $("jobs-count");
  if (count > 0) {
    badge.hidden = false;
    badge.textContent = String(count);
  } else {
    badge.hidden = true;
  }
}

function renderJobsPanel(show) {
  const panel = $("jobs-panel");
  const list = $("jobs-list");
  const items = [...jobState.items.values()];
  syncJobsButton();
  if (!items.length) {
    panel.hidden = true;
    list.innerHTML = "";
    return;
  }
  // Each item is replaced only when it changed: rebuilding the whole list on every progress tick
  // replaced the buttons under the pointer, so a click on Dismiss (or Retry) could get lost.
  const rendered = items.map((job) => {
    const pct = job.percent;
    const barClass = pct == null ? "status-bar indeterminate" : "status-bar";
    const width = pct == null ? "" : ` data-css="width:${Math.max(0, Math.min(100, Math.round(pct)))}%"`;
    const cancel = job.cancelable
      ? `<button type="button" data-job-cancel="${esc(job.id)}">Cancel</button>`
      : "";
    const lines = job.lines.length
      ? `<ul class="jobs-item-lines">${job.lines.map((line) => `<li>${esc(line)}</li>`).join("")}</ul>`
      : "";
    const actions = job.actions.length
      ? `<div class="jobs-item-actions">${job.actions.map((action, index) => `<button type="button" data-job-action="${index}">${esc(action.label)}</button>`).join("")}</div>`
      : "";
    return `<li class="jobs-item${job.problem ? " problem" : ""}" data-job="${esc(job.id)}">
      <div class="jobs-item-head">
        <span class="jobs-item-title">${esc(job.title)}</span>
        ${cancel}
      </div>
      <span class="jobs-item-detail">${esc(job.detail || "")}</span>
      ${job.stats ? `<span class="jobs-item-stats">${esc(job.stats)}</span>` : ""}
      <div class="status-track"><div class="${barClass}"${width}></div></div>
      ${lines}
      ${actions}
    </li>`;
  });
  const keep = new Set(items.map((job) => job.id));
  for (const node of [...list.children]) {
    if (!keep.has(node.dataset.job)) node.remove();
  }
  items.forEach((job, index) => {
    const html = rendered[index];
    let node = [...list.children].find((child) => child.dataset.job === job.id);
    if (!node || node.dataset.html !== html) {
      const holder = document.createElement("template");
      holder.innerHTML = html.trim();
      const fresh = holder.content.firstElementChild;
      fresh.dataset.html = html;
      if (node) node.replaceWith(fresh);
      node = fresh;
    }
    if (list.children[index] !== node) list.insertBefore(node, list.children[index] || null);
  });
  panel.hidden = !show || jobState.hidden;
}

function openJobsPanel() {
  jobState.hidden = false;
  renderJobsPanel(true);
}

function cancelActiveDownload() {
  if (!activeDownload) return;
  const xhr = activeDownload;
  activeDownload = null;
  xhr.abort();
}

function cancelActiveUpload() {
  uploadAbort = true;
  if (!activeUpload) return;
  const xhr = activeUpload;
  activeUpload = null;
  xhr.abort();
}

function cancelActiveTransfer() {
  cancelActiveDownload();
  cancelActiveUpload();
}

function downloadZipBlob({ url, method = "GET", body = null, preparing, fallbackName, doneToast }) {
  return new Promise((resolve, reject) => {
    if (activeDownload) cancelActiveDownload();
    showStatus(preparing || "Preparing archive…", "This can take a moment for large folders");
    const xhr = new XMLHttpRequest();
    activeDownload = xhr;
    xhr.open(method, url);
    xhr.responseType = "blob";
    xhr.withCredentials = true;
    xhr.setRequestHeader("X-OwnNAS", "1");
    if (body != null) xhr.setRequestHeader("Content-Type", "application/json");
    let receiving = false;
    let cancelled = false;
    xhr.onprogress = (event) => {
      if (cancelled) return;
      if (!event.lengthComputable || !event.total) {
        if (receiving) showStatus("Downloading…", "Receiving archive");
        return;
      }
      receiving = true;
      const percent = (event.loaded / event.total) * 100;
      showStatus("Downloading…", `${Math.round(percent)}% · ${formatSize(event.loaded, false)} of ${formatSize(event.total, false)}`, percent);
    };
    xhr.onreadystatechange = () => {
      if (cancelled) return;
      if (xhr.readyState === XMLHttpRequest.HEADERS_RECEIVED && xhr.status >= 200 && xhr.status < 300) {
        receiving = true;
        showStatus("Downloading…", "Receiving archive");
      }
    };
    xhr.onload = async () => {
      if (activeDownload === xhr) activeDownload = null;
      try {
        if (xhr.status === 401) {
          showLogin("");
          throw new Error("Sign in required");
        }
        if (xhr.status < 200 || xhr.status >= 300) {
          let message = "Download failed";
          try {
            const text = await (xhr.response instanceof Blob ? xhr.response.text() : Promise.resolve(""));
            const data = JSON.parse(text || "");
            message = data.error || message;
          } catch { /* keep */ }
          throw new Error(message);
        }
        let filename = fallbackName || "download.zip";
        const disposition = xhr.getResponseHeader("content-disposition") || "";
        const match = disposition.match(/filename\*=UTF-8''([^;]+)|filename=\"([^\"]+)\"/i);
        if (match) {
          filename = decodeURIComponent((match[1] || match[2] || filename).trim());
        }
        const objectUrl = URL.createObjectURL(xhr.response);
        const link = document.createElement("a");
        link.href = objectUrl;
        link.download = filename;
        document.body.appendChild(link);
        link.click();
        link.remove();
        URL.revokeObjectURL(objectUrl);
        if (doneToast) toast(doneToast);
        resolve();
      } catch (err) {
        reject(err);
      } finally {
        hideStatus();
      }
    };
    xhr.onerror = () => {
      if (activeDownload === xhr) activeDownload = null;
      hideStatus();
      reject(new Error("Download failed"));
    };
    xhr.onabort = () => {
      cancelled = true;
      if (activeDownload === xhr) activeDownload = null;
      hideStatus();
      const err = new Error("Download cancelled");
      err.cancel = true;
      reject(err);
    };
    xhr.send(body);
  });
}

async function restoreEntries(entries) {
  if (!entries.length) return;
  for (const entry of entries) {
    await api("/api/restore", { method: "POST", json: { path: entry.path } });
  }
  toast(entries.length === 1 ? "Restored" : `Restored ${entries.length} items`);
  invalidateFolderSizes();
  await load(state.path);
}

async function emptyTrash() {
  if (!await askConfirm("Empty the Trash? Every item in it will be permanently deleted.", "Empty Trash")) return;
  const result = await api("/api/trash/empty", { method: "POST" });
  // The Trash's share of the disk changed: measure again.
  api("/api/storage/measure", { method: "POST" }).then(paintStorage).catch(() => {});
  toast(result.removed ? `Emptied ${result.removed} item(s)` : "Trash was already empty");
  $("trash-pill").hidden = true;
  invalidateFolderSizes();
  await load(state.path);
}

async function duplicateEntries(entries) {
  for (const entry of entries) {
    await api("/api/duplicate", { method: "POST", json: { path: entry.path } });
  }
  toast(entries.length === 1 ? "Duplicated" : `Duplicated ${entries.length} items`);
  invalidateFolderSizes();
  await load(state.path);
}

async function moveEntries(entries) {
  if (!entries.length) return;
  const fallback = state.path.includes("/") ? state.path.slice(0, state.path.lastIndexOf("/")) : "";
  const dest = await askText("Move", "Destination folder (empty for the library root)", fallback, "Move");
  if (dest === null) return;
  for (const entry of entries) {
    await api("/api/move", { method: "POST", json: { path: entry.path, dest } });
  }
  toast(entries.length === 1 ? "Moved" : `Moved ${entries.length} items`);
  invalidateFolderSizes();
  await load(state.path);
}

function joinRel(parent, name) {
  return parent ? `${parent}/${name}` : name;
}


const NEW_FILE_KINDS = {
  docx: { label: "Word document", ext: "docx", defaultName: "Untitled" },
  odt: { label: "OpenDocument text", ext: "odt", defaultName: "Untitled" },
  xlsx: { label: "Excel spreadsheet", ext: "xlsx", defaultName: "Untitled" },
  md: { label: "Markdown", ext: "md", defaultName: "Untitled" },
  txt: { label: "Text", ext: "txt", defaultName: "Untitled" },
  csv: { label: "CSV", ext: "csv", defaultName: "Untitled" },
  json: { label: "JSON", ext: "json", defaultName: "Untitled" },
  html: { label: "HTML", ext: "html", defaultName: "Untitled" },
};

function syncCreateFileName(kind, forceDefault) {
  const meta = NEW_FILE_KINDS[kind] || NEW_FILE_KINDS.md;
  const input = $("create-file-name");
  const current = input.value.trim();
  const stem = (() => {
    if (!current || forceDefault) return meta.defaultName;
    const dot = current.lastIndexOf(".");
    if (dot > 0) return current.slice(0, dot);
    return current;
  })();
  input.value = `${stem}.${meta.ext}`;
}

function askCreateFile(preferredKind) {
  const dialog = $("create-file-dialog");
  const kindSelect = $("create-file-kind");
  const kinds = Object.keys(NEW_FILE_KINDS);
  kindSelect.value = kinds.includes(preferredKind) ? preferredKind : "md";
  syncCreateFileName(kindSelect.value, true);
  dialog.returnValue = "";
  dialog.showModal();
  $("create-file-name").focus();
  $("create-file-name").select();
  return new Promise((resolve) => {
    const onCancel = () => {
      dialog.returnValue = "cancel";
    };
    const onKind = () => syncCreateFileName(kindSelect.value, false);
    kindSelect.addEventListener("change", onKind);
    dialog.addEventListener("cancel", onCancel, { once: true });
    dialog.addEventListener("close", () => {
      dialog.removeEventListener("cancel", onCancel);
      kindSelect.removeEventListener("change", onKind);
      if (dialog.returnValue !== "ok") {
        resolve(null);
        return;
      }
      resolve({
        kind: kindSelect.value,
        name: $("create-file-name").value.trim(),
      });
    }, { once: true });
  });
}

async function createFile(preferredKind) {
  const choice = await askCreateFile(preferredKind);
  if (!choice || !choice.name) return;
  const data = await api("/api/create", {
    method: "POST",
    json: { path: state.path, name: choice.name, kind: choice.kind },
  });
  toast("File created");
  invalidateFolderSizes();
  await load(state.path);
  const created = state.entries.find((entry) => entry.path === data.path);
  if (created) openEntry(created).catch((err) => toast(err.message, true));
}

async function createFolderWithSelection(entries) {
  const items = (entries || []).filter((entry) => entry && entry.path);
  if (items.length < 2) return;
  const name = (await askText("New folder with selection", "Folder name", "New folder", "Create") || "").trim();
  if (!name) return;
  // Create the destination first, then move the captured selection into it.
  await api("/api/mkdir", { method: "POST", json: { path: state.path, name } });
  const dest = joinRel(state.path, name);
  let moved = 0;
  try {
    for (const entry of items) {
      if (entry.path === dest || entry.path.startsWith(`${dest}/`)) {
        throw new Error(`“${entry.name}” cannot be moved inside itself`);
      }
      await api("/api/move", { method: "POST", json: { path: entry.path, dest } });
      moved += 1;
    }
  } finally {
    invalidateFolderSizes();
    await load(state.path);
  }
  toast(moved === items.length
    ? `Moved ${moved} items into “${name}”`
    : `Moved ${moved} of ${items.length} items into “${name}”`);
}

async function pasteClipboard(dest) {
  const clip = state.clipboard;
  if (!clip || !clip.items.length) return;
  if (clip.items.some((item) => item.remote)) {
    await pasteToPlace({ remote: "", path: dest });
    return;
  }
  const remaining = [];
  let done = 0;
  let error = null;
  for (let index = 0; index < clip.items.length; index += 1) {
    const item = clip.items[index];
    if (clip.mode === "cut" && parentPath(item.path) === dest) continue;
    if (item.dir && (dest === item.path || dest.startsWith(`${item.path}/`))) {
      error = new Error(`“${item.name}” cannot be pasted inside itself`);
      remaining.push(...clip.items.slice(index));
      break;
    }
    try {
      const url = clip.mode === "cut" ? "/api/move" : "/api/copy";
      await api(url, { method: "POST", json: { path: item.path, dest } });
      done += 1;
    } catch (err) {
      error = err;
      remaining.push(...clip.items.slice(index));
      break;
    }
  }
  // A paste empties the clipboard; anything that failed stays so it can be retried. If
  // nothing needed pasting (all already here), keep it for pasting somewhere else.
  if (error || done) {
    state.clipboard = remaining.length ? { mode: clip.mode, items: remaining } : null;
    renderClipboard();
    paintSelection();
  }
  invalidateFolderSizes();
  await load(state.path);
  if (error) toast(error.message, true);
  else if (done) toast(clip.mode === "cut" ? "Moved" : "Copied");
  else toast("Already in this folder");
}

/// A file or folder name as the server will store it: exactly as it is, unless the server's disk
/// cannot take it (it says what that is, in /api/me's `names`). Then only what cannot be stored
/// changes: tabs and line breaks (long e-mail subjects are folded with them) become spaces,
/// other control characters go, \ becomes -, on a Windows server also < > : " | ? * and a dot
/// or space at the end, and a name longer than the disk allows is shortened (keeping the
/// extension).
function safeUploadPart(part) {
  const rules = (state.me && state.me.names) || { windows: false, maxBytes: 255 };
  let name = part.replace(/[\t\r\n]+/g, " ").replace(/[\u0000-\u001f\u007f]/g, "").replace(/\\/g, "-");
  if (rules.windows) name = name.replace(/[<>:"|?*]/g, "-").replace(/[ .]+$/, "");
  const bytes = (text) => new TextEncoder().encode(text).length;
  const most = rules.maxBytes || 255;
  if (bytes(name) > most) {
    const dot = name.lastIndexOf(".");
    const extension = dot > 0 && name.length - dot <= 16 ? name.slice(dot) : "";
    let stem = name.slice(0, name.length - extension.length);
    while (stem && bytes(stem + extension) > most) stem = [...stem].slice(0, -1).join("");
    name = stem + extension;
  }
  return name === "." || name === ".." || !name ? "unnamed" : name;
}

/// A path to upload to, each part made safe (see safeUploadPart).
function safeUploadPath(path) {
  return path.split("/").filter((part) => part !== "").map(safeUploadPart).join("/");
}

function uploadFiles(fileList, names, destination = state.path) {
  const files = [...fileList].map((file, index) => ({
    file,
    name: (names && names[index]) || file.webkitRelativePath || file.name,
  }));
  if (!files.length) return Promise.resolve({ saved: 0, skipped: 0 });
  return sendUploads(files, destination);
}

function conflictNote(item, info) {
  if (info.dir) return "A folder with this name is already here. Keep both saves the upload under a new name.";
  const incomingSecs = Math.floor(item.file.lastModified / 1000);
  const here = `Already here: ${formatSize(info.size, false)}, ${formatDate(info.modified)}`;
  const incoming = `This upload: ${formatSize(item.file.size, false)}, ${formatDate(incomingSecs)}`;
  let which = "Both have the same date.";
  if (info.modified < incomingSecs) which = "The file already here is older.";
  else if (info.modified > incomingSecs) which = "This upload is older.";
  return `${here}. ${incoming}. ${which}`;
}

/// The conflict dialog is one element, so uploads running at the same time take turns with it.
let uploadConflictTurn = Promise.resolve();

function askUploadConflict(item, info) {
  const turn = uploadConflictTurn.then(() => showUploadConflict(item, info));
  uploadConflictTurn = turn.catch(() => {});
  return turn;
}

function showUploadConflict(item, info) {
  const label = item.name;
  $("conflict-copy").textContent = info.dir
    ? `A folder named “${label}” already exists.`
    : `“${label}” already exists.`;
  $("conflict-meta").textContent = conflictNote(item, info);
  $("conflict-rest").checked = false;
  for (const value of ["keep-newer", "overwrite", "archive-older", "archive-existing"]) {
    const button = document.querySelector(`#conflict-dialog button[value="${value}"]`);
    button.hidden = !!info.dir;
  }
  const dialog = $("conflict-dialog");
  dialog.showModal();
  const first = [...dialog.querySelectorAll("button")].find((button) => !button.hidden && button.value !== "cancel");
  if (first) first.focus();
  return new Promise((resolve) => {
    dialog.addEventListener("close", () => {
      const choice = dialog.returnValue;
      if (!choice || choice === "cancel") resolve(null);
      else resolve({ choice, rest: $("conflict-rest").checked });
    }, { once: true });
  });
}

/// Smaller files are often the same on purpose (templates, licences, settings, empty markers),
/// so only photos and videos are looked for at any size.
const COPY_CHECK_LEAST = 100 * 1024;

/// The files among `files` that the library already has (same contents, anywhere outside the
/// Trash), by their index, with where: photos and videos of any size, other files from 100 KB.
/// Only files with the size of something in the library are read and hashed, so a batch of new
/// files costs one question to the server.
async function findCopies(files, progress, stopped) {
  const module = await import("/assets/photo-upload.js");
  const media = files.map((item, index) => ({ item, index })).filter(({ item }) => item.file.size > 0 && (module.MEDIA.test(item.name) || item.file.size >= COPY_CHECK_LEAST));
  const copies = new Map();
  if (!media.length) return copies;
  const sizes = [...new Set(media.map(({ item }) => item.file.size))];
  const known = new Set();
  for (let at = 0; at < sizes.length; at += 5000) {
    const answer = await api("/api/upload/same-size", { method: "POST", json: { sizes: sizes.slice(at, at + 5000) } });
    for (const size of answer.sizes || []) known.add(size);
  }
  const toHash = media.filter(({ item }) => known.has(item.file.size));
  const hashed = [];
  for (const [done, entry] of toHash.entries()) {
    if (stopped()) return copies;
    progress(done, toHash.length, entry.item.name);
    const sha256 = await module.hashFile(entry.item.file, stopped);
    if (sha256) hashed.push({ ...entry, sha256 });
  }
  for (let at = 0; at < hashed.length; at += 500) {
    const part = hashed.slice(at, at + 500);
    const answer = await api("/api/upload/duplicates", { method: "POST", json: { files: part.map(({ item, sha256 }) => ({ size: item.file.size, sha256 })) } });
    part.forEach((entry, i) => {
      const copy = answer.copies?.[i];
      if (copy) copies.set(entry.index, copy);
    });
  }
  return copies;
}

/// Asks what to do with files the library has already: "skip", "upload", or null to cancel.
function askCopies(files, copies) {
  const count = copies.size;
  const what = count === 1 ? "file is" : "files are";
  $("media-copies-copy").textContent = `${count} ${what} already on the server, with exactly the same contents.${files.length > count ? " The other files upload as usual." : ""}`;
  const rows = [...copies].slice(0, 200).map(([index, path]) => {
    const row = document.createElement("li");
    const name = document.createElement("span");
    name.className = "media-copies-name";
    name.textContent = files[index].name;
    const where = document.createElement("span");
    where.className = "muted media-copies-where";
    where.textContent = `already in ${parentPath(path) || (state.me && state.me.rootName) || "Library"}/${path.split("/").pop()}`;
    row.append(name, where);
    return row;
  });
  if (count > 200) {
    const more = document.createElement("li");
    more.className = "muted";
    more.textContent = `and ${count - 200} more`;
    rows.push(more);
  }
  $("media-copies-list").replaceChildren(...rows);
  const dialog = $("media-copies-dialog");
  dialog.showModal();
  dialog.querySelector('button[value="skip"]').focus();
  return new Promise((resolve) => {
    dialog.addEventListener("close", () => {
      const choice = dialog.returnValue;
      resolve(choice === "skip" || choice === "upload" ? choice : null);
    }, { once: true });
  });
}

function choiceFits(choice, info) {
  if (!info.dir) return true;
  return choice === "keep" || choice === "ignore";
}

/// "Use this choice for the remaining files" for one upload: one answer for files and one for
/// folders, since a folder can only be kept beside or left alone. An answer that suits both covers
/// both; one that does not (such as Replace) covers files, and the first folder asks once more.
function uploadChoiceMemory() {
  const kept = { file: null, dir: null };
  return {
    get(info) {
      return (info.dir ? kept.dir : kept.file) || null;
    },
    remember(choice, info) {
      if (info.dir) {
        kept.dir = choice;
        kept.file ??= choice;
      } else {
        kept.file = choice;
        if (choiceFits(choice, { dir: true })) kept.dir ??= choice;
      }
    },
  };
}

/// The server takes this many names a request (it refuses lists over 5000).
const UPLOAD_CHECK_CHUNK = 1000;

/// What is already in the destination under each name, asked a part at a time, so a folder of
/// any size can be uploaded.
async function uploadStatuses(destination, names) {
  const byName = new Map();
  for (let start = 0; start < names.length; start += UPLOAD_CHECK_CHUNK) {
    const plan = await api("/api/upload/conflicts", {
      method: "POST",
      json: { path: destination, names: names.slice(start, start + UPLOAD_CHECK_CHUNK) },
    });
    for (const item of plan.items || []) byName.set(item.name, item);
  }
  return byName;
}

async function sendUploads(files, destination = state.path) {
  // Names the server cannot store are adjusted first, so checks, logs and uploads agree.
  let adjusted = 0;
  files = files.map((item) => {
    const safe = safeUploadPath(item.name);
    if (safe === item.name) return item;
    adjusted += 1;
    return { ...item, name: safe };
  });
  if (adjusted) toast(`${adjusted} ${adjusted === 1 ? "name had" : "names had"} characters the server can't store (such as tabs or line breaks), so ${adjusted === 1 ? "it was" : "they were"} adjusted`);
  const batch = startUploadLog(files, destination);
  let byName = new Map();
  let planError = null;
  try {
    byName = await uploadStatuses(destination, files.map((item) => item.name));
  } catch (err) {
    planError = err;
  }
  const rest = uploadChoiceMemory();
  // The remembered answer when there is one, else the person's, remembered when they say so.
  // Asked again after the dialog closes, since another file's answer may have come meanwhile.
  const decide = async (item, info) => {
    if (item.choice && choiceFits(item.choice, info)) return item.choice;
    if (rest.get(info)) return rest.get(info);
    hideStatus();
    const answer = await askUploadConflict(item, info);
    if (!answer) throw cancelledError();
    if (answer.rest) rest.remember(answer.choice, info);
    return answer.choice;
  };
  let saved = 0;
  let skipped = 0;
  const failures = [];
  const totalBytes = files.reduce((sum, item) => sum + item.file.size, 0) || 1;
  let loadedBefore = 0;
  // Bytes actually sent (skipped files do not count), for the speed.
  let sentBefore = 0;
  const meter = transferMeter();
  let shownAt = 0;
  let speed = null;
  uploadAbort = false;
  const updateProgress = (item, index, loaded) => {
    const done = loadedBefore + loaded;
    const overall = (done / totalBytes) * 100;
    const measured = meter(sentBefore + loaded);
    // The numbers change at most twice a second, so they can be read.
    const now = performance.now();
    if (measured != null && (now - shownAt > 500 || speed == null)) {
      speed = measured;
      shownAt = now;
    }
    const label = files.length === 1
      ? item.name
      : `${index + 1} of ${files.length} · ${item.name}`;
    const parts = [`${Math.round(overall)}%`, `${formatSize(Math.min(done, totalBytes), false)} of ${formatSize(totalBytes, false)}`];
    if (speed != null) {
      parts.push(formatSpeed(speed));
      if (speed > 0) parts.push(formatTimeLeft((totalBytes - done) / speed));
    } else {
      parts.push("Measuring speed…");
    }
    upsertJob("transfer", {
      title: failures.length ? `Uploading… (${failures.length} failed so far)` : "Uploading…",
      detail: label,
      stats: parts.filter(Boolean).join(" · "),
      percent: overall,
      cancelable: true,
      onCancel: () => cancelActiveTransfer(),
    });
  };
  const cancelledError = () => {
    const error = new Error("Upload cancelled");
    error.cancel = true;
    return error;
  };
  const settle = (index, status, details = {}) => {
    Object.assign(batch.files[index], { status }, details);
    saveUploadBatch(batch);
  };
  const skip = (index, item, details = {}) => {
    skipped += 1;
    loadedBefore += item.file.size;
    settle(index, "skipped", details);
  };
  // Files the library already has (anywhere), skipped when the person says so.
  const copyOf = new Map();
  let cancelled = null;
  try {
    if (!planError) {
      let copies = new Map();
      try {
        copies = await findCopies(files, (done, total, name) => upsertJob("transfer", {
          title: "Looking for files already on the server…",
          detail: name,
          stats: `${done + 1} of ${total}`,
          percent: (done / total) * 100,
          cancelable: true,
          onCancel: () => cancelActiveTransfer(),
        }), () => uploadAbort);
      } catch (err) {
        // Not being able to look is no reason not to upload.
        console.warn("Could not look for copies already on the server", err);
      }
      if (uploadAbort) throw cancelledError();
      if (copies.size) {
        hideStatus();
        const answer = await askCopies(files, copies);
        if (!answer) throw cancelledError();
        if (answer === "skip") for (const [index, path] of copies) copyOf.set(index, path);
      }
    }
    for (let index = 0; index < files.length; index += 1) {
      if (uploadAbort) throw cancelledError();
      const item = files[index];
      if (copyOf.has(index)) {
        skip(index, item, { copyOf: copyOf.get(index) });
        continue;
      }
      if (planError) {
        failures.push({ item, choice: item.choice || null, message: planError.message });
        settle(index, "failed", { error: planError.message });
        continue;
      }
      const info = byName.get(item.name);
      let choice = null;
      if (info && info.exists) choice = await decide(item, info);
      // Decided here when it can be, so a large file is not sent only to be thrown away.
      if (choice === "ignore" || (choice === "keep-newer" && info.modified >= Math.floor(item.file.lastModified / 1000))) {
        skip(index, item);
        continue;
      }
      try {
        updateProgress(item, index, 0);
        let posted = await postFile(item, choice, (loaded) => updateProgress(item, index, loaded), destination);
        // Found by the server instead: something with the name arrived after the check (another
        // upload, a sync). The remembered answer counts here too.
        if (posted.exists) {
          choice = await decide({ ...item, choice: null }, posted);
          if (choice === "ignore" || (choice === "keep-newer" && posted.modified >= Math.floor(item.file.lastModified / 1000))) {
            skip(index, item);
            continue;
          }
          updateProgress(item, index, 0);
          posted = await postFile(item, choice, (loaded) => updateProgress(item, index, loaded), destination);
          if (posted.exists) throw new Error("An item with that name already exists");
        }
        if (posted.skipped && !posted.saved) {
          skip(index, item);
          continue;
        }
        loadedBefore += item.file.size;
        sentBefore += item.file.size;
        saved += 1;
        settle(index, "saved", { path: posted.paths?.[0] || null, choice });
      } catch (err) {
        if (err.cancel) throw err;
        loadedBefore += item.file.size;
        failures.push({ item, choice, message: err.message });
        settle(index, "failed", { error: err.message, choice });
      }
    }
  } catch (err) {
    if (!err.cancel) throw err;
    cancelled = err;
  } finally {
    activeUpload = null;
    hideStatus();
    const thin = $("progress");
    if (thin) {
      thin.hidden = true;
      thin.style.width = "0";
    }
  }
  for (const file of batch.files) {
    if (file.status === "waiting") file.status = "cancelled";
  }
  saveUploadBatch(batch, true);

  // Asks the server what it now has, rather than trusting what was answered along the way.
  let confirmed = null;
  if (saved && !planError) {
    try {
      await checkUploadBatch(batch);
      confirmed = 0;
      batch.files.forEach((file, index) => {
        if (file.status !== "saved") return;
        if (file.check === "confirmed") {
          confirmed += 1;
          return;
        }
        saved -= 1;
        failures.push({ item: files[index], choice: "overwrite", message: UPLOAD_CHECKS[file.check] || "It could not be confirmed on the server" });
      });
    } catch {
      confirmed = null;
    }
  }
  if (failures.length) showUploadReport({ batch, files, failures, destination, stopped: !!cancelled });
  if (cancelled) throw cancelled;
  return { saved, skipped, failed: failures.length, confirmed };
}

const UPLOAD_LOG_KEY = "ownnas-upload-log";
const UPLOAD_LOG_BATCHES = 30;
const UPLOAD_LOG_FILES = 5000;
const UPLOAD_CHECKS = {
  confirmed: "On the server",
  arrived: "On the server, even though the upload reported a problem",
  missing: "Not on the server now",
  different: "On the server, but its size is different now",
  absent: "Not on the server",
};
/// What can be sent again, by batch, while the page stays open: browsers do not let a page keep
/// hold of chosen files after that.
const uploadRetries = new Map();

function readUploadLog() {
  try {
    const list = JSON.parse(localStorage.getItem(UPLOAD_LOG_KEY) || "[]");
    return Array.isArray(list) ? list : [];
  } catch {
    return [];
  }
}

function writeUploadLog(list) {
  // Newest first; the oldest go when there are too many, or when the browser has no more room.
  let kept = list.slice(0, UPLOAD_LOG_BATCHES);
  let files = 0;
  kept = kept.filter((batch, index) => {
    files += batch.files.length;
    return index === 0 || files <= UPLOAD_LOG_FILES;
  });
  if (!kept.length) {
    try { localStorage.removeItem(UPLOAD_LOG_KEY); } catch { /* nothing to clear */ }
  }
  while (kept.length) {
    try {
      localStorage.setItem(UPLOAD_LOG_KEY, JSON.stringify(kept));
      return;
    } catch {
      kept.pop();
    }
  }
}

let uploadLogSavedAt = 0;
function saveUploadBatch(batch, now = false) {
  if (!now && performance.now() - uploadLogSavedAt < 1000) return;
  uploadLogSavedAt = performance.now();
  writeUploadLog([batch, ...readUploadLog().filter((other) => other.id !== batch.id)]);
}

function startUploadLog(files, destination) {
  const batch = {
    id: `${Date.now()}-${Math.random().toString(36).slice(2, 8)}`,
    at: Math.floor(Date.now() / 1000),
    user: state.me?.username || "",
    destination,
    files: files.map((item) => ({
      name: item.name,
      size: item.file.size,
      modified: Math.floor(item.file.lastModified / 1000),
      status: "waiting",
    })),
  };
  // Saved before anything is sent: if the page closes part way, the rest show up as not finished.
  saveUploadBatch(batch, true);
  return batch;
}

/// Compares each file of a batch with what the server has now.
async function checkUploadBatch(batch) {
  const folders = new Map();
  for (const file of batch.files) {
    if (file.status === "skipped" || file.status === "cancelled") continue;
    const path = file.path || (batch.destination ? `${batch.destination}/${file.name}` : file.name);
    const slash = path.lastIndexOf("/");
    const folder = slash < 0 ? "" : path.slice(0, slash);
    if (!folders.has(folder)) folders.set(folder, []);
    folders.get(folder).push({ file, name: path.slice(slash + 1) });
  }
  for (const [folder, wanted] of folders) {
    for (let start = 0; start < wanted.length; start += 5000) {
      const part = wanted.slice(start, start + 5000);
      const answer = await api("/api/upload/conflicts", { method: "POST", json: { path: folder, names: part.map((item) => item.name) } });
      const found = new Map((answer.items || []).map((item) => [item.name, item]));
      for (const { file, name } of part) {
        const here = found.get(name);
        const present = here && here.exists && !here.dir;
        if (file.status === "saved") {
          file.check = !present ? "missing" : here.size === file.size ? "confirmed" : "different";
        } else {
          file.check = present && here.size === file.size && here.modified === file.modified ? "arrived" : "absent";
        }
      }
    }
  }
  batch.checkedAt = Math.floor(Date.now() / 1000);
  saveUploadBatch(batch, true);
}

function reloadAfterUpload(destination) {
  if (!state.me) return;
  invalidateFolderSizes();
  if (state.path === destination) load(destination, { keepPreview: true }).catch((err) => toast(err.message, true));
}

async function retryUploads(batchId, destination) {
  const failures = uploadRetries.get(batchId);
  if (!failures) return;
  uploadRetries.delete(batchId);
  removeJob(`upload-report-${batchId}`);
  const files = failures.map(({ item, choice }) => ({ ...item, choice }));
  try {
    toast(uploadSummary(await sendUploads(files, destination)));
  } catch (err) {
    toast(err.cancel ? "Upload cancelled" : err.message, !err.cancel);
  }
  reloadAfterUpload(destination);
  if (!$("uploads-dialog").hidden && $("uploads-dialog").open) renderUploadLog();
}

/// Stays open until closed: how far it got, what is left, and what went wrong.
function showUploadReport({ batch, files, failures, destination, stopped }) {
  uploadRetries.set(batch.id, failures);
  const total = files.reduce((sum, item) => sum + item.file.size, 0);
  const left = failures.reduce((sum, { item }) => sum + item.file.size, 0)
    + batch.files.reduce((sum, file) => sum + (file.status === "cancelled" ? file.size : 0), 0);
  const done = total - left;
  const percent = total ? (done / total) * 100 : 0;
  const notSent = batch.files.filter((file) => file.status === "cancelled").length;
  const count = `${failures.length} of ${files.length} ${files.length === 1 ? "file" : "files"} failed`;
  const shown = failures.slice(0, 8).map(({ item, message }) => `${item.name}: ${message}`);
  if (failures.length > shown.length) shown.push(`and ${failures.length - shown.length} more`);
  const id = `upload-report-${batch.id}`;
  upsertJob(id, {
    title: stopped ? "Upload stopped, with problems" : "Upload finished, with problems",
    detail: notSent ? `${count}, ${notSent} not sent` : count,
    stats: `${Math.floor(percent)}% done, ${Math.ceil(100 - percent)}% left (${formatSize(left, false)} of ${formatSize(total, false)})`,
    percent,
    problem: true,
    lines: shown,
    actions: [
      { label: "Retry failed", run: () => retryUploads(batch.id, destination) },
      { label: "Check uploads", run: () => openUploadLog() },
      { label: "Dismiss", run: () => { uploadRetries.delete(batch.id); removeJob(id); } },
    ],
  });
  openJobsPanel();
}

function batchTally(batch) {
  const tally = { confirmed: 0, problems: 0, skipped: 0, cancelled: 0, unchecked: 0 };
  for (const file of batch.files) {
    if (file.status === "skipped") tally.skipped += 1;
    else if (file.status === "cancelled") tally.cancelled += 1;
    else if (file.check === "confirmed" || file.check === "arrived") tally.confirmed += 1;
    else if (file.check || file.status === "failed") tally.problems += 1;
    else tally.unchecked += 1;
  }
  return tally;
}

function uploadRowNote(file) {
  if (file.check) return UPLOAD_CHECKS[file.check];
  if (file.status === "failed") return file.error || "Failed";
  if (file.status === "skipped" && file.copyOf) return `Skipped: already on the server, in ${file.copyOf}`;
  if (file.status === "skipped") return "Skipped: the file already there was kept";
  if (file.status === "cancelled") return "Not sent: the upload was cancelled";
  if (file.status === "waiting") return "Did not finish: the page closed during the upload";
  return "Not checked yet";
}

function renderUploadLog() {
  const list = readUploadLog().filter((batch) => !state.me || !batch.user || batch.user === state.me.username);
  $("uploads-empty").hidden = list.length > 0;
  $("uploads-clear").hidden = !list.length;
  $("uploads-list").innerHTML = list.map((batch, index) => {
    const tally = batchTally(batch);
    const parts = [];
    if (tally.confirmed) parts.push(`${tally.confirmed} confirmed`);
    if (tally.problems) parts.push(`${tally.problems} with problems`);
    if (tally.unchecked) parts.push(`${tally.unchecked} not checked`);
    if (tally.skipped) parts.push(`${tally.skipped} skipped`);
    if (tally.cancelled) parts.push(`${tally.cancelled} not sent`);
    const rows = [...batch.files].sort((a, b) => Number(isUploadOk(a)) - Number(isUploadOk(b))).slice(0, 200);
    const more = batch.files.length - rows.length;
    const retry = uploadRetries.has(batch.id) ? `<button type="button" data-upload-retry="${esc(batch.id)}">Retry failed</button>` : "";
    return `<details class="upload-log-batch${tally.problems ? " has-problems" : ""}"${index === 0 || tally.problems ? " open" : ""}>
      <summary>
        <strong>${esc(formatDate(batch.at))}</strong>
        <span>to ${esc(batch.destination || "Library")}</span>
        <span class="upload-log-tally">${esc(parts.join(", ") || "No files")}</span>
      </summary>
      <div class="dialog-actions">
        <button type="button" data-upload-check="${esc(batch.id)}">Check again</button>
        ${retry}
      </div>
      <ul class="upload-log-files">${rows.map((file) => `<li class="${isUploadOk(file) ? "ok" : "bad"}">
        <span class="upload-log-name">${esc(file.name)}</span>
        <span class="muted">${esc(formatSize(file.size, false))}</span>
        <span class="upload-log-note">${esc(uploadRowNote(file))}</span>
      </li>`).join("")}${more > 0 ? `<li class="muted">and ${more} more</li>` : ""}</ul>
    </details>`;
  }).join("");
}

function isUploadOk(file) {
  return file.status === "skipped" || file.check === "confirmed" || file.check === "arrived" || (!file.check && file.status === "saved");
}

async function openUploadLog() {
  const dialog = $("uploads-dialog");
  renderUploadLog();
  if (!dialog.open) dialog.showModal();
  const latest = readUploadLog().find((batch) => !state.me || !batch.user || batch.user === state.me.username);
  if (latest) await checkAndShow(latest.id);
}

async function checkAndShow(id) {
  const batch = readUploadLog().find((other) => other.id === id);
  if (!batch) return;
  try {
    await checkUploadBatch(batch);
  } catch (err) {
    toast(`Could not check: ${err.message}`, true);
  }
  renderUploadLog();
}

function postFile(item, choice, onProgress, destination = state.path) {
  return new Promise((resolve, reject) => {
    if (uploadAbort) {
      const error = new Error("Upload cancelled");
      error.cancel = true;
      reject(error);
      return;
    }
    const xhr = new XMLHttpRequest();
    activeUpload = xhr;
    const params = new URLSearchParams();
    params.set("path", destination);
    if (choice) params.set("conflict", choice);
    // The server gives the saved file this time, so it keeps its original date.
    if (item.file.lastModified) params.set("mtime", String(item.file.lastModified));
    if (choice === "archive-older" || choice === "keep-newer") params.set("modified", String(Math.floor(item.file.lastModified / 1000)));
    xhr.open("POST", `/api/upload?${params}`);
    xhr.setRequestHeader("X-OwnNAS", "1");
    xhr.upload.onprogress = (event) => {
      if (event.lengthComputable) onProgress(event.loaded);
    };
    xhr.onload = () => {
      if (activeUpload === xhr) activeUpload = null;
      if (xhr.status >= 200 && xhr.status < 300) {
        try { resolve(JSON.parse(xhr.responseText)); }
        catch { resolve({}); }
      }
      else if (xhr.status === 409) {
        try { resolve({ exists: true, ...JSON.parse(xhr.responseText) }); }
        catch { reject(new Error("An item with that name already exists")); }
      } else {
        let message = "Upload failed";
        try { message = JSON.parse(xhr.responseText).error || message; } catch { /* keep */ }
        reject(new Error(message));
      }
    };
    xhr.onerror = () => {
      if (activeUpload === xhr) activeUpload = null;
      reject(new Error("The connection to the server was lost"));
    };
    xhr.onabort = () => {
      if (activeUpload === xhr) activeUpload = null;
      const error = new Error("Upload cancelled");
      error.cancel = true;
      reject(error);
    };
    const body = new FormData();
    body.append("file", item.file, item.name);
    xhr.send(body);
  });
}

function uploadSummary(result) {
  if (result.failed) return `Uploaded ${result.saved}, ${result.failed} failed`;
  if (!result.saved && result.skipped) {
    return result.skipped === 1 ? "Skipped 1 file" : `Skipped ${result.skipped} files`;
  }
  const check = result.confirmed === result.saved ? ", confirmed on the server" : ", but it could not be confirmed";
  if (result.skipped) return `Uploaded ${result.saved}, skipped ${result.skipped}${check}`;
  return `Upload finished${check}`;
}

function transferPath(value) {
  const parts = String(value || "").replace(/\\/g, "/").split("/").filter(Boolean);
  if (!parts.length || parts.some((part) => part === "." || part === "..")) {
    throw new Error("The clipboard contains an invalid folder path");
  }
  return parts.join("/");
}

async function readTransfer(dataTransfer) {
  // The browser empties what was dropped or pasted as soon as this first waits for anything, so
  // everything is taken out of it now, before the first `await`. Waiting inside the loop below
  // would leave only the first item.
  const items = [...(dataTransfer?.items || [])].filter((item) => item.kind === "file").map((item) => {
    const take = (read) => {
      try { return read(); } catch { return null; }
    };
    return {
      handle: typeof item.getAsFileSystemHandle === "function" ? take(() => item.getAsFileSystemHandle()?.catch(() => null)) : null,
      entry: typeof item.webkitGetAsEntry === "function" ? take(() => item.webkitGetAsEntry()) : null,
      file: typeof item.getAsFile === "function" ? take(() => item.getAsFile()) : null,
    };
  });
  const plainFiles = [...(dataTransfer?.files || [])];
  const files = [];
  const directories = new Set();
  const seenFiles = new Set();
  const addDirectory = (name) => directories.add(transferPath(name));
  const addFile = (file, name) => {
    if (!file) return;
    const path = transferPath(name || pasteFileName(file));
    const key = `${path}|${file.size}|${file.lastModified}|${file.type}`;
    if (seenFiles.has(key)) return;
    seenFiles.add(key);
    files.push({ file, name: path });
    const parts = path.split("/");
    for (let index = 1; index < parts.length; index += 1) {
      directories.add(parts.slice(0, index).join("/"));
    }
  };
  const walkHandle = async (handle, prefix = "") => {
    if (handle.kind === "file") {
      addFile(await handle.getFile(), `${prefix}${handle.name}`);
      return;
    }
    const path = `${prefix}${handle.name}`;
    addDirectory(path);
    for await (const [, child] of handle.entries()) await walkHandle(child, `${path}/`);
  };
  const walkEntry = async (entry, prefix = "") => {
    if (entry.isFile) {
      const file = await new Promise((resolve, reject) => entry.file(resolve, reject));
      addFile(file, `${prefix}${entry.name}`);
      return;
    }
    if (!entry.isDirectory) return;
    const path = `${prefix}${entry.name}`;
    addDirectory(path);
    const reader = entry.createReader();
    const children = [];
    while (true) {
      const batch = await new Promise((resolve, reject) => reader.readEntries(resolve, reject));
      if (!batch.length) break;
      children.push(...batch);
    }
    for (const child of children) await walkEntry(child, `${path}/`);
  };

  // Prefer File System Access handles, then the older WebKit entry API. Both
  // preserve directories that contain no files.
  let handledItems = 0;
  for (const item of items) {
    const handle = await item.handle;
    if (handle) {
      await walkHandle(handle);
      handledItems += 1;
      continue;
    }
    if (item.entry) {
      await walkEntry(item.entry);
      handledItems += 1;
      continue;
    }
    addFile(item.file);
  }

  if (!handledItems && !files.length) {
    for (const file of plainFiles) {
      addFile(file, file.webkitRelativePath || pasteFileName(file));
    }
  }
  return { files, directories: [...directories] };
}

function folderPasteRoots(transfer) {
  const roots = new Set();
  for (const path of transfer.directories) roots.add(path.split("/")[0]);
  for (const item of transfer.files) {
    if (item.name.includes("/")) roots.add(item.name.split("/")[0]);
  }
  return [...roots];
}

async function statusForUploadNames(destination, names) {
  return uploadStatuses(destination, names);
}

function askFolderPasteConflict(name, existing) {
  $("folder-paste-title").textContent = existing.dir ? "Folder already exists" : "Name already exists";
  $("folder-paste-copy").textContent = existing.dir
    ? `A folder named “${name}” already exists in this location.`
    : `An item named “${name}” already exists in this location.`;
  $("folder-paste-merge").hidden = !existing.dir;
  const dialog = $("folder-paste-dialog");
  dialog.showModal();
  const first = [...dialog.querySelectorAll("button")].find((button) => !button.hidden && button.value !== "cancel");
  first?.focus();
  return new Promise((resolve) => {
    dialog.addEventListener("close", () => {
      const choice = dialog.returnValue;
      resolve(choice === "merge" || choice === "keep" ? choice : null);
    }, { once: true });
  });
}

async function keepBothFolderName(destination, name, reserved) {
  for (let start = 1; start < 10000; start += 100) {
    const candidates = Array.from({ length: 100 }, (_, offset) => `${name} (${start + offset})`)
      .filter((candidate) => !reserved.has(candidate));
    const statuses = await statusForUploadNames(destination, candidates);
    const available = candidates.find((candidate) => !statuses.get(candidate)?.exists);
    if (available) return available;
  }
  throw new Error(`Could not choose a new name for “${name}”`);
}

async function pasteExternalTransfer(transfer, destination) {
  if (!transfer.files.length && !transfer.directories.length) {
    toast("Nothing to upload from the clipboard", true);
    return;
  }
  const roots = folderPasteRoots(transfer);
  const rootNames = new Map();
  // Reserve clipboard roots too, so a generated “(1)” name cannot collide
  // with another folder in the same paste operation.
  const reserved = new Set(roots);
  const statuses = roots.length ? await statusForUploadNames(destination, roots) : new Map();
  for (const name of roots) {
    const existing = statuses.get(name);
    if (!existing?.exists) {
      rootNames.set(name, name);
      reserved.add(name);
      continue;
    }
    const choice = await askFolderPasteConflict(name, existing);
    if (!choice) {
      toast("Upload cancelled");
      return;
    }
    if (choice === "merge") {
      rootNames.set(name, name);
      reserved.add(name);
    } else {
      const kept = await keepBothFolderName(destination, name, reserved);
      rootNames.set(name, kept);
      reserved.add(kept);
    }
  }
  const rewrite = (name) => {
    const path = transferPath(name);
    const slash = path.indexOf("/");
    const root = slash < 0 ? path : path.slice(0, slash);
    const mapped = rootNames.get(root);
    return mapped ? `${mapped}${slash < 0 ? "" : path.slice(slash)}` : path;
  };
  const directories = new Set(roots.map((root) => safeUploadPath(rootNames.get(root) || root)));
  for (const path of transfer.directories) directories.add(safeUploadPath(rewrite(path)));
  const mappedFiles = transfer.files.map((item) => ({ file: item.file, name: rewrite(item.name) }));
  if (directories.size) {
    // Shallowest first, so each part only makes folders inside ones already made.
    const ordered = [...directories].sort((a, b) => a.split("/").length - b.split("/").length);
    for (let start = 0; start < ordered.length; start += UPLOAD_CHECK_CHUNK) {
      await api("/api/upload/directories", { method: "POST", json: { path: destination, names: ordered.slice(start, start + UPLOAD_CHECK_CHUNK) } });
    }
  }
  const result = mappedFiles.length
    ? await uploadFiles(mappedFiles.map((item) => item.file), mappedFiles.map((item) => item.name), destination)
    : { saved: 0, skipped: 0 };
  toast(mappedFiles.length ? uploadSummary(result) : `Pasted ${directories.size} folders`);
}

async function readDrop(dataTransfer) {
  return readTransfer(dataTransfer);
}

function syncControls() {
  syncTileSize();
  $("sort").value = state.sort;
  $("group-by").value = state.groupBy;
  $("sort-dir").textContent = state.sort === "name" ? (state.direction === "desc" ? "Z–A" : "A–Z") : (state.direction === "desc" ? "↓" : "↑");
  $("sort-dir").setAttribute("aria-label", state.direction === "desc" ? "Sort descending" : "Sort ascending");
  document.querySelectorAll("[data-view]").forEach((button) => {
    button.setAttribute("aria-pressed", button.dataset.view === state.view ? "true" : "false");
  });
  $("hidden-toggle").checked = state.hidden;
}

/// The coding agents an administrator enabled, offered as "Open … here" in folder menus.
function refreshAgentLaunchers() {
  if (!state.me || !state.me.terminal) {
    state.agentLaunchers = [];
    return;
  }
  api("/api/agents/launchers").then((data) => { state.agentLaunchers = data.launchers || []; }).catch(() => { state.agentLaunchers = []; });
}

function agentButtons() {
  return (state.agentLaunchers || []).map((agent) =>
    `<button type="button" data-menu="agent" data-format="${esc(agent.id)}">Open ${esc(agent.label)} here</button>`);
}

/// Whether there are Gallery workspaces, so the files' menu offers Show in workspace.
function refreshWorkspaceCount() {
  api("/api/workspaces").then((data) => { state.workspaceCount = data.workspaces.length; }).catch(() => {});
}

/// Lists the folder shown again, keeping the selection, the scroll position, and the preview.
function refreshFolder() {
  if (!state.me || !state.listed || !(location.hash.startsWith("#/") || !location.hash)) return Promise.resolve();
  return load(state.path, { keepPreview: true, keepSelection: true });
}

// Live updates: the server's change feed (its watcher sees changes made through OwnNAS and made
// on the disk directly) says when something in the folder shown changed; it is then listed again.
let liveCursor = "";
let liveFollowing = false;
let liveTimer = 0;
let liveWaiting = false;

function liveRefreshSoon() {
  clearTimeout(liveTimer);
  liveTimer = setTimeout(() => {
    // Not while the tab is hidden, or while typing a name or dragging in the files.
    const busy = marquee || internalDragPaths.length || document.querySelector("#files input, #files [contenteditable=\"true\"]");
    if (document.hidden) liveWaiting = true;
    else if (busy) liveRefreshSoon();
    else refreshFolder().catch(() => {});
  }, 700);
}

document.addEventListener("visibilitychange", () => {
  if (!document.hidden && liveWaiting) {
    liveWaiting = false;
    liveRefreshSoon();
  }
});

async function followChanges() {
  if (liveFollowing) return;
  liveFollowing = true;
  const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  while (state.me) {
    const folder = state.path;
    try {
      const wait = liveCursor ? 50 : 0;
      const data = await api(`/api/sync/changes?cursor=${encodeURIComponent(liveCursor)}&wait=${wait}&path=${encodeURIComponent(folder)}`);
      const first = !liveCursor;
      liveCursor = data.cursor || "";
      if (first) continue;
      // Against the folder shown now: it may have changed while the request waited.
      const shown = state.path;
      const here = (data.changes || []).some((change) => change.path === shown || parentPath(change.path) === shown);
      if (here || data.expired) liveRefreshSoon();
      const open = state.editor?.path;
      if (open && (data.changes || []).some((change) => change.path === open)) checkOpenFile(open);
      // Without a watcher the feed only hears about OwnNAS's own changes: fine, just slower to ask.
      if (data.watching === false) await pause(5000);
    } catch {
      liveCursor = "";
      await pause(10_000);
    }
  }
  liveFollowing = false;
}

async function boot() {
  try {
    state.me = await api("/api/me", { allow401: true });
  } catch {
    showLogin("");
    return;
  }
  if (!state.me || !state.me.username) {
    showLogin("");
    return;
  }
  showApp();
  followChanges();
  if (state.me.admin && state.me.updatesConfigured) {
    pollUpdateNotice();
    // The server checks once a day; looking every few hours is enough to notice.
    if (!updateStatusTimer) updateStatusTimer = setInterval(pollUpdateNotice, 3 * 60 * 60 * 1000);
  }
  takeShare();
  pollReminders();
  if (!reminderTimer) reminderTimer = setInterval(pollReminders, 60_000);
  if (state.me.admin) {
    pollAgentChanges();
    if (!agentChangesTimer) agentChangesTimer = setInterval(pollAgentChanges, 10_000);
  }
  syncControls();
  // Music from before a reload comes back paused, where it was.
  let savedMusic = null;
  try { savedMusic = localStorage.getItem("ownnas-music"); } catch {}
  if (savedMusic) music().then((player) => player.restore()).catch(() => {});
  refreshSmartStatus().then(syncSimilarButton);
  refreshWorkspaceCount();
  refreshAgentLaunchers();
  pollHealthAlerts().catch(() => {});
  if (state.me.twoFactorRequired && !state.me.twoFactor) {
    toast("Your account must use two-factor sign-in: turn it on with the shield button, or you cannot sign in from outside your network.", true);
  }
  if (!healthTimer) healthTimer = setInterval(() => pollHealthAlerts().catch(() => {}), 10 * 60 * 1000);
  pollTrashReminder();
  pollDue();
  if (!dueTimer) dueTimer = setInterval(pollDue, 6 * 60 * 60 * 1000);
  // Things cross the month mark as days go by.
  if (!trashTimer) trashTimer = setInterval(pollTrashReminder, 6 * 60 * 60 * 1000);
  try {
    await route();
  } catch (err) {
    toast(err.message, true);
  }
}

// ---- Health: disks, drives, temperatures (Settings → Health), and a warning when it matters ----

function healthNode(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

function uptimeText(seconds) {
  const days = Math.floor(seconds / 86400);
  const hours = Math.floor((seconds % 86400) / 3600);
  return days ? `${days} day${days === 1 ? "" : "s"}, ${hours} h` : `${hours} h ${Math.floor((seconds % 3600) / 60)} min`;
}

async function refreshHealth(fresh) {
  $("health-checked").textContent = fresh ? "Asking the drives…" : "Checking…";
  const data = await api(`/api/system${fresh ? "?fresh=1" : ""}`);
  const holdsLabel = { library: "Library", data: "OwnNAS data" };
  $("health-volumes").replaceChildren(...data.volumes.map((volume) => {
    const used = volume.total ? 1 - volume.free / volume.total : 0;
    const row = healthNode("div", `health-item level-${volume.level}`);
    const head = healthNode("div", "health-head");
    const name = healthNode("strong", "", volume.mount === "/" ? `${volume.name || "System disk"} (/)` : volume.mount);
    const tags = healthNode("span", "health-tags");
    for (const hold of volume.holds) tags.append(healthNode("span", "health-tag", holdsLabel[hold] || hold));
    if (volume.removable) tags.append(healthNode("span", "health-tag", "Removable"));
    head.append(name, tags);
    const meter = healthNode("div", "health-meter");
    const fill = healthNode("span", "");
    fill.style.width = `${Math.min(100, Math.max(0, used * 100)).toFixed(1)}%`;
    meter.append(fill);
    const level = volume.level === "full" ? " Nearly full: make room soon." : volume.level === "low" ? " Getting full." : "";
    const detail = healthNode("p", "muted", `${formatSize(volume.free, false)} free of ${formatSize(volume.total, false)} (${Math.round((volume.free / (volume.total || 1)) * 100)}% free) · ${[volume.fileSystem, volume.kind.toUpperCase()].filter(Boolean).join(" · ")}.${level}`);
    row.append(head, meter, detail);
    return row;
  }));
  $("health-drives").replaceChildren(...(data.drives.length ? data.drives.map((drive) => {
    const level = drive.healthy === false ? "full" : drive.warnings.length ? "low" : drive.healthy ? "ok" : "unknown";
    const row = healthNode("div", `health-item level-${level}`);
    const head = healthNode("div", "health-head");
    head.append(healthNode("strong", "", drive.model || drive.name), healthNode("span", `health-state state-${level}`, drive.healthy === true && !drive.warnings.length ? "Healthy" : drive.healthy === false ? "Failing" : drive.warnings.length ? "Has errors" : drive.status || "Not reported"));
    const facts = [drive.name];
    if (drive.temperature != null) facts.push(`${Math.round(drive.temperature)} °C`);
    if (drive.powerOnHours != null) facts.push(`on for ${Number(drive.powerOnHours).toLocaleString()} hours`);
    if (drive.wear != null) facts.push(`${drive.wear}% of its rated wear used`);
    row.append(head, healthNode("p", "muted", facts.join(" · ")));
    if (drive.warnings.length) row.append(healthNode("p", "health-warning", drive.warnings.join(", ")));
    if (drive.healthy === false) row.append(healthNode("p", "health-warning", "This drive says it is failing: copy what is on it somewhere else now."));
    return row;
  }) : [healthNode("p", "muted", "No drive reports were found.")]));
  $("health-drives-note").textContent = data.drivesNote || "";
  renderDatabaseHealth(data.database || []);
  renderWatchHealth(data.watching);
  const system = data.system || {};
  const facts = [];
  if (system.host) facts.push(["Name", system.host]);
  if (system.os) facts.push(["System", system.os]);
  if (system.cpu) facts.push(["Processor", `${system.cpu} (${system.cores} cores)`]);
  if (system.cpuUsage != null) facts.push(["Processor use", `${Math.round(system.cpuUsage)}%${system.load ? ` · load ${system.load.map((n) => n.toFixed(2)).join(", ")}` : ""}`]);
  if (system.memory && system.memory.total) facts.push(["Memory", `${formatSize(system.memory.used, false)} used of ${formatSize(system.memory.total, false)}`]);
  if (system.swap && system.swap.total) facts.push(["Swap", `${formatSize(system.swap.used, false)} used of ${formatSize(system.swap.total, false)}`]);
  if (system.uptime) facts.push(["Up for", uptimeText(system.uptime)]);
  $("health-system").replaceChildren(...facts.flatMap(([label, value]) => [healthNode("dt", "muted", label), healthNode("dd", "", value)]));
  const sensors = data.sensors || [];
  $("health-sensors").replaceChildren(...(sensors.length ? sensors.slice(0, 12).map((sensor) => {
    const hot = sensor.critical ? sensor.celsius >= sensor.critical - 10 : sensor.celsius >= 90;
    const chip = healthNode("span", `health-sensor${hot ? " is-hot" : ""}`);
    chip.append(healthNode("span", "muted", sensor.label), healthNode("strong", "", `${Math.round(sensor.celsius)} °C`));
    return chip;
  }) : [healthNode("p", "muted", "This computer reports no temperatures to OwnNAS.")]));
  if (sensors.length > 12) $("health-sensors").append(healthNode("p", "muted", `The hottest 12 of ${sensors.length} sensors.`));
  $("health-checked").textContent = `Checked ${formatDate(data.checkedAt)}.`;
  pollHealthAlerts().catch(() => {});
}

$("health-refresh").addEventListener("click", () => refreshHealth(true).catch((err) => toast(err.message, true)));

const WAL_WARN = 1024 ** 3;

/// Whether the shared folder is watched for changes; if not, why, and on Linux how many folders
/// the system lets OwnNAS watch against how many the library has, with the command that fixes it.
function renderWatchHealth(watch) {
  if (!watch) {
    $("health-watch").replaceChildren();
    return;
  }
  const row = healthNode("div", `health-item level-${watch.level}`);
  const head = healthNode("div", "health-head");
  const stateText = watch.watching ? "Watching" : watch.turnedOff ? "Turned off" : "Not watching";
  head.append(healthNode("strong", "", "Shared folder"), healthNode("span", `health-state state-${watch.watching ? watch.level : "low"}`, stateText));
  row.append(head);
  const facts = [];
  if (watch.folders != null) facts.push(`${Number(watch.folders).toLocaleString()} folders`);
  if (watch.limits) {
    facts.push(`the system lets one user watch ${Number(watch.limits.maxUserWatches).toLocaleString()} (fs.inotify.max_user_watches)`);
    if (watch.watching) facts.push(`${Number(watch.limits.inUse).toLocaleString()} watched by OwnNAS now`);
  }
  if (facts.length) row.append(healthNode("p", "muted", `${facts.join(" · ")}.`));
  if (!watch.watching) {
    const later = watch.scanning
      ? "Changes still arrive, found by looking through the folders: a few seconds after ones made through OwnNAS, up to 5 minutes after ones made on the disk."
      : "Changes made on the disk reach search and the sync apps only when they look again.";
    if (watch.turnedOff) {
      row.append(healthNode("p", "muted", `Turned off with --no-watch (for a shared folder on a network file system). ${later}`));
    } else {
      row.append(healthNode("p", "health-warning", `OwnNAS could not watch the shared folder${watch.error ? ` (${watch.error})` : ""}. ${later}`));
    }
  }
  const tooMany = watch.limits && watch.folders != null && watch.folders * 10 >= watch.limits.maxUserWatches * 9;
  if (watch.limits && watch.suggested && ((!watch.watching && !watch.turnedOff) || tooMany)) {
    const why = watch.watching
      ? "The library is close to the number of folders the system lets one user watch: folders added past it are not watched."
      : "On Linux this is usually more folders than the system lets one user watch.";
    row.append(healthNode("p", "", `${why} On the server, raise the limit, then restart OwnNAS:`));
    const command = `echo fs.inotify.max_user_watches=${watch.suggested} | sudo tee /etc/sysctl.d/90-ownnas.conf && sudo sysctl --system`;
    const line = healthNode("div", "health-command");
    const code = healthNode("code", "", command);
    const copy = healthNode("button", "", "Copy");
    copy.type = "button";
    copy.addEventListener("click", async () => {
      try {
        await navigator.clipboard.writeText(command);
        toast("Command copied");
      } catch {
        toast("Could not copy: select the command instead", true);
      }
    });
    line.append(code, copy);
    row.append(line);
    row.append(healthNode("p", "muted", "Each watched folder takes about 1 KB of the system's memory, only while watched."));
  }
  $("health-watch").replaceChildren(row);
}

function renderDatabaseHealth(files) {
  const labels = { data: "Your data", index: "Indexes" };
  $("health-database").replaceChildren(...files.map((file) => {
    const level = file.wal > 8 * WAL_WARN ? "full" : file.wal > WAL_WARN ? "low" : "ok";
    const row = healthNode("div", `health-item level-${level}`);
    const head = healthNode("div", "health-head");
    head.append(healthNode("strong", "", labels[file.role] || file.role), healthNode("span", "health-tag", file.name));
    const facts = [`${formatSize(file.size, false)}`, `log ${formatSize(file.wal, false)}`];
    if (file.unused > 64 * 1024 ** 2) facts.push(`${formatSize(file.unused, false)} unused inside (Compact gives it back)`);
    row.append(head, healthNode("p", "muted", facts.join(" · ")));
    if (level !== "ok") row.append(healthNode("p", "health-warning", "The log is large: something keeps it from being emptied. Try Empty logs now; if it stays large, restart OwnNAS."));
    return row;
  }));
  $("health-database-actions").hidden = !(state.me && state.me.admin && files.length);
}

$("health-db-checkpoint").addEventListener("click", async () => {
  const button = $("health-db-checkpoint");
  button.disabled = true;
  try {
    await api("/api/system/database/checkpoint", { method: "POST" });
    toast("Logs emptied");
    await refreshHealth(false);
  } catch (err) {
    toast(err.message, true);
  } finally {
    button.disabled = false;
  }
});

$("health-db-compact").addEventListener("click", async () => {
  const ok = await askConfirm("Compact the database? OwnNAS rewrites both database files without their unused space. It needs as much free disk as the larger file, and changes wait until it is done (a large index can take a few minutes).", "Compact");
  if (!ok) return;
  const id = `compact-${++jobState.seq}`;
  upsertJob(id, { title: "Compact database", detail: "Rewriting the database files…", percent: null, cancelable: false });
  try {
    await api("/api/system/database/compact", { method: "POST" });
    toast("Database compacted");
    await refreshHealth(false);
  } catch (err) {
    toast(err.message, true);
  } finally {
    removeJob(id);
  }
});

let healthAlertKey = "";
let healthAlertTab = "health";
let healthTimer = 0;

/// Shows a warning over the files when a disk OwnNAS uses is nearly full or a drive reports
/// trouble. Dismissed, it stays away until something changes (or the next visit).
async function pollHealthAlerts() {
  const box = $("health-alert");
  if (state.me && state.me.folders) {
    box.hidden = true;
    return;
  }
  const { alerts } = await api("/api/system/alerts");
  if (!alerts.length) {
    box.hidden = true;
    return;
  }
  const texts = alerts.map((alert) => {
    if (alert.kind === "database") return `OwnNAS's database log (${alert.name}) has grown to ${formatSize(alert.size, false)}.${alert.indexingHeld ? " Indexing is paused until it can be emptied." : ""}${alert.holders?.length ? ` ${alert.holders.join(" and ")} has the database open, which stops that: close it, or keep it away from OwnNAS's data folder.` : ""}`;
    if (alert.kind === "watch") return `OwnNAS cannot watch the shared folder for changes${alert.linux ? " (on Linux, usually too many folders for the system's limit)" : ""}: changes made on the server's disk take up to 5 minutes to show in search and the sync apps.`;
    if (alert.kind === "disk") return `The disk with ${alert.what} is ${alert.level === "full" ? "nearly full" : "getting full"}: ${formatSize(alert.free, false)} free (${Math.round((alert.free / (alert.total || 1)) * 100)}%).`;
    if (alert.kind === "backup") {
      const since = alert.lastSuccess ? ` The last one that worked was on ${new Date(alert.lastSuccess * 1000).toLocaleDateString()}.` : "";
      const to = alert.name ? ` to ${alert.name}` : "";
      return alert.problem === "failed" ? `The last backup${to} failed: ${(alert.error || "unknown error").replace(/\.$/, "")}.${since}` : `Backups${to} have not worked for a while.${since}`;
    }
    return `The drive ${alert.model || alert.name} ${alert.status === "Failing" ? "says it is failing" : `reports ${alert.warnings.join(", ")}`}.`;
  });
  healthAlertKey = alerts.map((alert) => `${alert.kind}:${alert.level}:${alert.mount || alert.destination || alert.name || alert.problem}:${alert.problem || ""}:${alert.lastSuccess || ""}`).join("|");
  // Only backup problems: the button goes to Backup instead of Health.
  healthAlertTab = alerts.every((alert) => alert.kind === "backup") ? "backup" : "health";
  $("health-alert-open").textContent = healthAlertTab === "backup" ? "See Backup" : "See Health";
  let dismissed = "";
  try { dismissed = sessionStorage.getItem("ownnas-health-dismissed") || ""; } catch {}
  box.classList.toggle("is-serious", alerts.some((alert) => alert.level === "full"));
  $("health-alert-text").textContent = texts.join(" ");
  box.hidden = dismissed === healthAlertKey;
}

$("health-alert-open").addEventListener("click", () => openSettings(healthAlertTab));
$("music-btn").addEventListener("click", () => music().then((player) => player.togglePanel()).catch((err) => toast(err.message, true)));
$("health-alert-close").addEventListener("click", () => {
  $("health-alert").hidden = true;
  try { sessionStorage.setItem("ownnas-health-dismissed", healthAlertKey); } catch {}
});

const UPDATE_SNOOZE_KEY = "ownnas-update-snooze";
const UPDATE_SNOOZE_DAYS = 7;

async function pollUpdateNotice() {
  if (!state.me?.admin || !state.me.updatesConfigured) return;
  try {
    showUpdatePill(await api("/api/update/status"));
  } catch {}
}

/// The status bar's "new version" note, for administrators. "✕" hides it for a week, but a
/// newer version than the one snoozed shows it again.
function showUpdatePill(update) {
  const pill = $("update-pill");
  if (!update?.available || !update.latest) {
    pill.hidden = true;
    return;
  }
  let snooze = null;
  try { snooze = JSON.parse(localStorage.getItem(UPDATE_SNOOZE_KEY) || "null"); } catch {}
  const snoozed = snooze && snooze.version === update.latest && Date.now() < snooze.until;
  $("update-pill-text").textContent = `OwnNAS ${update.latest} is available`;
  $("update-pill-short").textContent = `Update ${update.latest}`;
  pill.dataset.version = update.latest;
  pill.hidden = !!snoozed;
}

$("update-pill-open").addEventListener("click", () => openSettings("updates"));

// ---- Changes AI agents asked for, waiting for an administrator to approve them ----

let agentChangesTimer = null;
let reminderTimer = null;

/// Something shared to OwnNAS from another app (the web app is a share target): a new note
/// with it, in Notes.
function takeShare() {
  const params = new URLSearchParams(location.search);
  if (!["share_title", "share_text", "share_url"].some((name) => params.has(name))) return;
  const title = (params.get("share_title") || "").trim();
  const text = [params.get("share_text"), params.get("share_url")].map((part) => (part || "").trim()).filter(Boolean).filter((part, index, all) => all.indexOf(part) === index).join("\n");
  history.replaceState(null, "", "/#notes/new");
  route().then(() => notes()).then((api) => api.prefill({ title, text })).catch((err) => toast(err.message, true));
}

/// Notes whose reminder is due, as notifications (once each), while OwnNAS is open.
async function pollReminders() {
  if (!state.me || !("Notification" in window) || Notification.permission !== "granted") return;
  let shown = {};
  try { shown = JSON.parse(localStorage.getItem("ownnas-reminded") || "{}"); } catch { /* none yet */ }
  try {
    const { notes: all } = await api("/api/notes");
    const now = new Date();
    for (const note of all || []) {
      if (!note.remind || note.archived || new Date(note.remind.replace(" ", "T")) > now) continue;
      const key = `${note.path}|${note.remind}`;
      if (shown[key]) continue;
      shown[key] = Date.now();
      const notice = new Notification(note.title, { body: note.excerpt || note.items.map((item) => item.text).join(", "), tag: key });
      notice.onclick = () => {
        window.focus();
        openEntry({ path: note.path, name: note.path.split("/").pop(), dir: false, size: 0, modified: 0, kind: "text" }).catch(() => {});
      };
    }
    // Only the last 500 are remembered.
    const kept = Object.entries(shown).sort((a, b) => b[1] - a[1]).slice(0, 500);
    localStorage.setItem("ownnas-reminded", JSON.stringify(Object.fromEntries(kept)));
  } catch { /* tried again in a minute */ }
}

let agentPolls = 0;
let agentPollLast = 0;
let agentsProbing = [];

/// What agents ask for, every few seconds: a card to approve or decline it (agent-keys.js), the
/// count in the tab's title, and a line in the status bar. Keys refused often are looked for
/// once a minute.
async function pollAgentChanges() {
  if (!state.me?.admin) return;
  const poll = ++agentPollLast;
  const full = agentPolls++ % 6 === 0;
  try {
    const answer = await api(`/api/agent-keys/attention${full ? "" : "?changes=true"}`);
    // A later look, or a sign-out, has overtaken this one.
    if (poll !== agentPollLast || !state.me?.admin) return;
    if (full) agentsProbing = answer.probing;
    const { pending } = answer;
    const notes = [];
    if (pending) notes.push(pending === 1 ? "1 agent change waiting" : `${pending} agent changes waiting`);
    if (agentsProbing.length === 1) notes.push(`Agent key “${agentsProbing[0].name}” refused ${agentsProbing[0].refused} times`);
    else if (agentsProbing.length) notes.push(`${agentsProbing.length} agent keys refused often`);
    $("agent-pill").hidden = !notes.length;
    $("agent-pill-text").textContent = notes.join(" · ");
    agentChangesWaiting = pending;
    syncTitle();
    if (pending || agentKeys) (await agentKeysModule()).updateWaiting(answer);
  } catch { /* tried again in a moment */ }
}

/// Signed out: nothing of the last person's stays on the page.
function clearAgentChanges() {
  agentPollLast += 1;
  agentPolls = 0;
  agentsProbing = [];
  agentChangesWaiting = 0;
  syncTitle();
  $("agent-pill").hidden = true;
  if (agentKeys) agentKeys.updateWaiting({ pending: 0, waiting: [] });
}

$("agent-pill-open").addEventListener("click", () => {
  agentKeysModule().then((module) => module.openWaiting()).catch((err) => toast(err.message, true));
});

// ---- Deadlines in records (records.rs): what has passed or is coming up ----

const DUE_HIDDEN_KEY = "ownnas-due-hidden";
let dueTimer = null;
let dueItems = [];

/// How far off a deadline is, in words.
function dueWhen(days) {
  if (days === 0) return "Today";
  if (days === 1) return "Tomorrow";
  if (days === -1) return "Yesterday";
  return days < 0 ? `${-days} days ago` : `In ${days} days`;
}

async function pollDue() {
  const pill = $("due-pill");
  if (!state.me) { pill.hidden = true; return; }
  let answer;
  try { answer = await api("/api/due"); } catch { return; }
  dueItems = answer.due || [];
  const overdue = dueItems.filter((item) => item.overdue).length;
  const soon = dueItems.length - overdue;
  if (!dueItems.length) { pill.hidden = true; return; }
  const parts = [];
  if (overdue) parts.push(`${overdue} overdue`);
  if (soon) parts.push(`${soon} due soon`);
  $("due-pill-text").textContent = parts.join(" · ");
  pill.classList.toggle("is-overdue", overdue > 0);
  // Hidden until the list changes (something new, or a day passes for one overdue).
  const key = dueItems.map((item) => `${item.path}|${item.field}|${item.date}`).join("\n");
  pill.dataset.key = key;
  let hidden = "";
  try { hidden = localStorage.getItem(DUE_HIDDEN_KEY) || ""; } catch {}
  pill.hidden = hidden === key;
  if (!$("due-dialog").open) return;
  paintDue();
}

function paintDue() {
  $("due-list").innerHTML = dueItems.map((item) => `<li>
    <span class="due-when${item.overdue ? " is-overdue" : ""}" title="${esc(item.date)}">${esc(dueWhen(item.days))}</span>
    <span class="due-what"><a href="#" data-due-go="${esc(item.path)}" data-due-folder="${item.folder ? 1 : 0}">${esc(item.title)}</a><small>${esc(item.kind)} · ${esc(item.field)} ${esc(item.date)}</small></span>
  </li>`).join("") || `<li class="muted">Nothing is due.</li>`;
}

$("due-pill-open").addEventListener("click", () => {
  paintDue();
  $("due-dialog").showModal();
});
$("due-pill-later").addEventListener("click", () => {
  const pill = $("due-pill");
  pill.hidden = true;
  try { localStorage.setItem(DUE_HIDDEN_KEY, pill.dataset.key || ""); } catch {}
});
$("due-list").addEventListener("click", (event) => {
  const link = event.target.closest("[data-due-go]");
  if (!link) return;
  event.preventDefault();
  $("due-dialog").close();
  const path = link.dataset.dueGo;
  (link.dataset.dueFolder === "1" ? go(path) : openFileByPath(path)).catch((err) => toast(err.message, true));
});

// ---- A reminder when the Trash has held things a long time (they stay until it is emptied) ----

const TRASH_SNOOZE_KEY = "ownnas-trash-snooze";
const TRASH_SNOOZE_DAYS = 14;
const TRASH_OLD_DAYS = 30;
let trashTimer = null;

async function pollTrashReminder() {
  const pill = $("trash-pill");
  let until = 0;
  try { until = Number(localStorage.getItem(TRASH_SNOOZE_KEY) || 0); } catch {}
  if (!state.me || state.me.readonly || Date.now() < until) {
    pill.hidden = true;
    return;
  }
  let summary;
  try { summary = await api(`/api/trash/summary?days=${TRASH_OLD_DAYS}`); } catch { return; }
  if (!summary.oldItems) {
    pill.hidden = true;
    return;
  }
  const items = summary.oldItems === 1 ? "1 item" : `${summary.oldItems} items`;
  const size = formatSize(summary.oldBytes, false);
  $("trash-pill-text").textContent = `Trash: ${items} from over a month ago · ${size}`;
  $("trash-pill-short").textContent = `Trash ${size}`;
  pill.dataset.items = items;
  pill.dataset.size = size;
  pill.hidden = false;
}

$("trash-pill-open").addEventListener("click", () => go(".ownnas-trash").catch((err) => toast(err.message, true)));
$("trash-pill-empty").addEventListener("click", async () => {
  const pill = $("trash-pill");
  const question = `Permanently delete the ${pill.dataset.items} (${pill.dataset.size}) that have been in the Trash for over a month? The rest of the Trash stays.`;
  if (!await askConfirm(question, "Delete Them")) return;
  try {
    const result = await api(`/api/trash/empty?olderThanDays=${TRASH_OLD_DAYS}`, { method: "POST" });
    pill.hidden = true;
    toast(result.removed === 1 ? "Deleted 1 item from the Trash" : `Deleted ${result.removed} items from the Trash`);
    api("/api/storage/measure", { method: "POST" }).then(paintStorage).catch(() => {});
    invalidateFolderSizes();
    if (inTrashPath(state.path)) await load(state.path);
  } catch (err) {
    toast(err.message, true);
  }
});
$("trash-pill-later").addEventListener("click", () => {
  $("trash-pill").hidden = true;
  try { localStorage.setItem(TRASH_SNOOZE_KEY, String(Date.now() + TRASH_SNOOZE_DAYS * 24 * 60 * 60 * 1000)); } catch {}
  toast("We'll remind you again in two weeks.");
});
$("update-pill-later").addEventListener("click", () => {
  const pill = $("update-pill");
  pill.hidden = true;
  const until = Date.now() + UPDATE_SNOOZE_DAYS * 24 * 60 * 60 * 1000;
  try { localStorage.setItem(UPDATE_SNOOZE_KEY, JSON.stringify({ version: pill.dataset.version, until })); } catch {}
  toast(`We'll remind you again in a week.`);
});

boot();
applyTheme(currentTheme());

$("login-form").addEventListener("submit", async (event) => {
  event.preventDefault();
  $("login-error").textContent = "";
  const code = $("login-code-row").hidden ? undefined : $("login-code").value.trim();
  try {
    await api("/api/login", {
      method: "POST",
      allow401: true,
      json: { username: $("login-user").value, password: $("login-pass").value, code },
    });
    $("login-pass").value = "";
    $("login-code").value = "";
    $("login-code-row").hidden = true;
    await boot();
  } catch (err) {
    // The password was right; this account also wants a code from its authenticator app.
    if (err.data && err.data.twoFactor) {
      $("login-code-row").hidden = false;
      $("login-code").value = "";
      $("login-code").focus();
    }
    $("login-error").textContent = err.message;
  }
});
// Another name or password starts again without the code.
for (const id of ["login-user", "login-pass"]) {
  $(id).addEventListener("input", () => {
    if (!$("login-code-row").hidden) $("login-code-row").hidden = true;
  });
}

// ---- Two-factor sign-in: codes from an authenticator app, and recovery codes ----

function twoFactorPart(tag, attrs = {}, ...children) {
  const element = document.createElement(tag);
  for (const [key, value] of Object.entries(attrs)) {
    if (key === "class") element.className = value;
    else if (key.startsWith("on")) element.addEventListener(key.slice(2), value);
    else element.setAttribute(key, value);
  }
  element.append(...children.filter((child) => child !== null && child !== undefined));
  return element;
}

async function openTwoFactor() {
  $("two-factor-error").textContent = "";
  $("two-factor-body").replaceChildren(twoFactorPart("p", { class: "muted" }, "Loading…"));
  if (!$("two-factor-dialog").open) $("two-factor-dialog").showModal();
  try {
    const status = await api("/api/two-factor");
    showTwoFactorStatus(status);
  } catch (err) {
    $("two-factor-error").textContent = err.message;
  }
}

/// A password field and a button, for the steps that ask for the account password again.
function passwordStep(label, buttonText, run) {
  const password = twoFactorPart("input", { type: "password", autocomplete: "current-password", required: "" });
  const button = twoFactorPart("button", { type: "submit", class: "primary" }, buttonText);
  const form = twoFactorPart("form", { class: "two-factor-step" }, twoFactorPart("label", {}, label, password), button);
  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    $("two-factor-error").textContent = "";
    button.disabled = true;
    try {
      await run(password.value);
    } catch (err) {
      $("two-factor-error").textContent = err.message;
      button.disabled = false;
    }
  });
  setTimeout(() => password.focus(), 0);
  return form;
}

function showTwoFactorStatus(status) {
  const body = $("two-factor-body");
  if (!status.enabled) {
    body.replaceChildren(
      twoFactorPart("p", {}, "Off. Signing in needs only your password."),
      twoFactorPart("p", { class: "muted" }, "With it on, signing in also asks for a 6-digit code from an authenticator app on your phone (Google Authenticator, Microsoft Authenticator, 1Password, Aegis…), so a stolen password is not enough. It is needed to use terminals from outside your network."),
      passwordStep("Your account password", "Turn on…", async (password) => {
        const setup = await api("/api/two-factor/setup", { method: "POST", json: { accountPassword: password } });
        showTwoFactorScan(setup);
      }),
    );
    return;
  }
  const left = status.recoveryLeft;
  body.replaceChildren(
    twoFactorPart("p", {}, "On. Signing in asks for a code from your authenticator app."),
    twoFactorPart("p", { class: left <= 2 ? "text-warning" : "muted" }, `${left} recovery code${left === 1 ? "" : "s"} left.${left <= 2 ? " Make new ones before they run out." : ""}`),
    twoFactorPart("div", { class: "two-factor-choices" },
      twoFactorPart("button", { type: "button", onclick: () => body.replaceChildren(passwordStep("Your account password", "Make new recovery codes", async (password) => {
        const made = await api("/api/two-factor/recovery", { method: "POST", json: { accountPassword: password } });
        showRecoveryCodes(made.recoveryCodes, "New recovery codes. The old ones no longer work.");
      })) }, "New recovery codes…"),
      // An account that must use it cannot turn it off (the server refuses too).
      state.me && state.me.twoFactorRequired ? null : twoFactorPart("button", { type: "button", class: "danger", onclick: () => body.replaceChildren(passwordStep("Your account password", "Turn off", async (password) => {
        await api("/api/two-factor/disable", { method: "POST", json: { accountPassword: password } });
        toast("Two-factor sign-in is off");
        showTwoFactorStatus({ enabled: false });
      })) }, "Turn off…"),
    ),
    ...(state.me && state.me.twoFactorRequired ? [twoFactorPart("p", { class: "muted" }, "An administrator requires it for this account, so it cannot be turned off.")] : []),
  );
}

$("two-factor-rule").addEventListener("change", async () => {
  const select = $("two-factor-rule");
  select.disabled = true;
  try {
    const done = await api("/api/users/two-factor-rule", { method: "POST", json: { rule: select.value } });
    select.dataset.saved = done.twoFactorRule;
    const who = { nobody: "No account", admins: "Administrators", everyone: "Every account" }[done.twoFactorRule];
    toast(done.twoFactorRule === "nobody" ? "Two-factor sign-in is no longer required" : `${who} must use two-factor sign-in from outside your network`);
    state.me.twoFactorRequired = done.twoFactorRule === "everyone" || (done.twoFactorRule === "admins" && state.me.admin);
    await loadUsers();
  } catch (err) {
    select.value = select.dataset.saved || "nobody";
    toast(err.message, true);
  } finally {
    select.disabled = false;
  }
});

function showTwoFactorScan(setup) {
  const body = $("two-factor-body");
  const picture = twoFactorPart("img", { class: "two-factor-qr", alt: "QR code for your authenticator app" });
  if (setup.qr) picture.src = URL.createObjectURL(new Blob([setup.qr], { type: "image/svg+xml" }));
  const code = twoFactorPart("input", { inputmode: "numeric", autocomplete: "one-time-code", maxlength: "7", placeholder: "123456", required: "" });
  const button = twoFactorPart("button", { type: "submit", class: "primary" }, "Turn on");
  const form = twoFactorPart("form", { class: "two-factor-step" }, twoFactorPart("label", {}, "The 6-digit code the app shows", code), button);
  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    $("two-factor-error").textContent = "";
    button.disabled = true;
    try {
      const done = await api("/api/two-factor/enable", { method: "POST", json: { code: code.value } });
      state.me.twoFactor = true;
      showRecoveryCodes(done.recoveryCodes, "Two-factor sign-in is on. Other devices signed in to this account were signed out.");
    } catch (err) {
      $("two-factor-error").textContent = err.message;
      button.disabled = false;
    }
  });
  body.replaceChildren(
    twoFactorPart("p", {}, "1. Scan this with your authenticator app, or type the key into it."),
    twoFactorPart("div", { class: "two-factor-scan" }, picture, twoFactorPart("code", { class: "two-factor-secret" }, setup.secret.replace(/(.{4})/g, "$1 ").trim())),
    twoFactorPart("p", {}, "2. Enter the code it shows, to check it is set up right."),
    form,
  );
  setTimeout(() => code.focus(), 0);
}

function showRecoveryCodes(codes, heading) {
  const text = codes.join("\n");
  const save = () => {
    const link = document.createElement("a");
    link.href = URL.createObjectURL(new Blob([`OwnNAS recovery codes for ${state.me?.username || ""} (${location.host})\nEach one signs in once, in place of a code from the app.\n\n${text}\n`], { type: "text/plain" }));
    link.download = "ownnas-recovery-codes.txt";
    link.click();
  };
  $("two-factor-body").replaceChildren(
    twoFactorPart("p", {}, heading),
    twoFactorPart("p", { class: "muted" }, "Keep these recovery codes somewhere safe, away from your phone. Each one signs you in once if you lose the phone. They are shown only now."),
    twoFactorPart("ol", { class: "two-factor-codes" }, ...codes.map((code) => twoFactorPart("li", {}, twoFactorPart("code", {}, code)))),
    twoFactorPart("div", { class: "two-factor-choices" },
      twoFactorPart("button", { type: "button", onclick: () => navigator.clipboard?.writeText(text).then(() => toast("Recovery codes copied")) }, "Copy"),
      twoFactorPart("button", { type: "button", onclick: save }, "Download"),
    ),
  );
}

$("two-factor-btn").addEventListener("click", () => openTwoFactor());

$("logout-btn").addEventListener("click", async () => {
  await api("/api/logout", { method: "POST" });
  showLogin("");
});

$("password-btn").addEventListener("click", () => {
  $("pw-error").textContent = "";
  $("pw-current").value = "";
  $("pw-new").value = "";
  $("pw-repeat").value = "";
  $("password-dialog").showModal();
});

$("password-form").addEventListener("submit", async (event) => {
  if (event.submitter && event.submitter.value === "cancel") return;
  event.preventDefault();
  $("pw-error").textContent = "";
  if ($("pw-new").value !== $("pw-repeat").value) {
    $("pw-error").textContent = "The new passwords do not match.";
    return;
  }
  try {
    await api("/api/password", {
      method: "POST",
      json: { current: $("pw-current").value, new: $("pw-new").value },
    });
    $("password-dialog").close();
    toast("Password updated");
  } catch (err) {
    $("pw-error").textContent = err.message;
  }
});

$("crumbs").addEventListener("click", (event) => {
  // The pencil, or the empty space after the last folder, as in a file explorer.
  if (event.target.closest("[data-edit-path]") || event.target === $("crumbs")) {
    editPath();
    return;
  }
  const button = event.target.closest("[data-go]");
  if (!button) return;
  go(button.dataset.go).catch((err) => toast(err.message, true));
});

$("notes-btn").addEventListener("click", () => {
  location.hash = "#notes";
});

$("wiki-btn").addEventListener("click", () => {
  location.hash = "#wiki";
});

$("remotes-btn").addEventListener("click", () => {
  location.hash = "#remotes";
});

$("gallery-btn").addEventListener("click", () => {
  location.hash = "#gallery";
});

$("crumbs").addEventListener("click", (event) => {
  if (event.target.closest("[data-gallery-home]")) location.hash = "#gallery";
});

$("preview-add-album").addEventListener("click", () => {
  if (!state.current) return;
  const path = state.current.path;
  gallery()
    .then((api) => api.pickAlbum([path]))
    .then(() => (state.current && state.current.path === path ? loadAnnotations(path) : null))
    .catch((err) => toast(err.message, true));
});

$("refresh-btn").addEventListener("click", () => {
  const button = $("refresh-btn");
  button.classList.add("is-spinning");
  Promise.all([refreshFolder(), refreshStorage(true).catch(() => {})])
    .catch((err) => toast(err.message, true))
    .finally(() => button.classList.remove("is-spinning"));
});

$("brand-home").title = `Go to library root (${shortcutLabel("H")})`;
$("brand-home").addEventListener("click", () => {
  go("").catch((err) => toast(err.message, true));
});

// Explicitly focus the file pane before marquee selection prevents default focus.
document.querySelector(".explorer-content").addEventListener("pointerdown", (event) => {
  if (event.button !== 0) return;
  if (event.target.closest("#search-panel, .details-header, button, a, input, textarea, select, [contenteditable]:not([contenteditable=\"false\"])")) return;
  const files = $("files");
  files.classList.add("pointer-focused");
  files.focus({ preventScroll: true });
}, true);

document.addEventListener("keydown", () => {
  $("files").classList.remove("pointer-focused");
}, true);

$("files").addEventListener("click", (event) => {
  if (event.target.closest("[data-column-entry]")) return;
  if (skipNextClick) {
    skipNextClick = false;
    return;
  }
  const groupButton = event.target.closest("[data-file-group]");
  if (groupButton) {
    const key = groupButton.dataset.fileGroup;
    if (state.collapsedGroups.has(key)) state.collapsedGroups.delete(key);
    else state.collapsedGroups.add(key);
    const visible = new Set(displayedEntries().map((entry) => entry.path));
    state.selected = new Set([...state.selected].filter((path) => visible.has(path)));
    renderFiles();
    $("files").focus({ preventScroll: true });
    return;
  }
  const sortButton = event.target.closest("[data-detail-sort]");
  if (sortButton) {
    const key = sortButton.dataset.detailSort;
    state.direction = state.sort === key && state.direction === "asc" ? "desc" : "asc";
    state.sort = key;
    localStorage.setItem("ownnas-sort", key);
    localStorage.setItem("ownnas-dir", state.direction);
    syncControls();
    renderFiles();
    return;
  }
  if (event.target.closest(".details-header")) return;
  const tagButton = event.target.closest("[data-filter-tag]");
  if (tagButton) {
    event.stopPropagation();
    const tag = tagButton.dataset.filterTag;
    state.filter = `tag:${tag}`;
    $("search").value = state.filter;
    clearDeepSearch();
    renderFiles();
    $("search").focus();
    runDeepSearch().catch((err) => toast(err.message, true));
    return;
  }
  const menuButton = event.target.closest("[data-menu-for]");
  if (menuButton) {
    event.stopPropagation();
    const path = menuButton.dataset.menuFor;
    if (!state.selected.has(path)) selectOnly(path);
    const entry = findEntry(path);
    const rect = menuButton.getBoundingClientRect();
    const pasteInto = state.selected.size === 1 && entry && entry.dir ? entry.path : state.path;
    openSelectionMenu(rect.left, rect.bottom + 4, pasteInto);
    return;
  }
  const card = event.target.closest("[data-path]");
  if (!card) {
    if (event.target === $("files") || $("files").contains(event.target)) {
      // Empty-space click clears unless Ctrl/Cmd keeps the current selection.
      if (!(event.ctrlKey || event.metaKey)) {
        state.selected = new Set();
        state.anchor = "";
        state.focus = "";
        paintSelection();
      }
    }
    return;
  }
  if (event.detail > 1) return;
  const path = card.dataset.path;
  // Windows Explorer-style: Ctrl/Cmd toggles, Shift selects a range.
  if (event.shiftKey) {
    event.preventDefault();
    selectRange(path);
  } else if (event.ctrlKey || event.metaKey) {
    event.preventDefault();
    toggleSelected(path);
  } else {
    selectOnly(path);
    if (!$("preview").hidden) {
      const entry = findEntry(path);
      if (entry && !entry.dir) {
        openEntry(entry).catch((err) => toast(err.message, true));
      }
    }
  }
});

$("files").addEventListener("mousedown", (event) => {
  if (event.button !== 0) return;
  if (event.target.closest(".more, button, a, input, .details-header, [data-filter-tag], [data-menu-for]")) return;
  // Keep Ctrl/Shift clicks from selecting card text instead of toggling selection.
  if ((event.ctrlKey || event.metaKey || event.shiftKey) && event.target.closest("[data-path]")) {
    event.preventDefault();
  }
  // Rubber-band selection starts on empty space, not on a file card.
  if (event.target.closest("[data-path]")) return;
  beginMarquee(event);
});

function beginMarquee(event) {
  event.preventDefault();
  closeMenu();
  const additive = event.ctrlKey || event.metaKey;
  marquee = {
    x0: event.clientX,
    y0: event.clientY,
    additive,
    origin: additive ? new Set(state.selected) : new Set(),
    moved: false,
  };
  $("files").classList.add("selecting");
  const box = $("marquee");
  box.hidden = false;
  placeMarquee(event.clientX, event.clientY);
  window.addEventListener("mousemove", onMarqueeMove);
  window.addEventListener("mouseup", endMarquee);
}

function placeMarquee(x1, y1) {
  const box = $("marquee");
  const left = Math.min(marquee.x0, x1);
  const top = Math.min(marquee.y0, y1);
  box.style.left = `${left}px`;
  box.style.top = `${top}px`;
  box.style.width = `${Math.abs(x1 - marquee.x0)}px`;
  box.style.height = `${Math.abs(y1 - marquee.y0)}px`;
}

function onMarqueeMove(event) {
  if (!marquee) return;
  const dist = Math.hypot(event.clientX - marquee.x0, event.clientY - marquee.y0);
  if (!marquee.moved && dist < 3) return;
  marquee.moved = true;
  skipNextClick = true;
  placeMarquee(event.clientX, event.clientY);
  applyMarqueeSelection();
}

function applyMarqueeSelection() {
  const band = $("marquee").getBoundingClientRect();
  const next = new Set(marquee.origin);
  let lastHit = "";
  document.querySelectorAll("#files .card").forEach((card) => {
    const box = card.getBoundingClientRect();
    const hit = !(
      box.right < band.left
      || box.left > band.right
      || box.bottom < band.top
      || box.top > band.bottom
    );
    if (!hit) return;
    next.add(card.dataset.path);
    lastHit = card.dataset.path;
  });
  state.selected = next;
  if (lastHit) {
    state.anchor = lastHit;
    state.focus = lastHit;
  }
  paintSelection();
}

function endMarquee() {
  window.removeEventListener("mousemove", onMarqueeMove);
  window.removeEventListener("mouseup", endMarquee);
  $("files").classList.remove("selecting");
  const box = $("marquee");
  box.hidden = true;
  box.style.width = "0";
  box.style.height = "0";
  if (marquee && marquee.moved) skipNextClick = true;
  marquee = null;
}

$("files").addEventListener("dblclick", (event) => {
  const card = event.target.closest("[data-path]");
  if (!card || event.target.closest(".more")) return;
  openEntry(findEntry(card.dataset.path)).catch((err) => toast(err.message, true));
});

$("files").addEventListener("contextmenu", (event) => {
  if (!state.me) return;
  // Ctrl+click is multi-select (Explorer style), not a context menu shortcut.
  // An item in any layout: a card (icons, masonry), a row (details), or an entry in the columns
  // view, so every layout gets the same menu.
  const card = event.target.closest("[data-path], [data-column-entry]");
  const cardPath = card && (card.dataset.path || card.dataset.columnEntry);
  if (event.ctrlKey) {
    event.preventDefault();
    if (card) {
      toggleSelected(cardPath);
      skipNextClick = true;
    }
    return;
  }
  event.preventDefault();
  if (card) {
    const path = cardPath;
    if (!state.selected.has(path)) selectOnly(path);
    const entry = findEntry(path);
    const pasteInto = state.selected.size === 1 && entry && entry.dir ? entry.path : state.path;
    openSelectionMenu(event.clientX, event.clientY, pasteInto);
    return;
  }
  state.selected = new Set();
  state.anchor = "";
  state.focus = "";
  paintSelection();
  openSelectionMenu(event.clientX, event.clientY, state.path);
});

function runMenuAction(button, entries, pasteInto) {
  const format = button.dataset.format || "";
  const action = button.getAttribute("data-menu");
  const one = entries.length === 1 ? entries[0] : null;
  if (action === "folderAppearance") customizeFolders(entries).catch(err => toast(err.message, true));
  if (action === "describeFolder") describeFolder(one ? one.path : state.path).catch((err) => toast(err.message, true));
  if (action === "keepHistory") openKeepHistory(one ? one.path : state.path).catch((err) => toast(err.message, true));
  if (action === "history") openHistory(one ? one.path : state.historyOf || state.path).catch((err) => toast(err.message, true));
  if (action === "protect") setProtection(entries, true, format === "contents").catch((err) => toast(err.message, true));
  if (action === "unprotect") setProtection(entries, false).catch((err) => toast(err.message, true));
  if (action === "finder") openInFinder(one ? one.path : state.path);
  if (action === "open" && one) openEntry(one).catch((err) => toast(err.message, true));
  if (action === "download") {
    downloadEntries(entries).catch((err) => {
      if (err.cancel) toast("Download cancelled");
      else toast(err.message, true);
    });
  }
  if (action === "copy") setClipboard("copy", entries);
  if (action === "cut") setClipboard("cut", entries);
  if (action === "paste") pasteClipboard(pasteInto).catch((err) => toast(err.message, true));
  if (action === "mkdir") createFolder().catch((err) => toast(err.message, true));
  if (action === "newfile") createFile().catch((err) => toast(err.message, true));
  if (action === "addReadme") addReadme().catch((err) => toast(err.message, true));
  if (action === "folderWith") createFolderWithSelection(entries).catch((err) => toast(err.message, true));
  if (action === "rename") renameEntries(entries).catch((err) => toast(err.message, true));
  if (action === "restore") restoreEntries(entries).catch((err) => toast(err.message, true));
  if (action === "delete") deleteEntries(entries).catch((err) => toast(err.message, true));
  if (action === "deleteBlock") {
    deleteAndBlock(entries.map((entry) => entry.path))
      .then((done) => {
        if (!done) return;
        invalidateFolderSizes();
        return load(state.path);
      })
      .catch((err) => toast(err.message, true));
  }
  if (action === "duplicate") duplicateEntries(entries).catch((err) => toast(err.message, true));
  if (action === "move") moveEntries(entries).catch((err) => toast(err.message, true));
  if (action === "convert") convertImages(entries, format).catch((err) => toast(err.message, true));
  if (action === "resize") resizeImages(entries.map((entry) => entry.path)).catch((err) => toast(err.message, true));
  if (action === "convertVideo") convertVideos(entries.map((entry) => entry.path)).catch((err) => toast(err.message, true));
  if (action === "compress") compressEntries(entries, format).catch((err) => toast(err.message, true));
  if (action === "extract") extractEntries(entries).catch((err) => toast(err.message, true));
  if (action === "extractHere") extractEntries(entries, { here: true }).catch((err) => toast(err.message, true));
  if (action === "pdfExtract") pdfExtractPages(entries).catch((err) => toast(err.message, true));
  if (action === "pdfSplit") pdfSplitPages(entries).catch((err) => toast(err.message, true));
  if (action === "pdfRotate") pdfRotatePages(entries).catch((err) => toast(err.message, true));
  if (action === "pdfMerge") pdfMergeEntries(entries).catch((err) => toast(err.message, true));
  if (action === "upload") $("upload-input").click();
  if (action === "uploadFolder") $("folder-input").click();
  if (action === "uploadsLog") openUploadLog().catch((err) => toast(err.message, true));
  if (action === "downloadZip") $("zip-link").click();
  if (action === "search") focusSearch();
  if (action === "library") $("library-btn").click();
  if (action === "gallery") location.hash = "#gallery";
  if (["playFolder", "shuffleFolder", "playSongs", "queueSongs", "playPlaylist", "shufflePlaylist", "queuePlaylist"].includes(action)) {
    playMusic(action, entries).catch((err) => toast(err.message, true));
  }
  if (action === "addToAlbum") gallery().then((api) => api.pickAlbum(entries.map((entry) => entry.path))).catch((err) => toast(err.message, true));
  if (action === "showInWorkspace") gallery().then((api) => api.showInWorkspaces(entries.map((entry) => entry.path))).catch((err) => toast(err.message, true));
  if (action === "sortFolder") openSortDialog(one && one.dir ? one.path : state.path);
  if (action === "renameMany") openRenameDialog(entries.map((entry) => entry.path));
  if (action === "photoDate") openPhotoDateDialog(entries.map((entry) => entry.path)).catch((err) => toast(err.message, true));
  if (action === "nearDuplicates") openNearDuplicates(one && one.dir ? one.path : state.path);
  if (action === "tidy") openTidyDialog(one && one.dir ? one.path : state.path);
  if (action === "showFolderInWorkspace") {
    const folders = entries.length ? entries.map((entry) => entry.path) : [state.path];
    gallery().then((api) => api.showFoldersInWorkspaces(folders)).catch((err) => toast(err.message, true));
  }
  if (action === "bookmark") $("bookmark-btn").click();
  if (action === "usage") $("usage-btn").click();
  if (action === "reindex") reindexFolder(one && one.dir ? one.path : state.path).catch((err) => toast(err.message, true));
  if (action === "duplicates") openDuplicatesFinder(one && one.dir ? one.path : state.path).catch((err) => toast(err.message, true));
  if (action === "findSimilar" && one) findSimilar(one.path).catch((err) => toast(err.message, true));
  if (action === "versions" && one) openVersions(one.path).catch((err) => toast(err.message, true));
  if (action === "activity") $("activity-btn").click();
  if (action === "agentShare") {
    agentKeysModule().then((module) => module.shareDialog(entries.map((entry) => entry.path), one ? one.name : `${entries.length} items`)).catch((err) => toast(err.message, true));
  }
  if (action === "agentAccess") {
    agentKeysModule().then((module) => module.accessDialog(entries.map((entry) => entry.path), one ? one.name : `${entries.length} items`)).catch((err) => toast(err.message, true));
  }
  if (action === "bulkTag") bulkTagEntries(entries).catch((err) => toast(err.message, true));
  if (action === "emptyTrash") $("empty-trash-btn").click();
  if (action === "terminal") openTerminalAt(one && one.dir ? one.path : state.path);
  if (action === "agent") openTerminalAt(one && one.dir ? one.path : state.path, format);
  if (action === "terminals") {
    terminalPanel().then((module) => module.show()).catch((err) => toast(err.message, true));
  }
  if (action === "toggleHidden") {
    const toggle = $("hidden-toggle");
    toggle.checked = !toggle.checked;
    toggle.dispatchEvent(new Event("change", { bubbles: true }));
  }
}

// A submenu sits beside its button; once the menu scrolls, that button has moved away.
$("menu").addEventListener("scroll", () => closeMenuSub(), { passive: true });
$("menu").addEventListener("click", (event) => {
  const button = event.target.closest("[data-menu]");
  if (!button) return;
  event.preventDefault();
  event.stopPropagation();
  const action = button.getAttribute("data-menu");
  if (state.menuHandler) {
    const handler = state.menuHandler;
    closeMenu();
    handler(action, button);
    return;
  }
  if (action === "convertMenu") {
    openMenuSub("convert", button);
    return;
  }
  if (action === "compressMenu") {
    openMenuSub("compress", button);
    return;
  }
  if (action === "pdfMenu") {
    openMenuSub("pdf", button);
    return;
  }
  if (action === "protectMenu") {
    openMenuSub("protect", button);
    return;
  }
  const entries = state.menuEntries.slice();
  const pasteInto = state.pasteInto;
  closeMenu();
  runMenuAction(button, entries, pasteInto);
});

$("menu-sub").addEventListener("click", (event) => {
  const button = event.target.closest("[data-menu]");
  if (!button) return;
  event.preventDefault();
  event.stopPropagation();
  const entries = state.menuEntries.slice();
  const pasteInto = state.pasteInto;
  closeMenu();
  runMenuAction(button, entries, pasteInto);
});

// Capture outside clicks before file/menu handlers stop propagation.
document.addEventListener("pointerdown", (event) => {
  if (!$("search-panel").hidden && (!event.target.closest("#search-panel, .search-wrap") || event.target.closest("#library-btn"))) {
    clearDeepSearch();
  }
}, true);

document.addEventListener("click", (event) => {
  if (
    !event.target.closest("#menu")
    && !event.target.closest("#menu-sub")
    && !event.target.closest(".more")
    && !event.target.closest("#fab-menu")
  ) closeMenu();
});

$("preview-album-badge").addEventListener("click", (event) => {
  event.stopPropagation();
  const albums = event.currentTarget.albums || [];
  if (!$("menu").hidden) return closeMenu();
  const rect = event.currentTarget.getBoundingClientRect();
  const html = `<div class="menu-label">${albums.length === 1 ? "In this album" : `In these ${albums.length} albums`}</div>`
    + albums.map((album) => `<button type="button" data-menu="album" data-album-id="${album.id}">${esc(album.name)}</button>`).join("");
  openCustomMenu(rect.left, rect.bottom + 6, html, (_action, button) => {
    if (!closePreview()) return;
    location.hash = `#gallery/albums/${button.dataset.albumId}`;
  });
});

$("preview-low-quality").addEventListener("click", async (event) => {
  if (!state.current) return;
  const path = state.current.path;
  const on = !event.currentTarget.marked;
  try {
    await api("/api/gallery/low-quality", { method: "POST", json: { paths: [path], lowQuality: on } });
    toast(on ? "Marked as low quality. It is left out of Photos; see Low quality." : "No longer low quality");
    if (state.current && state.current.path === path) renderLowQuality(true, on);
    if (galleryOpen()) galleryApi?.lowQualityChanged([path], on);
  } catch (err) {
    toast(err.message, true);
  }
});

// The path under the name: its folder in Files, with the file selected.
$("preview-path").addEventListener("click", () => {
  if (!state.current) return;
  const path = state.current.path;
  const folder = parentPath(path);
  if (state.editor && state.editor.dirty && !window.confirm("You have unsaved edits. Discard them?")) return;
  if (state.editor) state.editor.dirty = false;
  state.reveal = path;
  // Reloaded even when it is the folder shown, so the selection is made once it is listed.
  go(folder).catch((err) => toast(err.message, true));
});

$("preview-close").addEventListener("click", () => {
  closePreview();
});

$("preview-expand").addEventListener("click", () => {
  setPreviewFullscreen(!$("preview").classList.contains("is-fullscreen"));
});
setPreviewFullscreen(false);

$("preview-body").addEventListener("click", (event) => {
  const button = event.target.closest("[data-editor]");
  if (!button || !state.editor) return;
  const action = button.getAttribute("data-editor");
  if (action === "mode") {
    syncEditorFromDom();
    state.editor.mode = button.getAttribute("data-mode") || "view";
    paintTextEditor();
    const focus = $("preview-body").querySelector("[data-editor-input], [data-csv-editor] input");
    if (focus) focus.focus();
    return;
  }
  if (action === "save") {
    saveEditor().catch((err) => toast(err.message, true));
    return;
  }
  if (action === "add-row" || action === "add-col" || action === "del-row" || action === "del-col") {
    mutateCsvGrid(action);
  }
});

$("preview-body").addEventListener("input", (event) => {
  if (!state.editor || state.editor.mode !== "edit") return;
  if (!event.target.closest("[data-editor-input], [data-csv-editor]")) return;
  markEditorDirty();
  const area = event.target.closest("[data-editor-input]");
  if (area) updateLinkMenu(area).catch(() => closeLinkMenu());
});

// ---- Sort into folders: a folder's files into sub-folders by date, kind, extension… ----

const SORT_PATTERNS = [
  ["{YYYY}/{MM}", "Year / month (2024/03)"],
  ["{YYYY}-{MM}", "Year-month (2024-03)"],
  ["{YYYY}/{MM}/{DD}", "Year / month / day (2024/03/09)"],
  ["{YYYY}", "Year (2024)"],
  ["{YYYY}/{MM} {MMMM}", "Year / month with its name (2024/03 March)"],
  ["{type}", "Kind (Pictures, Videos, Music, Documents…)"],
  ["{ext}", "Extension (jpg, pdf…)"],
  ["{first}", "First letter (A, B…)"],
  ["", "My own pattern…"],
];

function monthNames() {
  return Array.from({ length: 12 }, (_, month) => {
    const name = new Date(2024, month, 1).toLocaleString(undefined, { month: "long" });
    return name.charAt(0).toUpperCase() + name.slice(1);
  });
}

function openSortDialog(folder) {
  const shown = folder ? folder.split("/").pop() : (state.me?.rootName || "Library");
  const dialog = document.createElement("dialog");
  dialog.className = "sort-dialog";
  dialog.innerHTML = `<form method="dialog">
    <h3>Sort “${esc(shown)}” into folders</h3>
    <p class="muted">Moves its files into sub-folders by the pattern. Nothing is overwritten, and you can undo it afterwards.</p>
    <label>Into folders by
      <select data-sort="preset">${SORT_PATTERNS.map(([value, label]) => `<option value="${esc(value)}">${esc(label)}</option>`).join("")}</select>
    </label>
    <label>Pattern
      <input type="text" data-sort="pattern" value="{YYYY}/{MM}" spellcheck="false" autocomplete="off">
      <span class="muted sort-help">{YYYY} year, {MM} month, {DD} day, {MMMM} or {MMM} the month's name, {type} kind, {ext} extension, {first} first letter, / for a folder inside a folder. Other words stay as they are: “Photos {YYYY}”.</span>
    </label>
    <label data-sort="date-row">Date
      <select data-sort="date">
        <option value="taken">Date taken for photos and videos, otherwise last changed</option>
        <option value="name">From the file name (IMG-20260928-WA0006), otherwise date taken</option>
        <option value="modified">Last changed</option>
        <option value="created">Created</option>
      </select>
    </label>
    <label class="sort-check"><input type="checkbox" data-sort="recursive"> Also the files in the folders inside it</label>
    <div class="sort-preview" data-sort="preview" aria-live="polite"><p class="muted">Looking…</p></div>
    <div class="dialog-actions">
      <span class="spacer"></span>
      <button value="cancel" type="submit">Cancel</button>
      <button type="button" class="primary" data-sort="apply" disabled>Sort</button>
    </div>
  </form>`;
  document.body.append(dialog);
  const field = (name) => dialog.querySelector(`[data-sort="${name}"]`);
  const months = monthNames();
  let asked = 0;
  let last = null;
  const settings = () => ({ path: folder, pattern: field("pattern").value.trim(), date: field("date").value, recursive: field("recursive").checked, months });
  const preview = async () => {
    const mine = ++asked;
    const wanted = settings();
    field("date-row").hidden = !/\{(YYYY|MM|DD|MMMM|MMM)\}/.test(wanted.pattern);
    field("apply").disabled = true;
    try {
      const plan = await api("/api/sort-folder", { method: "POST", json: wanted });
      if (mine !== asked) return;
      last = plan;
      const folders = Object.entries(plan.folders);
      const name = (path) => (folder && path.startsWith(`${folder}/`) ? path.slice(folder.length + 1) : path);
      field("preview").innerHTML = plan.total
        ? `<p><strong>${plan.total} file${plan.total === 1 ? "" : "s"}</strong> into ${folders.length} folder${folders.length === 1 ? "" : "s"}${plan.inPlace ? `, ${plan.inPlace} already in place` : ""}${plan.truncated ? " (only the first 50000 files were looked at)" : ""}.</p>
          <ul class="sort-folders">${folders.slice(0, 40).map(([path, count]) => `<li><span>📁 ${esc(name(path))}</span><span class="muted">${count}</span></li>`).join("")}${folders.length > 40 ? `<li class="muted">and ${folders.length - 40} more</li>` : ""}</ul>
          <p class="muted sort-sample">${plan.moves.slice(0, 5).map((move) => `${esc(move.from.split("/").pop())} → ${esc(name(move.to))}/`).join("<br>")}</p>`
        : `<p class="muted">${plan.lookedAt ? `Nothing to move: ${plan.inPlace === plan.lookedAt ? "every file is in place already" : "no file fits"}.` : "There are no files to sort here."}</p>`;
      field("apply").textContent = plan.total ? `Sort ${plan.total} file${plan.total === 1 ? "" : "s"}` : "Sort";
      field("apply").disabled = !plan.total;
    } catch (err) {
      if (mine !== asked) return;
      last = null;
      field("apply").textContent = "Sort";
      field("preview").innerHTML = `<p class="sort-problem">${esc(err.message)}</p>`;
    }
  };
  let timer = null;
  const later = () => { clearTimeout(timer); timer = setTimeout(preview, 250); };
  field("preset").addEventListener("change", () => {
    if (field("preset").value) field("pattern").value = field("preset").value;
    else field("pattern").focus();
    preview();
  });
  field("pattern").addEventListener("input", () => {
    field("preset").value = SORT_PATTERNS.some(([value]) => value === field("pattern").value.trim()) ? field("pattern").value.trim() : "";
    later();
  });
  for (const name of ["date", "recursive"]) field(name).addEventListener("change", preview);
  field("apply").addEventListener("click", async () => {
    if (!last?.total) return;
    field("apply").disabled = true;
    field("apply").textContent = "Sorting…";
    try {
      const done = await api("/api/sort-folder", { method: "POST", json: { ...settings(), apply: true } });
      dialog.close();
      const id = `sort-${Date.now()}`;
      upsertJob(id, {
        title: `Sorted ${done.made.length} file${done.made.length === 1 ? "" : "s"} into ${done.folders} folder${done.folders === 1 ? "" : "s"}`,
        detail: done.failed.length ? `${done.failed.length} could not be moved` : shown,
        percent: 100,
        problem: done.failed.length > 0,
        lines: done.failed.slice(0, 8).map((item) => `${item.path}: ${item.why}`),
        actions: [
          { label: "Undo", run: async () => {
            try {
              const back = await api("/api/sort-folder/undo", { method: "POST", json: { moves: done.made } });
              removeJob(id);
              toast(back.failed.length ? `Put ${back.back} back; ${back.failed.length} could not be` : `Put ${back.back} file${back.back === 1 ? "" : "s"} back`, back.failed.length > 0);
              await load(state.path);
            } catch (err) {
              toast(err.message, true);
            }
          } },
          { label: "Dismiss", run: () => removeJob(id) },
        ],
      });
      openJobsPanel();
      await load(state.path);
    } catch (err) {
      toast(err.message, true);
      field("apply").disabled = false;
      field("apply").textContent = "Sort";
    }
  });
  dialog.addEventListener("close", () => dialog.remove());
  dialog.showModal();
  preview();
}

// ---- Tidy up a folder: largest files, empty folders, photo dates, comparing ----

/// Calendar seconds (a date as written, no time zone) as "2024-03-09 14:32".
const calendarText = (seconds) => new Date(seconds * 1000).toISOString().slice(0, 16).replace("T", " ");

function openTidyDialog(folder) {
  const shown = folder ? folder.split("/").pop() : (state.me?.rootName || "Library");
  const write = state.me && !state.me.readonly;
  const inside = (path) => (folder && path.startsWith(`${folder}/`) ? path.slice(folder.length + 1) : path);
  const dialog = document.createElement("dialog");
  dialog.className = "near-dialog tidy-dialog";
  dialog.innerHTML = `<form method="dialog">
    <h3>Tidy up “${esc(shown)}”</h3>
    <div class="tidy-tabs" role="tablist">
      <button type="button" role="tab" data-tab="large" aria-selected="true">Largest files</button>
      <button type="button" role="tab" data-tab="empty" aria-selected="false">Empty folders</button>
      <button type="button" role="tab" data-tab="dates" aria-selected="false">Photo dates</button>
      <button type="button" role="tab" data-tab="compare" aria-selected="false">Compare</button>
    </div>
    <div class="tidy-body" data-tidy="body"></div>
    <div class="dialog-actions">
      <span class="spacer"></span>
      <button value="cancel" type="submit">Close</button>
      <button type="button" class="primary" data-tidy="act" hidden></button>
    </div>
  </form>`;
  document.body.append(dialog);
  const body = dialog.querySelector('[data-tidy="body"]');
  const act = dialog.querySelector('[data-tidy="act"]');
  let tab = "large";
  let action = null;
  const ticked = () => [...body.querySelectorAll("input[data-path]:checked")].map((box) => box.dataset.path);
  const updateAct = (label) => {
    const count = ticked().length;
    act.hidden = !write || !action || !count;
    act.textContent = label(count);
  };
  const checklist = (items, row, checked) => `<ul class="tidy-list">${items.map((item) => `<li><label><input type="checkbox" data-path="${esc(item.path)}"${checked ? " checked" : ""}>${row(item)}</label></li>`).join("")}</ul>`;
  const trash = async (paths) => {
    let moved = 0;
    const problems = [];
    for (const path of paths) {
      try {
        await api(`/api/entry?path=${encodeURIComponent(path)}`, { method: "DELETE" });
        moved += 1;
      } catch (err) {
        problems.push(`${path.split("/").pop()}: ${err.message}`);
      }
    }
    toast(problems.length ? `Moved ${moved} to the Trash; ${problems.length} could not be moved (${problems[0]})` : `Moved ${moved} to the Trash`, problems.length > 0);
    load(state.path).catch(() => {});
  };
  const show = async (name) => {
    tab = name;
    action = null;
    act.hidden = true;
    for (const button of dialog.querySelectorAll("[data-tab]")) button.setAttribute("aria-selected", String(button.dataset.tab === name));
    body.innerHTML = `<p class="muted">Looking…</p>`;
    try {
      if (name === "large") {
        const { files } = await api(`/api/cleanup/large?path=${encodeURIComponent(folder)}&limit=100`);
        if (tab !== name) return;
        body.innerHTML = files.length
          ? `<p class="muted">The ${files.length} largest files here and in the folders inside it. Tick the ones to move to the Trash.</p>${checklist(files, (file) => `<span class="tidy-name">${esc(inside(file.path))}</span><span class="muted">${formatSize(file.size, false)} · ${formatDate(file.modified)}</span>`, false)}`
          : `<p class="muted">No files here.</p>`;
        action = { label: (count) => `Move ${count} to the Trash`, run: async () => { await trash(ticked()); show("large"); } };
      } else if (name === "empty") {
        const { folders } = await api(`/api/cleanup/empty?path=${encodeURIComponent(folder)}`);
        if (tab !== name) return;
        body.innerHTML = folders.length
          ? `<p class="muted">Folders with no files in them (or only files systems leave, such as .DS_Store).</p>${checklist(folders.map((path) => ({ path })), (item) => `<span class="tidy-name">📁 ${esc(inside(item.path))}</span>`, true)}`
          : `<p class="muted">No empty folders here.</p>`;
        action = { label: (count) => `Move ${count} to the Trash`, run: async () => { await trash(ticked()); show("empty"); } };
      } else if (name === "dates") {
        const { fixes } = await api(`/api/cleanup/dates?path=${encodeURIComponent(folder)}`);
        if (tab !== name) return;
        body.innerHTML = fixes.length
          ? `<p class="muted">Photos and videos with no date taken inside, whose name says another day than the file's date (often the day they were copied). The Gallery already shows them on the day in their names; fixing gives the files that date too, for other apps and computers.</p>${checklist(fixes, (fix) => `<span class="tidy-name">${esc(inside(fix.path))}</span><span class="muted">${calendarText(fix.now)} → <strong>${calendarText(fix.fromName)}</strong></span>`, true)}`
          : `<p class="muted">No photo dates to fix here.</p>`;
        action = { label: (count) => `Fix ${count} date${count === 1 ? "" : "s"}`, run: async () => {
          const result = await api("/api/cleanup/dates", { method: "POST", json: { paths: ticked() } });
          toast(result.failed.length ? `Fixed ${result.fixed}; ${result.failed.length} could not be (${result.failed[0].why})` : `Fixed ${result.fixed} date${result.fixed === 1 ? "" : "s"}`, result.failed.length > 0);
          show("dates");
        } };
      } else {
        body.innerHTML = `<p class="muted">What is only here, only in the other folder, or different in both (by name and size; reading the contents finds every difference but takes longer).</p>
          <div class="tidy-compare">
            <button type="button" data-tidy="pick">Choose the other folder…</button>
            <label class="sort-check"><input type="checkbox" data-tidy="contents"> Compare the contents too</label>
          </div>
          <div data-tidy="result"></div>`;
        body.querySelector('[data-tidy="pick"]').addEventListener("click", async () => {
          const other = await pickFolder({ title: "Compare with", ok: "Compare" });
          if (other === null || other === undefined) return;
          const result = body.querySelector('[data-tidy="result"]');
          result.innerHTML = `<p class="muted">Comparing “${esc(shown)}” with “${esc(other || "Library")}”…</p>`;
          try {
            const contents = body.querySelector('[data-tidy="contents"]').checked;
            const found = await api(`/api/cleanup/compare?first=${encodeURIComponent(folder)}&second=${encodeURIComponent(other)}&contents=${contents}`);
            const list = (title, items) => `<details class="exif-section"${items.length && items.length < 50 ? " open" : ""}><summary>${esc(title)} (${items.length})</summary><ul class="tidy-list tidy-plain">${items.slice(0, 500).map((path) => `<li>${esc(path)}</li>`).join("")}${items.length > 500 ? `<li class="muted">and ${items.length - 500} more</li>` : ""}</ul></details>`;
            result.innerHTML = `<p><strong>${found.same}</strong> the same in both${found.truncated ? " (only the first 100000 files were compared)" : ""}.</p>`
              + list(`Only in “${shown}”`, found.onlyInFirst) + list(`Only in “${other.split("/").pop() || "Library"}”`, found.onlyInSecond) + list("Different", found.different);
          } catch (err) {
            result.innerHTML = `<p class="sort-problem">${esc(err.message)}</p>`;
          }
        });
      }
      if (action) updateAct(action.label);
    } catch (err) {
      if (tab === name) body.innerHTML = `<p class="sort-problem">${esc(err.message)}</p>`;
    }
  };
  dialog.querySelector(".tidy-tabs").addEventListener("click", (event) => {
    const button = event.target.closest("[data-tab]");
    if (button) show(button.dataset.tab);
  });
  body.addEventListener("change", () => { if (action) updateAct(action.label); });
  act.addEventListener("click", async () => {
    if (!action) return;
    act.disabled = true;
    try {
      await action.run();
    } catch (err) {
      toast(err.message, true);
    } finally {
      act.disabled = false;
    }
  });
  dialog.addEventListener("close", () => dialog.remove());
  dialog.showModal();
  show("large");
}

// ---- Photos that look alike: bursts, resized or re-saved copies ----

function openNearDuplicates(folder) {
  const shown = folder ? folder.split("/").pop() : (state.me?.rootName || "Library");
  const write = state.me && !state.me.readonly;
  const dialog = document.createElement("dialog");
  dialog.className = "near-dialog";
  dialog.innerHTML = `<form method="dialog">
    <h3>Photos that look alike in “${esc(shown)}”</h3>
    <p class="muted">Burst shots, resized or re-saved copies, small edits. In each group the largest is kept; the others are ticked to go to the Trash, where they can be restored.</p>
    <label class="near-strength">How alike
      <select data-near="strength"><option value="strict">Almost the same</option><option value="normal" selected>Alike</option><option value="loose">Similar</option></select>
    </label>
    <p class="muted" data-near="status" aria-live="polite">Comparing… the first time, each photo is looked at once.</p>
    <div class="near-groups" data-near="groups"></div>
    <div class="dialog-actions">
      <span class="spacer"></span>
      <button value="cancel" type="submit">Close</button>
      ${write ? `<button type="button" class="primary danger" data-near="trash" hidden>Move to the Trash</button>` : ""}
    </div>
  </form>`;
  document.body.append(dialog);
  const field = (name) => dialog.querySelector(`[data-near="${name}"]`);
  let controller = null;
  const count = () => {
    const ticked = dialog.querySelectorAll(".near-photo input:checked").length;
    if (field("trash")) {
      field("trash").hidden = !ticked;
      field("trash").textContent = `Move ${ticked} to the Trash`;
    }
  };
  const look = async () => {
    controller?.abort();
    controller = new AbortController();
    field("groups").replaceChildren();
    field("status").textContent = "Comparing… the first time, each photo is looked at once.";
    count();
    try {
      const report = await api(`/api/near-duplicates?path=${encodeURIComponent(folder)}&strength=${field("strength").value}`, { signal: controller.signal });
      const extra = report.groups.reduce((sum, group) => sum + group.length - 1, 0);
      field("status").textContent = report.groups.length
        ? `${report.groups.length} group${report.groups.length === 1 ? "" : "s"} of photos that look alike, ${extra} that could go (${report.compared} photos compared${report.truncated ? ", only the first 40000" : ""}).`
        : `No photos that look alike (${report.compared} compared).`;
      field("groups").innerHTML = report.groups.map((group, groupIndex) => `<div class="near-group">${group.map((photo, index) => `
        <label class="near-photo${index === 0 ? " is-best" : ""}" title="${esc(photo.path)}">
          <img src="/api/thumb?path=${encodeURIComponent(photo.path)}" alt="" loading="lazy">
          <span class="near-name">${esc(photo.path.split("/").pop())}</span>
          <span class="muted near-meta">${photo.width ? `${photo.width}×${photo.height} · ` : ""}${formatSize(photo.size, false)}${index === 0 ? " · kept" : ""}</span>
          ${write ? `<input type="checkbox" data-path="${esc(photo.path)}" data-group="${groupIndex}"${index === 0 ? "" : " checked"} aria-label="Move ${esc(photo.path.split("/").pop())} to the Trash">` : ""}
        </label>`).join("")}</div>`).join("");
      count();
    } catch (err) {
      if (!isCancelError(err) && err.name !== "AbortError") field("status").textContent = err.message;
    }
  };
  field("groups").addEventListener("change", (event) => {
    const box = event.target.closest("input[data-group]");
    if (!box) return;
    // A group always keeps one photo.
    const group = [...dialog.querySelectorAll(`input[data-group="${box.dataset.group}"]`)];
    if (group.every((other) => other.checked)) {
      box.checked = false;
      toast("Keep at least one photo of each group", true);
    }
    count();
  });
  field("strength").addEventListener("change", look);
  field("trash")?.addEventListener("click", async () => {
    const paths = [...dialog.querySelectorAll(".near-photo input:checked")].map((box) => box.dataset.path);
    field("trash").disabled = true;
    let moved = 0;
    const problems = [];
    for (const path of paths) {
      try {
        await api(`/api/entry?path=${encodeURIComponent(path)}`, { method: "DELETE" });
        moved += 1;
      } catch (err) {
        problems.push(`${path.split("/").pop()}: ${err.message}`);
      }
    }
    field("trash").disabled = false;
    toast(problems.length ? `Moved ${moved} to the Trash; ${problems.length} could not be moved (${problems[0]})` : `Moved ${moved} photo${moved === 1 ? "" : "s"} to the Trash`, problems.length > 0);
    await look();
    load(state.path).catch(() => {});
  });
  dialog.addEventListener("close", () => {
    controller?.abort();
    dialog.remove();
  });
  dialog.showModal();
  look();
}

// ---- Rename by pattern: many files at once ----

const RENAME_PATTERNS = [
  ["", "Keep the names (only find and replace, or case)"],
  ["{YYYY}-{MM}-{DD} {hh}.{mm}.{ss}", "Date and time (2024-03-09 14.32.00)"],
  ["{YYYY}-{MM}-{DD} {name}", "Date, then the name"],
  ["{name} {n:3}", "The name and a number (photo 001)"],
  ["{folder} {n:3}", "The folder's name and a number (Rome 001)"],
  ["custom", "My own pattern…"],
];

/// Shows a finished change in the jobs panel, with Undo (moves put back) and Dismiss.
function showUndoableJob(title, done, detail) {
  const id = `undoable-${Date.now()}`;
  upsertJob(id, {
    title,
    detail: done.failed.length ? `${done.failed.length} could not be done` : detail,
    percent: 100,
    problem: done.failed.length > 0,
    lines: done.failed.slice(0, 8).map((item) => `${item.path}: ${item.why}`),
    actions: [
      { label: "Undo", run: async () => {
        try {
          const back = await api("/api/sort-folder/undo", { method: "POST", json: { moves: done.made } });
          removeJob(id);
          toast(back.failed.length ? `Put ${back.back} back; ${back.failed.length} could not be` : `Put ${back.back} back as ${back.back === 1 ? "it was" : "they were"}`, back.failed.length > 0);
          await load(state.path);
        } catch (err) {
          toast(err.message, true);
        }
      } },
      { label: "Dismiss", run: () => removeJob(id) },
    ],
  });
  openJobsPanel();
}

function openRenameDialog(paths) {
  const dialog = document.createElement("dialog");
  dialog.className = "sort-dialog";
  dialog.innerHTML = `<form method="dialog">
    <h3>Rename ${paths.length === 1 ? `“${esc(paths[0].split("/").pop())}”` : `${paths.length} files`}</h3>
    <p class="muted">The extensions stay. Names that would clash get a number. You can undo it afterwards.</p>
    <label>New names
      <select data-rename="preset">${RENAME_PATTERNS.map(([value, label]) => `<option value="${esc(value)}">${esc(label)}</option>`).join("")}</select>
    </label>
    <label data-rename="pattern-row">Pattern
      <input type="text" data-rename="pattern" spellcheck="false" autocomplete="off">
      <span class="muted sort-help">{name} the name now, {n} a number ({n:3} with three digits), {YYYY} {MM} {DD} {hh} {mm} {ss} the date and time, {folder} the folder's name.</span>
    </label>
    <div class="rename-row">
      <label>Find <input type="text" data-rename="find" spellcheck="false" autocomplete="off"></label>
      <label>Replace with <input type="text" data-rename="replace" spellcheck="false" autocomplete="off"></label>
    </div>
    <div class="rename-row">
      <label>Letters
        <select data-rename="case"><option value="">As they are</option><option value="lower">lower case</option><option value="upper">UPPER CASE</option><option value="title">Title Case</option></select>
      </label>
      <label data-rename="start-row">First number <input type="number" data-rename="start" value="1" min="0"></label>
    </div>
    <label data-rename="date-row">Date
      <select data-rename="date">
        <option value="taken">Date taken for photos and videos, otherwise last changed</option>
        <option value="name">From the file name (IMG-20260928-WA0006), otherwise date taken</option>
        <option value="modified">Last changed</option>
        <option value="created">Created</option>
      </select>
    </label>
    <div class="sort-preview" data-rename="preview" aria-live="polite"><p class="muted">Looking…</p></div>
    <div class="dialog-actions">
      <span class="spacer"></span>
      <button value="cancel" type="submit">Cancel</button>
      <button type="button" class="primary" data-rename="apply" disabled>Rename</button>
    </div>
  </form>`;
  document.body.append(dialog);
  const field = (name) => dialog.querySelector(`[data-rename="${name}"]`);
  let asked = 0;
  const rules = () => ({ paths, pattern: field("pattern").value, find: field("find").value, replace: field("replace").value, case: field("case").value, start: Number(field("start").value) || 0, date: field("date").value });
  const preview = async () => {
    const mine = ++asked;
    const wanted = rules();
    field("date-row").hidden = !/\{(YYYY|MM|DD|hh|mm|ss)\}/.test(wanted.pattern);
    field("start-row").hidden = !/\{n(:\d+)?\}/.test(wanted.pattern);
    field("apply").disabled = true;
    try {
      const plan = await api("/api/rename-many", { method: "POST", json: wanted });
      if (mine !== asked) return;
      field("preview").innerHTML = plan.total
        ? `<p><strong>${plan.total} file${plan.total === 1 ? "" : "s"}</strong> get${plan.total === 1 ? "s" : ""} a new name${plan.unchanged ? `; ${plan.unchanged} stay${plan.unchanged === 1 ? "s" : ""} as ${plan.unchanged === 1 ? "it is" : "they are"}` : ""}.</p>
          <ul class="sort-folders rename-list">${plan.renames.slice(0, 60).map((item) => `<li><span>${esc(item.from.split("/").pop())}</span><span>→ ${esc(item.to.split("/").pop())}</span></li>`).join("")}${plan.total > 60 ? `<li class="muted">and ${plan.total - 60} more</li>` : ""}</ul>`
        : `<p class="muted">Every name stays as it is.</p>`;
      field("apply").textContent = plan.total ? `Rename ${plan.total}` : "Rename";
      field("apply").disabled = !plan.total;
    } catch (err) {
      if (mine !== asked) return;
      field("apply").textContent = "Rename";
      field("preview").innerHTML = `<p class="sort-problem">${esc(err.message)}</p>`;
    }
  };
  let timer = null;
  const later = () => { clearTimeout(timer); timer = setTimeout(preview, 250); };
  field("preset").addEventListener("change", () => {
    const value = field("preset").value;
    if (value !== "custom") field("pattern").value = value;
    field("pattern-row").hidden = value !== "custom" && value === "";
    if (value === "custom") field("pattern").focus();
    preview();
  });
  field("pattern-row").hidden = true;
  for (const name of ["pattern", "find", "replace", "start"]) field(name).addEventListener("input", later);
  for (const name of ["case", "date"]) field(name).addEventListener("change", preview);
  field("apply").addEventListener("click", async () => {
    field("apply").disabled = true;
    field("apply").textContent = "Renaming…";
    try {
      const done = await api("/api/rename-many", { method: "POST", json: { ...rules(), apply: true } });
      dialog.close();
      showUndoableJob(`Renamed ${done.made.length} file${done.made.length === 1 ? "" : "s"}`, done, "");
      await load(state.path);
    } catch (err) {
      toast(err.message, true);
      field("apply").disabled = false;
      field("apply").textContent = "Rename";
    }
  });
  dialog.addEventListener("close", () => dialog.remove());
  dialog.showModal();
  preview();
}

// ---- Dates set by hand for photos and videos (kept by OwnNAS; the files are not changed) ----

/// A photo's date as it shows, for a date-and-time field ("2021-02-01T13:45:02"). Camera, file
/// name, and hand-set dates are wall clocks kept as UTC; the others are real moments.
function photoDateValue(item) {
  if (!item || item.takenAt === null || item.takenAt === undefined) return "";
  const ms = item.takenAt * 1000;
  const wall = ["exif", "name", "manual"].includes(item.dateSource);
  return new Date(wall ? ms : ms - new Date(ms).getTimezoneOffset() * 60_000).toISOString().slice(0, 19);
}

const DATE_SHIFT_UNITS = [["60", "minutes"], ["3600", "hours"], ["86400", "days"], ["604800", "weeks"]];

/// Sets the date of photos and videos, moves them by an amount, or gives them back their own.
/// `items` (from the Gallery) give the date to start from; `changed(items)` is told the new dates,
/// and again after an undo. Resolves true when something changed.
function openPhotoDateDialog(paths, { items = [], changed = () => {} } = {}) {
  if (!paths.length) return Promise.resolve(false);
  const one = paths.length === 1;
  const what = one ? `“${paths[0].split("/").pop()}”` : `${paths.length} photos and videos`;
  const start = photoDateValue(items.find((item) => item.path === paths[0]) || items[0]);
  const dialog = document.createElement("dialog");
  dialog.className = "sort-dialog photo-date-dialog";
  dialog.innerHTML = `<form method="dialog">
    <h3>Set the date of ${esc(what)}</h3>
    <p class="muted">OwnNAS keeps the new date and shows ${one ? "it" : "them"} on that day in Photos, Places, and Memories. The ${one ? "file is" : "files are"} not changed, and you can undo it.</p>
    <label class="sort-check"><input type="radio" name="photo-date-mode" value="at" checked> ${one ? "This date and time" : "All on this date and time"}</label>
    <div class="photo-date-row" data-date="at-row">
      <input type="datetime-local" step="1" data-date="at" value="${esc(start)}" max="${esc(new Date(Date.now() + 86_400_000).toISOString().slice(0, 16))}" aria-label="Date and time">
    </div>
    <label class="sort-check"><input type="radio" name="photo-date-mode" value="shift"> ${one ? "Move it" : "Move each"} by an amount, for a camera whose clock was wrong</label>
    <div class="photo-date-row" data-date="shift-row">
      <input type="number" min="1" step="1" value="1" data-date="amount" aria-label="How much">
      <select data-date="unit" aria-label="Unit">${DATE_SHIFT_UNITS.map(([value, label]) => `<option value="${value}"${value === "3600" ? " selected" : ""}>${label}</option>`).join("")}</select>
      <select data-date="direction" aria-label="Later or earlier"><option value="1">later</option><option value="-1">earlier</option></select>
    </div>
    <label class="sort-check"><input type="radio" name="photo-date-mode" value="automatic"> Back to ${one ? "its" : "their"} own date (from the camera, the file name, or the file)</label>
    <p class="sort-problem" data-date="problem" hidden></p>
    <div class="dialog-actions">
      <span class="spacer"></span>
      <button value="cancel" type="submit">Cancel</button>
      <button type="button" class="primary" data-date="apply">Set date</button>
    </div>
  </form>`;
  document.body.append(dialog);
  const field = (name) => dialog.querySelector(`[data-date="${name}"]`);
  const mode = () => dialog.querySelector('input[name="photo-date-mode"]:checked').value;
  const request = () => {
    if (mode() === "at") return field("at").value ? { at: field("at").value } : null;
    if (mode() === "shift") {
      const amount = Math.round(Number(field("amount").value));
      return amount > 0 ? { shift: amount * Number(field("unit").value) * Number(field("direction").value) } : null;
    }
    return { automatic: true };
  };
  const paint = () => {
    for (const row of ["at", "shift"]) dialog.querySelector(`[data-date="${row}-row"]`).classList.toggle("is-off", mode() !== row);
    field("apply").disabled = !request();
    field("apply").textContent = mode() === "automatic" ? "Use own date" : mode() === "shift" ? "Move" : "Set date";
  };
  dialog.addEventListener("input", paint);
  dialog.addEventListener("change", paint);
  // Typing in a row chooses it.
  for (const [name, value] of [["at", "at"], ["amount", "shift"], ["unit", "shift"], ["direction", "shift"]]) {
    field(name).addEventListener("focus", () => { dialog.querySelector(`input[name="photo-date-mode"][value="${value}"]`).checked = true; paint(); });
  }
  return new Promise((resolve) => {
    let done = false;
    field("apply").addEventListener("click", async () => {
      const wanted = request();
      if (!wanted) return;
      field("apply").disabled = true;
      field("problem").hidden = true;
      try {
        const answer = await api("/api/gallery/dates", { method: "POST", json: { paths, ...wanted } });
        done = true;
        dialog.close();
        changed(answer.items || []);
        offerPhotoDateUndo(answer, changed);
      } catch (err) {
        field("problem").textContent = err.message;
        field("problem").hidden = false;
        paint();
      }
    });
    dialog.addEventListener("close", () => { dialog.remove(); resolve(done); });
    paint();
    dialog.showModal();
    if (!start) field("at").focus();
  });
}

/// Says the dates changed, with Undo (each photo back to the date it had) until dismissed.
function offerPhotoDateUndo(answer, changed) {
  const id = `photo-dates-${Date.now()}`;
  const count = answer.changed;
  upsertJob(id, {
    title: `Changed the date of ${count} photo${count === 1 ? "" : "s"}`,
    detail: "The files are not changed",
    percent: 100,
    actions: [
      { label: "Undo", run: async () => {
        try {
          const back = await api("/api/gallery/dates", { method: "POST", json: answer.undo });
          removeJob(id);
          toast(`Put back the date of ${back.changed} photo${back.changed === 1 ? "" : "s"}`);
          changed(back.items || []);
        } catch (err) {
          toast(err.message, true);
        }
      } },
      { label: "Dismiss", run: () => removeJob(id) },
    ],
  });
  openJobsPanel();
}

// ---- Notes in the Markdown editor: [[links]], their completion, and pasted pictures ----

/// The notes by name, for [[links]]; asked again after a minute, or after a note is made.
let noteNames = { at: 0, notes: [] };
async function notesByName() {
  if (Date.now() - noteNames.at > 60_000) {
    const data = await api("/api/notes");
    noteNames = { at: Date.now(), notes: data.notes || [] };
  }
  return noteNames.notes;
}

const noteStem = (path) => path.split("/").pop().replace(/\.(md|markdown)$/i, "");

function findNoteNamed(notes, name) {
  const wanted = name.trim().toLowerCase();
  return notes.find((note) => note.title.toLowerCase() === wanted) || notes.find((note) => noteStem(note.path).toLowerCase() === wanted);
}

/// Opens the note or wiki page a [[link]] names, or offers to make the note when there is
/// neither. On a page of the wiki, the wiki's pages come first.
async function openWikiLink(name) {
  const page = await wikiPageNamed(name, state.current?.path);
  const showPage = () => { if (closePreview()) location.hash = wikiModule.hashOf(page.topic); };
  if (page) wikiModule = wikiModule || await import("/assets/wiki.js");
  if (page?.inside) return showPage();
  let note = findNoteNamed(await notesByName(), name);
  if (!note && page) return showPage();
  if (!note) {
    noteNames.at = 0;
    note = findNoteNamed(await notesByName(), name);
  }
  let path = note?.path;
  if (!path) {
    if (!(state.me && !state.me.readonly)) {
      toast(`There is no note called “${name}”`, true);
      return;
    }
    if (!(await askConfirm(`There is no note called “${name}” yet. Make it?`, "Make it"))) return;
    path = (await api("/api/notes", { method: "POST", json: { text: `# ${name}\n\n` } })).path;
    noteNames.at = 0;
  }
  await openEntry({ path, name: path.split("/").pop(), dir: false, size: 0, modified: 0, kind: "text" });
}

$("preview-body").addEventListener("click", (event) => {
  const link = event.target.closest("[data-wiki]");
  if (!link) return;
  event.preventDefault();
  openWikiLink(link.dataset.wiki).catch((err) => toast(err.message, true));
});

let linkMenu = null;

function closeLinkMenu() {
  linkMenu?.node.remove();
  linkMenu = null;
}

/// Where the caret is in a textarea, on the page: a copy of its text up to the caret, laid out
/// the same way, measured.
function caretPoint(area) {
  const mirror = document.createElement("div");
  const style = getComputedStyle(area);
  for (const name of ["boxSizing", "width", "paddingTop", "paddingRight", "paddingBottom", "paddingLeft", "borderTopWidth", "borderLeftWidth", "fontFamily", "fontSize", "fontWeight", "lineHeight", "letterSpacing", "tabSize", "wordSpacing"]) {
    mirror.style[name] = style[name];
  }
  mirror.style.position = "absolute";
  mirror.style.visibility = "hidden";
  mirror.style.whiteSpace = "pre-wrap";
  mirror.style.overflowWrap = "break-word";
  mirror.textContent = area.value.slice(0, area.selectionStart);
  const mark = document.createElement("span");
  mark.textContent = "\u200b";
  mirror.append(mark);
  document.body.append(mirror);
  const box = area.getBoundingClientRect();
  const point = { x: box.left + mark.offsetLeft - area.scrollLeft, y: box.top + mark.offsetTop - area.scrollTop + (parseFloat(style.lineHeight) || parseFloat(style.fontSize) * 1.3 || 18) };
  mirror.remove();
  return point;
}

/// Suggests notes while a [[link]] is being typed.
async function updateLinkMenu(area) {
  if (state.editor?.format !== "markdown") return closeLinkMenu();
  const before = area.value.slice(0, area.selectionStart);
  const typing = before.match(/\[\[([^\]\n|#]*)$/);
  if (!typing) return closeLinkMenu();
  const query = typing[1].toLowerCase();
  const own = state.current?.path;
  const matches = (await notesByName()).filter((note) => note.path !== own && note.title.toLowerCase().includes(query)).slice(0, 8);
  if (!matches.length) return closeLinkMenu();
  closeLinkMenu();
  const node = document.createElement("ul");
  node.className = "link-menu";
  node.setAttribute("role", "listbox");
  matches.forEach((note, index) => {
    const item = document.createElement("li");
    item.setAttribute("role", "option");
    item.textContent = note.title;
    item.addEventListener("mousedown", (event) => {
      event.preventDefault();
      pickLink(area, index);
    });
    node.append(item);
  });
  document.body.append(node);
  const point = caretPoint(area);
  node.style.left = `${Math.min(point.x, window.innerWidth - 260)}px`;
  node.style.top = `${Math.min(point.y + 4, window.innerHeight - 40)}px`;
  linkMenu = { node, matches, index: 0, start: area.selectionStart - typing[1].length };
  paintLinkMenu();
}

function paintLinkMenu() {
  [...linkMenu.node.children].forEach((item, index) => item.setAttribute("aria-selected", String(index === linkMenu.index)));
}

function pickLink(area, index) {
  const note = linkMenu.matches[index];
  const { start } = linkMenu;
  closeLinkMenu();
  const after = area.value.slice(area.selectionStart);
  const closing = after.startsWith("]]") ? "" : "]]";
  area.setRangeText(`${note.title}${closing}`, start, area.selectionStart, "end");
  if (!closing) area.setSelectionRange(area.selectionStart + 2, area.selectionStart + 2);
  area.dispatchEvent(new Event("input", { bubbles: true }));
}

$("preview-body").addEventListener("keydown", (event) => {
  if (!linkMenu || !event.target.closest("[data-editor-input]")) return;
  const area = event.target.closest("[data-editor-input]");
  if (event.key === "ArrowDown" || event.key === "ArrowUp") {
    event.preventDefault();
    const step = event.key === "ArrowDown" ? 1 : -1;
    linkMenu.index = (linkMenu.index + step + linkMenu.matches.length) % linkMenu.matches.length;
    paintLinkMenu();
  } else if (event.key === "Enter" || event.key === "Tab") {
    event.preventDefault();
    pickLink(area, linkMenu.index);
  } else if (event.key === "Escape") {
    event.preventDefault();
    event.stopPropagation();
    closeLinkMenu();
  }
}, true);
$("preview-body").addEventListener("focusout", () => setTimeout(closeLinkMenu, 150));

/// Pictures pasted or dropped into a Markdown file are saved in `attachments/` next to it and
/// linked where the caret is.
async function attachPictures(area, pictures) {
  const folder = parentPath(state.current.path);
  try {
    await api("/api/mkdir", { method: "POST", json: { path: folder, name: "attachments" } });
  } catch { /* there already */ }
  const destination = folder ? `${folder}/attachments` : "attachments";
  const stamp = new Date().toISOString().slice(0, 19).replace("T", " ").replace(/:/g, ".");
  const links = [];
  for (const [index, picture] of pictures.entries()) {
    const extension = (picture.type.split("/")[1] || "png").replace("jpeg", "jpg").replace(/[^a-z0-9]/gi, "");
    const name = picture.name && picture.name !== "image.png" ? picture.name : `Pasted ${stamp}${pictures.length > 1 ? ` ${index + 1}` : ""}.${extension}`;
    const body = new FormData();
    body.append("file", picture, name);
    const response = await fetch(`/api/upload?${new URLSearchParams({ path: destination, conflict: "keep" })}`, { method: "POST", headers: { "X-OwnNAS": "1" }, body });
    const answer = await response.json().catch(() => ({}));
    if (!response.ok) throw new Error(answer.error || "Could not save the picture");
    const saved = (answer.paths && answer.paths[0]) || `${destination}/${name}`;
    links.push(`![](attachments/${encodeURI(saved.split("/").pop())})`);
  }
  area.setRangeText(links.join("\n"), area.selectionStart, area.selectionEnd, "end");
  area.dispatchEvent(new Event("input", { bubbles: true }));
  toast(pictures.length === 1 ? "Picture saved in attachments" : `${pictures.length} pictures saved in attachments`);
}

for (const kind of ["paste", "drop"]) {
  $("preview-body").addEventListener(kind, (event) => {
    const area = event.target.closest("[data-editor-input]");
    if (!area || state.editor?.format !== "markdown" || !state.current) return;
    const source = kind === "paste" ? event.clipboardData : event.dataTransfer;
    const pictures = [...(source?.files || [])].filter((file) => file.type.startsWith("image/"));
    if (!pictures.length) return;
    event.preventDefault();
    event.stopPropagation();
    attachPictures(area, pictures).catch((err) => toast(err.message, true));
  });
}

$("notes-ack").addEventListener("click", async () => {
  if (!state.current) return;
  try {
    const data = await api("/api/annotations", { method: "POST", json: { path: state.current.path } });
    if (!state.current) return;
    renderAnnotations(data);
  } catch (err) {
    toast(err.message, true);
  }
});

$("notes-toggle").addEventListener("click", () => {
  const expanded = $("preview-notes").dataset.expanded === "true";
  setNotesExpanded(!expanded);
});

$("tag-form").addEventListener("submit", async (event) => {
  event.preventDefault();
  if (!state.current) return;
  const tag = $("tag-input").value.trim();
  if (!tag) return;
  try {
    await api("/api/tags", { method: "POST", json: { path: state.current.path, tag } });
    $("tag-input").value = "";
    await loadAnnotations(state.current.path);
  } catch (err) {
    toast(err.message, true);
  }
});

$("comment-form").addEventListener("submit", async (event) => {
  event.preventDefault();
  if (!state.current) return;
  const body = $("comment-input").value.trim();
  if (!body) return;
  try {
    await api("/api/comments", { method: "POST", json: { path: state.current.path, body } });
    $("comment-input").value = "";
    await loadAnnotations(state.current.path);
  } catch (err) {
    toast(err.message, true);
  }
});

$("preview-tags").addEventListener("click", async (event) => {
  const searchTag = event.target.closest("[data-search-tag]");
  if (searchTag) {
    openTagSearch(searchTag.dataset.searchTag);
    return;
  }
  const button = event.target.closest("[data-remove-tag]");
  if (!button || !state.current) return;
  try {
    await api(`/api/tags?path=${encodeURIComponent(state.current.path)}&tag=${encodeURIComponent(button.dataset.removeTag)}`, { method: "DELETE" });
    await loadAnnotations(state.current.path);
  } catch (err) {
    toast(err.message, true);
  }
});

$("preview-comments").addEventListener("click", async (event) => {
  const button = event.target.closest("[data-remove-comment]");
  if (!button || !state.current) return;
  try {
    await api(`/api/comments?id=${encodeURIComponent(button.dataset.removeComment)}`, { method: "DELETE" });
    await loadAnnotations(state.current.path);
  } catch (err) {
    toast(err.message, true);
  }
});
$("preview-rename").addEventListener("click", () => {
  if (state.current) renameEntry(state.current).catch((err) => toast(err.message, true));
});
$("preview-delete").addEventListener("click", () => {
  if (state.current) deleteEntry(state.current).catch((err) => toast(err.message, true));
});

$("search").addEventListener("input", (event) => {
  state.filter = event.target.value;
  if (!state.filter.trim()) clearDeepSearch();
  renderFiles();
});
$("search").addEventListener("keydown", (event) => {
  if (event.key === "Enter") {
    event.preventDefault();
    const matches = displayedEntries();
    if (state.filter.trim() && matches.length === 1) {
      openEntry(matches[0]).catch((err) => toast(err.message, true));
      return;
    }
    runDeepSearch().catch((err) => toast(err.message, true));
  }
  if (event.key === "Escape" && state.filter) {
    event.preventDefault();
    event.stopPropagation();
    state.filter = "";
    $("search").value = "";
    clearDeepSearch();
    renderFiles();
  }
});
$("search-go").addEventListener("click", () => {
  runDeepSearch().catch((err) => toast(err.message, true));
});
$("search-panel-close").addEventListener("click", () => {
  resetSearch();
  renderFiles();
});

$("group-by").addEventListener("change", (event) => {
  state.groupBy = normalizeGroup(event.target.value);
  state.collapsedGroups.clear();
  localStorage.setItem("ownnas-group", state.groupBy);
  renderFiles();
});

$("files").addEventListener("pointerdown", (event) => {
  const handle = event.target.closest("[data-detail-resize]");
  if (!handle || event.button !== 0) return;
  event.preventDefault();
  event.stopPropagation();
  const column = Number(handle.dataset.detailResize);
  const start = event.clientX;
  const initial = state.detailWidths[column];
  handle.focus({ preventScroll: true });
  handle.setPointerCapture(event.pointerId);
  const move = (ev) => {
    state.detailWidths[column] = Math.max(column === 0 ? 180 : 72, Math.min(800, initial + ev.clientX - start));
    handle.setAttribute("aria-valuenow", state.detailWidths[column]);
    applyDetailWidths();
  };
  const finish = () => {
    localStorage.setItem("ownnas-detail-widths", JSON.stringify(state.detailWidths));
    handle.removeEventListener("pointermove", move);
    handle.removeEventListener("pointerup", finish);
    handle.removeEventListener("pointercancel", finish);
  };
  handle.addEventListener("pointermove", move);
  handle.addEventListener("pointerup", finish);
  handle.addEventListener("pointercancel", finish);
});
$("files").addEventListener("keydown", (event) => {
  const handle = event.target.closest("[data-detail-resize]");
  if (!handle || !["ArrowLeft", "ArrowRight"].includes(event.key)) return;
  event.preventDefault();
  event.stopPropagation();
  const column = Number(handle.dataset.detailResize);
  state.detailWidths[column] = Math.max(column === 0 ? 180 : 72, Math.min(800, state.detailWidths[column] + (event.key === "ArrowRight" ? 16 : -16)));
  handle.setAttribute("aria-valuenow", state.detailWidths[column]);
  applyDetailWidths();
  localStorage.setItem("ownnas-detail-widths", JSON.stringify(state.detailWidths));
});

$("sort").addEventListener("change", (event) => {
  state.sort = event.target.value;
  localStorage.setItem("ownnas-sort", state.sort);
  syncControls();
  renderFiles();
});

$("sort-dir").addEventListener("click", () => {
  state.direction = state.direction === "asc" ? "desc" : "asc";
  localStorage.setItem("ownnas-dir", state.direction);
  syncControls();
  renderFiles();
});

$("view-icons").addEventListener("click", () => setView("icons"));
$("view-masonry").addEventListener("click", () => setView("masonry"));
$("undo-btn").addEventListener("click", undoFileOperation);
$("view-columns").addEventListener("click", () => setView("columns"));
$("files").addEventListener("click", event => {
  const item = event.target.closest("[data-column-entry]");
  if (!item) return;
  const entry = columnEntries.get(item.dataset.columnEntry);
  if (entry?.dir) go(entry.path).catch(err => toast(err.message, true));
  else if (entry) { selectOnly(entry.path); openEntry(entry).catch(err => toast(err.message, true)); }
});
$("view-list").addEventListener("click", () => setView("list"));

$("tile-size").addEventListener("input", (event) => {
  state.tileSize = normalizeTileSize(event.target.value);
  syncTileSize();
});
$("tile-size").addEventListener("change", () => {
  localStorage.setItem("ownnas-tile-size", String(state.tileSize));
});

function setView(view) {
  state.view = normalizeView(view);
  localStorage.setItem("ownnas-view", state.view);
  syncControls();
  renderFiles();
}

$("hidden-toggle").addEventListener("change", (event) => {
  state.hidden = event.target.checked;
  localStorage.setItem("ownnas-hidden", state.hidden ? "1" : "0");
  load(state.path).catch((err) => toast(err.message, true));
});

$("mkdir-btn").addEventListener("click", () => {
  createFolder().catch((err) => toast(err.message, true));
});

$("newfile-btn").addEventListener("click", () => {
  createFile().catch((err) => toast(err.message, true));
});

$("upload-btn").addEventListener("click", () => $("upload-input").click());
$("uploads-list").addEventListener("click", (event) => {
  const check = event.target.closest("[data-upload-check]");
  if (check) checkAndShow(check.dataset.uploadCheck);
  const retry = event.target.closest("[data-upload-retry]");
  if (retry) {
    const batch = readUploadLog().find((other) => other.id === retry.dataset.uploadRetry);
    if (batch) retryUploads(batch.id, batch.destination);
  }
});
$("uploads-clear").addEventListener("click", () => {
  writeUploadLog([]);
  renderUploadLog();
});
$("folder-btn").addEventListener("click", () => $("folder-input").click());

async function onPicked(input) {
  try {
    const result = await uploadFiles(input.files);
    toast(uploadSummary(result));
  } catch (err) {
    toast(err.cancel ? "Upload cancelled" : err.message, !err.cancel);
  }
  input.value = "";
  if (state.me) {
    invalidateFolderSizes();
    load(state.path).catch((err) => toast(err.message, true));
  }
}
$("upload-input").addEventListener("change", () => onPicked($("upload-input")));
$("folder-input").addEventListener("change", () => onPicked($("folder-input")));

window.addEventListener("hashchange", () => {
  if (!state.me) return;
  route().catch((err) => toast(err.message, true));
});

window.addEventListener("keydown", (event) => {
  if (galleryOpen() && !document.querySelector("dialog[open]") && !event.target.closest("input, textarea, select, [contenteditable]")) {
    if ($("preview").hidden && galleryApi?.handleKey(event)) return;
    if (!$("preview").hidden && (event.key === "ArrowLeft" || event.key === "ArrowRight") && !event.metaKey && !event.ctrlKey && !event.altKey) {
      event.preventDefault();
      imageStep(event.key === "ArrowLeft" ? -1 : 1);
      return;
    }
  }
  // ⌘L / Ctrl+L: type or paste a path, as in a file explorer's address bar.
  if ((IS_MAC ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey) && !event.shiftKey && !event.altKey && event.code === "KeyL"
    && !event.target.closest?.("input, textarea, select, [contenteditable]:not([contenteditable=\"false\"])") && !document.querySelector("dialog[open]")) {
    event.preventDefault();
    editPath();
    return;
  }
  if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "s") {
    if (state.editor && state.me && !state.me.readonly && !$("preview").hidden) {
      event.preventDefault();
      saveEditor().catch((err) => toast(err.message, true));
      return;
    }
  }
  if (event.key === "Escape") {
    // Let open dialogs handle Escape themselves (and avoid clearing selection mid-prompt).
    if (document.querySelector("dialog[open]")) return;
    // Settings sits above everything else, so it closes before anything behind it.
    if (!$("settings").hidden) {
      event.preventDefault();
      closeMenu();
      closeSettings();
      $("settings-btn").focus();
      return;
    }
    if (!$("search-panel").hidden) {
      event.preventDefault();
      clearDeepSearch();
      return;
    }
    if (!$("menu-sub").hidden) {
      closeMenuSub();
      return;
    }
    closeMenu();
    if ($("preview").classList.contains("is-fullscreen")) {
      setPreviewFullscreen(false);
      return;
    }
    if (!$("preview").hidden && !closePreview()) return;
    if (!$("preview").hidden) return;
    closeLibrary();
    closeSettings();
    if (marquee) endMarquee();
    if (state.selected.size) {
      state.selected = new Set();
      state.anchor = "";
      state.focus = "";
      paintSelection();
    }
    return;
  }
  // Enter in a dialog's text field confirms, not Cancel (the form's first submit button).
  if (event.key === "Enter" && !event.isComposing && !event.shiftKey && event.target && event.target.matches && event.target.matches("dialog form input:not([type=checkbox], [type=radio], [type=button], [type=submit])")) {
    const confirm = [...event.target.form.querySelectorAll("button[type=submit]:not([value=cancel])")].filter((button) => !button.hidden && !button.disabled).pop();
    if (confirm) {
      event.preventDefault();
      confirm.click();
      return;
    }
  }
  if (document.querySelector("dialog[open]")) return;
  const typing = event.target.closest("input, textarea, select, [contenteditable]:not([contenteditable=\"false\"])");
  if (typing) return;
  // The file list is hidden behind the Gallery: its keys (type to filter, Delete…) are off.
  if (galleryOpen()) return;
  // Remotes has keys of its own (copy, cut, delete, rename…).
  if (remotesOpen()) {
    remotesApi?.keydown(event);
    return;
  }
  if ((event.metaKey || event.ctrlKey) && !event.shiftKey && event.key.toLowerCase() === "z" && !document.querySelector("dialog[open]")) {
    event.preventDefault(); undoFileOperation(); return;
  }
  if (event.key.length === 1 && !event.metaKey && !event.ctrlKey && !event.altKey && !event.isComposing
      && state.me && !$("app-view").hidden && $("preview").hidden && $("settings").hidden && $("library").hidden
      && $("menu").hidden && !event.target.closest("[role=separator]")
      && !(event.key === " " && event.target.closest("button, a"))) {
    event.preventDefault();
    const search = $("search");
    search.focus({ preventScroll: true });
    search.value = state.filter + event.key;
    search.setSelectionRange(search.value.length, search.value.length);
    search.dispatchEvent(new Event("input", { bubbles: true }));
    return;
  }
  // ⌘↑ and ⌘↓ on Macs, Ctrl+↑ and Ctrl+↓ elsewhere (and Alt+↑ for the parent folder, as in
  // Windows Explorer).
  const folderKey = IS_MAC
    ? event.metaKey && !event.ctrlKey && !event.altKey
    : (event.ctrlKey && !event.metaKey && !event.altKey) || (event.altKey && !event.ctrlKey && !event.metaKey && event.key === "ArrowUp");
  if (folderKey && !event.shiftKey && (event.key === "ArrowUp" || event.key === "ArrowDown")) {
    if (!state.me || $("app-view").hidden || !$("settings").hidden || !$("library").hidden) return;
    event.preventDefault();
    if (event.repeat) return;
    closeMenu();
    if (event.key === "ArrowUp") {
      if (state.path) go(parentPath(state.path)).catch((err) => toast(err.message, true));
    } else {
      const entries = selectedEntries();
      if (entries.length === 1) openEntry(entries[0]).catch((err) => toast(err.message, true));
    }
    return;
  }
  const key = event.key.toLowerCase();
  const command = event.metaKey || event.ctrlKey;
  if (!command && event.target.closest("button, a, [role=separator]")
      && ["Enter", "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"].includes(event.key)) return;
  if (command && key === "a") {
    event.preventDefault();
    const items = displayedEntries();
    state.selected = new Set(items.map((entry) => entry.path));
    state.anchor = items.length ? items[0].path : "";
    state.focus = state.anchor;
    paintSelection();
  }
  if (command && key === "c") {
    const entries = selectedEntries();
    if (!entries.length) return;
    event.preventDefault();
    setClipboard("copy", entries);
  }
  if (command && key === "x" && state.me && !state.me.readonly) {
    const entries = selectedEntries();
    if (!entries.length) return;
    event.preventDefault();
    setClipboard("cut", entries);
  }
  // Mac keyboards have no Delete key (theirs is Backspace): ⌘⌫ there, as in the Finder.
  const deleteKey = event.key === "Delete" || (IS_MAC && event.metaKey && event.key === "Backspace");
  if (deleteKey && state.me && !state.me.readonly) {
    const entries = selectedEntries();
    if (!entries.length) return;
    event.preventDefault();
    deleteEntries(entries).catch((err) => toast(err.message, true));
  }
  if (event.key === "ArrowUp" || event.key === "ArrowDown" || event.key === "ArrowLeft" || event.key === "ArrowRight") {
    if (!state.me || $("app-view").hidden) return;
    event.preventDefault();
    const extend = event.shiftKey;
    if (event.key === "ArrowUp") moveSelection(0, -1, extend);
    if (event.key === "ArrowDown") moveSelection(0, 1, extend);
    if (event.key === "ArrowLeft") moveSelection(-1, 0, extend);
    if (event.key === "ArrowRight") moveSelection(1, 0, extend);
  }
  if (event.key === "Enter") {
    const entries = selectedEntries();
    if (entries.length !== 1) return;
    event.preventDefault();
    openEntry(entries[0]).catch((err) => toast(err.message, true));
  }
  // F2 renames, as in Windows Explorer (and in Remotes).
  if (event.key === "F2" && !command && state.me && !state.me.readonly) {
    const entries = selectedEntries();
    if (entries.length !== 1) return;
    event.preventDefault();
    renameEntry(entries[0]).catch((err) => toast(err.message, true));
  }
});

window.addEventListener("paste", (event) => {
  if (!state.me || state.me.readonly) return;
  if ($("login-view") && !$("login-view").hidden) return;
  if (document.querySelector("dialog[open]")) return;

  const data = event.clipboardData;
  if (!data) return;

  // In Remotes, a paste goes into the remote's folder shown.
  if (remotesOpen()) {
    if (event.target.closest("input, textarea, select, [contenteditable]")) return;
    if (state.clipboard && state.clipboard.items.length) {
      event.preventDefault();
      remotesApi?.pasteHere();
    }
    return;
  }

  const editingSensitive = event.target.closest("#login-view, #password-dialog, #text-dialog, #create-file-dialog, #comment-input, #tag-input, #bulk-tag-input, #search, [data-editor-input], [data-csv-editor]");
  const hasFiles = clipboardHasFiles(data);

  // File paste should upload even when the folder filter (or similar) is focused.
  if (hasFiles) {
    if (editingSensitive) return;
    event.preventDefault();
    event.stopPropagation();
    const destination = state.path;
    readTransfer(data)
      .then((transfer) => pasteExternalTransfer(transfer, destination))
      .catch((err) => toast(err.cancel ? "Upload cancelled" : err.message, !err.cancel))
      .finally(() => {
        if (state.me && state.path === destination) load(destination).catch((err) => toast(err.message, true));
      });
    return;
  }

  if (event.target.closest("input, textarea, select, [contenteditable]")) return;
  if (state.clipboard && state.clipboard.items.length) {
    event.preventDefault();
    pasteClipboard(state.path).catch((err) => toast(err.message, true));
  }
}, true);

function clipboardHasFiles(clipboardData) {
  if (!clipboardData) return false;
  if (clipboardData.files && clipboardData.files.length) return true;
  const types = clipboardData.types ? [...clipboardData.types] : [];
  if (types.includes("Files") || types.some((type) => type.startsWith("image/"))) return true;
  for (const item of clipboardData.items || []) {
    if (item.kind === "file") return true;
  }
  return false;
}

function pasteFileName(file) {
  const raw = file.name || "";
  if (raw.trim() && raw !== "blob") return raw.includes("/") ? raw.split("/").pop() : raw;
  const type = file.type || "";
  const ext = type === "image/png" ? "png"
    : type === "image/jpeg" ? "jpg"
    : type === "image/webp" ? "webp"
    : type === "image/gif" ? "gif"
    : type === "image/svg+xml" ? "svg"
    : type.startsWith("text/") ? "txt"
    : "bin";
  const stamp = new Date().toISOString().replace(/[:.]/g, "-").slice(0, 19);
  return `paste-${stamp}.${ext}`;
}

const INTERNAL_DRAG = "application/x-ownnas-paths";
let internalDragPaths = [];
$("files").addEventListener("dragstart", event => {
  const item = event.target.closest(".card[data-path], [data-column-entry]");
  if (!item || state.me?.readonly) return;
  const path = item.dataset.path || item.dataset.columnEntry;
  internalDragPaths = state.selected.has(path) ? selectedEntries().map(entry => entry.path) : [path];
  event.dataTransfer.setData(INTERNAL_DRAG, JSON.stringify(internalDragPaths));
  event.dataTransfer.effectAllowed = "copyMove";
});
function internalDropTarget(event) {
  const folder = event.target.closest('[data-dir="1"][data-path], [data-dir="1"][data-column-entry]');
  if (folder) return {element: folder, path: folder.dataset.path || folder.dataset.columnEntry};
  const column = event.target.closest("[data-column-path]");
  if (column) return {element: column, path: column.dataset.columnPath};
  const crumb = event.target.closest("[data-go]");
  if (crumb) return {element: crumb, path: crumb.dataset.go};
  if (event.target.closest("#files")) return {element: $("files"), path: state.path};
  return null;
}
window.addEventListener("dragover", event => {
  if (!internalDragPaths.length || ![...event.dataTransfer.types].includes(INTERNAL_DRAG)) return;
  const target = internalDropTarget(event);
  document.querySelectorAll(".folder-drop-target").forEach(el => el.classList.remove("folder-drop-target"));
  if (!target || internalDragPaths.some(p => target.path === p || target.path.startsWith(p + "/") || parentPath(p) === target.path)) { event.dataTransfer.dropEffect = "none"; return; }
  event.preventDefault(); target.element.classList.add("folder-drop-target");
  event.dataTransfer.dropEffect = event.altKey || event.ctrlKey ? "copy" : "move";
});
window.addEventListener("dragend", () => {
  internalDragPaths = [];
  document.querySelectorAll(".folder-drop-target").forEach(el => el.classList.remove("folder-drop-target"));
});
window.addEventListener("drop", async event => {
  if (![...event.dataTransfer.types].includes(INTERNAL_DRAG)) return;
  event.preventDefault();
  const target = internalDropTarget(event);
  const paths = internalDragPaths.slice(); internalDragPaths = [];
  document.querySelectorAll(".folder-drop-target").forEach(el => el.classList.remove("folder-drop-target"));
  if (!target || !paths.length || state.me?.readonly) return;
  const copy = event.altKey || event.ctrlKey;
  try {
    for (const path of paths) {
      if (path === target.path || target.path.startsWith(path + "/") || parentPath(path) === target.path) continue;
      await api(copy ? "/api/copy" : "/api/move", {method: "POST", json: {path, dest: target.path}});
    }
    toast(copy ? "Copied items" : "Moved items");
  } catch (err) { toast(err.message, true); }
  invalidateFolderSizes(); await load(state.path);
});

let fileDragDepth = 0;

function draggingFiles(event) {
  const types = event.dataTransfer && event.dataTransfer.types;
  return !!types && [...types].includes("Files");
}

function showDrop() {
  $("drop").textContent = $("gallery").hidden ? "Drop to upload into this folder" : "Drop to upload to the Gallery";
  $("drop").hidden = false;
  $("drop").classList.add("show");
}

function hideDrop() {
  fileDragDepth = 0;
  $("drop").classList.remove("show");
  $("drop").hidden = true;
}

window.addEventListener("dragenter", (event) => {
  if (!state.me || state.me.readonly || !draggingFiles(event)) return;
  event.preventDefault();
  fileDragDepth += 1;
  showDrop();
});
window.addEventListener("dragover", (event) => {
  if (!state.me || state.me.readonly || !draggingFiles(event)) return;
  event.preventDefault();
});
window.addEventListener("dragleave", () => {
  if (fileDragDepth === 0) return;
  fileDragDepth -= 1;
  if (fileDragDepth === 0) hideDrop();
});
window.addEventListener("dragend", hideDrop);
window.addEventListener("drop", async (event) => {
  hideDrop();
  if (!state.me || state.me.readonly || !draggingFiles(event)) return;
  event.preventDefault();
  // Outside the try: the folder is shown again after the upload, also when it failed part way.
  const destination = state.path;
  try {
    const transfer = await readDrop(event.dataTransfer);
    // On the Gallery they go to the workspace shown, with what is already there found first.
    if (!$("gallery").hidden && galleryApi) await galleryApi.uploadPhotos(transfer.files.map((item) => item.file));
    else await pasteExternalTransfer(transfer, destination);
  } catch (err) {
    toast(err.cancel ? "Upload cancelled" : err.message, !err.cancel);
  }
  if (!state.me) return;
  invalidateFolderSizes();
  if (state.path === destination) load(destination, { keepPreview: true }).catch((err) => toast(err.message, true));
});

async function refreshLibrary() {
  if (!state.me) return;
  const [bookmarks, recent] = await Promise.all([
    api("/api/bookmarks"),
    api("/api/recent"),
  ]);
  state.bookmarks = bookmarks.paths || [];
  $("bookmarks").innerHTML = state.bookmarks.length
    ? state.bookmarks.map((path) => {
      const label = libraryLabel(path);
      const detail = path || (state.me.rootName || "Library");
      return `<button type="button" data-go="${esc(path)}"><strong>${esc(label)}</strong><span class="path">${esc(detail)}</span></button>`;
    }).join("")
    : `<p class="empty-note">No bookmarks yet. Use Bookmark on a folder to save it here.</p>`;
  const items = recent.items || [];
  $("recents").innerHTML = items.length
    ? items.map((item) => {
      const parent = item.path.includes("/") ? item.path.slice(0, item.path.lastIndexOf("/")) : (state.me.rootName || "Library");
      return `<button type="button" data-open="${esc(item.path)}"><strong>${esc(item.name)}</strong><span class="path">${esc(parent || (state.me.rootName || "Library"))}</span></button>`;
    }).join("")
    : `<p class="empty-note">Open a file to see it here.</p>`;
  syncBookmarkBtn();
}

/// What the preview's previous and next step through: the Gallery's photos while it shows,
/// otherwise the pictures in the folder.
function previewSequence() {
  if (galleryOpen() && state.gallerySequence) return state.gallerySequence;
  return sortedEntries().filter((item) => item.kind === "image" || item.kind === "svg");
}

function imageStep(delta) {
  if (!state.current) return;
  const images = previewSequence();
  const index = images.findIndex((item) => item.path === state.current.path);
  const next = images[index + delta];
  if (next) openEntry(next).catch((err) => toast(err.message, true));
}

async function duplicateEntry(entry) {
  await api("/api/duplicate", { method: "POST", json: { path: entry.path } });
  toast("Duplicated");
  await load(state.path);
}

async function moveEntry(entry) {
  const dest = await askText("Move", "Destination folder (empty for the library root)", state.path.includes("/") ? state.path.slice(0, state.path.lastIndexOf("/")) : "", "Move");
  if (dest === null) return;
  await api("/api/move", { method: "POST", json: { path: entry.path, dest } });
  toast("Moved");
  await load(state.path);
}

$("bookmark-btn").addEventListener("click", async () => {
  try {
    if (state.bookmarks.includes(state.path)) {
      await api(`/api/bookmarks?path=${encodeURIComponent(state.path)}`, { method: "DELETE" });
    } else {
      await api("/api/bookmarks", { method: "POST", json: { path: state.path } });
    }
    await refreshLibrary();
  } catch (err) {
    toast(err.message, true);
  }
});

$("library-btn").addEventListener("click", () => openLibrary());
$("library-close").addEventListener("click", closeLibrary);
$("tools-more-btn").addEventListener("click", () => {
  const actions = document.querySelector(".toolbar-actions");
  const btn = $("tools-more-btn");
  const open = !actions.classList.contains("tools-expanded");
  actions.classList.toggle("tools-expanded", open);
  btn.setAttribute("aria-expanded", open ? "true" : "false");
  btn.title = open ? "Fewer actions" : "More actions";
});
$("fab-menu").addEventListener("click", (event) => {
  event.stopPropagation();
  const menu = $("menu");
  if (!menu.hidden) {
    closeMenu();
    return;
  }
  if (remotesOpen()) {
    if (!remotesApi?.openMenuAt(8, 8)) return;
  } else {
    const entries = selectedEntries();
    let pasteInto = state.path;
    if (entries.length === 1 && entries[0].dir) pasteInto = entries[0].path;
    openSelectionMenu(8, 8, pasteInto);
  }
  const fab = event.currentTarget.getBoundingClientRect();
  const rect = menu.getBoundingClientRect();
  menu.style.left = `${Math.max(8, Math.min(fab.right - rect.width, window.innerWidth - rect.width - 8))}px`;
  menu.style.top = `${Math.max(8, fab.top - rect.height - 10)}px`;
});
$("settings-btn").addEventListener("click", () => openSettings());
$("terminals-btn").addEventListener("click", () => {
  terminalPanel().then((module) => module.show()).catch((err) => toast(err.message, true));
});
$("settings-close").addEventListener("click", closeSettings);
$("settings-tab-theme").addEventListener("click", () => setSettingsTab("theme"));
$("settings-tab-updates").addEventListener("click", () => setSettingsTab("updates"));
$("settings-tab-terminal").addEventListener("click", () => setSettingsTab("terminal"));
$("settings-tab-users").addEventListener("click", () => {
  setSettingsTab("users");
  loadUsers().catch((err) => toast(err.message, true));
});
$("update-check-btn").addEventListener("click", () => {
  checkForUpdates().catch((err) => toast(err.message, true));
});
$("update-apply-btn").addEventListener("click", () => {
  applyUpdate().catch((err) => toast(err.message, true));
});
$("finder-links-option").hidden = !onMac();
$("finder-links").checked = finderLinks();
$("finder-links").addEventListener("change", (event) => {
  try { localStorage.setItem(FINDER_KEY, event.target.checked ? "1" : "0"); } catch {}
});

$("theme-grid").addEventListener("click", (event) => {
  const button = event.target.closest("[data-theme-id]");
  if (!button) return;
  applyTheme(button.dataset.themeId);
});
$("user-create-form").addEventListener("submit", async (event) => {
  event.preventDefault();
  $("user-create-error").textContent = "";
  try {
    await api("/api/users", {
      method: "POST",
      json: {
        username: $("user-create-name").value.trim(),
        password: $("user-create-pass").value,
        admin: $("user-create-admin").checked,
      },
    });
    $("user-create-form").reset();
    toast("Account created");
    await loadUsers();
  } catch (err) {
    $("user-create-error").textContent = err.message;
  }
});
$("users-list").addEventListener("click", async (event) => {
  const passwordBtn = event.target.closest("[data-user-password]");
  const adminBtn = event.target.closest("[data-user-admin]");
  const removeBtn = event.target.closest("[data-user-remove]");
  const readOnlyBtn = event.target.closest("[data-user-read-only]");
  const foldersBtn = event.target.closest("[data-user-folders]");
  try {
    if (foldersBtn) {
      const user = knownUsers.get(foldersBtn.dataset.userFolders);
      if (user && await editUserFolders(user)) {
        toast(`${user.username}'s folders saved`);
        await loadUsers();
      }
      return;
    }
    if (readOnlyBtn) {
      const username = readOnlyBtn.dataset.userReadOnly;
      const readOnly = readOnlyBtn.dataset.readOnly === "1";
      await api("/api/users/read-only", { method: "POST", json: { username, readOnly } });
      toast(readOnly ? `${username} can now only look` : `${username} can change files again`);
      await loadUsers();
      return;
    }
    if (passwordBtn) {
      const username = passwordBtn.dataset.userPassword;
      const password = await askText(`Reset password for ${username}`, "New password", "", "Save");
      if (password === null) return;
      if (password.trim().length < 8) {
        toast("Password must be at least 8 characters", true);
        return;
      }
      await api("/api/users/password", { method: "POST", json: { username, password } });
      toast("Password updated");
      return;
    }
    if (adminBtn) {
      const username = adminBtn.dataset.userAdmin;
      const admin = adminBtn.dataset.admin === "1";
      await api("/api/users/admin", { method: "POST", json: { username, admin } });
      toast(admin ? "Administrator granted" : "Administrator revoked");
      await loadUsers();
      return;
    }
    if (removeBtn) {
      const username = removeBtn.dataset.userRemove;
      if (!await askConfirm(`Remove account “${username}”?`, "Remove")) return;
      await api("/api/users/remove", { method: "POST", json: { username } });
      toast("Account removed");
      await loadUsers();
    }
  } catch (err) {
    toast(err.message, true);
  }
});
$("library-tab-bookmarks").addEventListener("click", () => setLibraryTab("bookmarks"));
$("library-tab-recent").addEventListener("click", () => setLibraryTab("recent"));
$("empty-trash-btn").addEventListener("click", () => {
  emptyTrash().catch((err) => toast(err.message, true));
});

$("usage-btn").addEventListener("click", () => {
  measureFolderSize().catch((err) => toast(err.message, true));
});

$("duplicates-btn").addEventListener("click", () => {
  openDuplicatesFinder().catch((err) => toast(err.message, true));
});

$("jobs-btn").addEventListener("click", () => openJobsPanel());
$("jobs-hide").addEventListener("click", () => {
  jobState.hidden = true;
  $("jobs-panel").hidden = true;
});
$("jobs-list").addEventListener("click", (event) => {
  const action = event.target.closest("[data-job-action]");
  if (action) {
    const owner = jobState.items.get(action.closest("[data-job]").dataset.job);
    owner?.actions[Number(action.dataset.jobAction)]?.run();
    return;
  }
  const button = event.target.closest("[data-job-cancel]");
  if (!button) return;
  const job = jobState.items.get(button.dataset.jobCancel);
  if (job && job.onCancel) job.onCancel();
});

$("download-btn").addEventListener("click", () => {
  downloadEntries(selectedEntries()).catch((err) => {
    if (err.cancel) toast("Download cancelled");
    else toast(err.message, true);
  });
});

$("zip-link").addEventListener("click", (event) => {
  event.preventDefault();
  const name = state.path ? state.path.split("/").pop() : (state.me.rootName || "Library");
  downloadZipBlob({
    url: `/api/zip?path=${encodeURIComponent(state.path)}`,
    preparing: `Compressing ${name}…`,
    fallbackName: `${name}.zip`,
    doneToast: "Download started",
  }).catch((err) => {
    if (err.cancel) toast("Download cancelled");
    else toast(err.message, true);
  });
});

async function measureFolderSize() {
  const label = state.path || (state.me && state.me.rootName) || "Library";
  const id = `usage-${++jobState.seq}`;
  const controller = new AbortController();
  upsertJob(id, {
    title: "Folder size",
    detail: `Counting ${label}…`,
    percent: null,
    cancelable: true,
    onCancel: () => controller.abort(),
  });
  try {
    const usage = await api(`/api/usage?path=${encodeURIComponent(state.path)}&slow=1&full=1`, {
      signal: controller.signal,
    });
    const extra = usage.truncated ? " (count stopped early)" : "";
    const detail = `${formatSize(usage.bytes, false)} in ${usage.files} files${extra}`;
    upsertJob(id, { title: "Folder size", detail, percent: 100, cancelable: false });
    toast(detail);
    setTimeout(() => removeJob(id), 5000);
  } catch (err) {
    removeJob(id);
    if (isCancelError(err)) {
      toast("Folder size cancelled");
      return;
    }
    throw err;
  }
}

async function compressEntries(entries, format) {
  const items = (entries || []).filter((entry) => entry && entry.path);
  if (!items.length || !format) return;
  const label = String(format).toUpperCase();
  const id = `compress-${++jobState.seq}`;
  const controller = new AbortController();
  upsertJob(id, {
    title: `Compress to ${label}`,
    detail: items.length === 1 ? items[0].name : `${items.length} items`,
    percent: null,
    cancelable: true,
    onCancel: () => controller.abort(),
  });
  try {
    const data = await api("/api/compress", {
      method: "POST",
      json: {
        paths: items.map((entry) => entry.path),
        format,
      },
      signal: controller.signal,
    });
    invalidateFolderSizes();
    await load(state.path);
    const name = (data.path || "").split("/").pop() || label;
    toast(`Created ${name}`);
  } catch (err) {
    if (isCancelError(err)) {
      toast("Compression cancelled");
      return;
    }
    throw err;
  } finally {
    removeJob(id);
  }
}

// Unpacks each archive beside itself, one after another.
async function extractEntries(entries, { here = false } = {}) {
  const items = (entries || []).filter(isExtractable);
  if (!items.length) return;
  const id = `extract-${++jobState.seq}`;
  const controller = new AbortController();
  const made = [];
  const failed = [];
  let cancelled = false;
  for (const [index, entry] of items.entries()) {
    upsertJob(id, {
      title: "Extract",
      detail: items.length === 1 ? entry.name : `${entry.name} (${index + 1} of ${items.length})`,
      percent: null,
      cancelable: true,
      onCancel: () => controller.abort(),
    });
    try {
      const data = await api("/api/extract", { method: "POST", json: { path: entry.path, here }, signal: controller.signal });
      const paths = data.paths || [data.path || ""];
      made.push(...paths.map((path) => path.split("/").pop()));
    } catch (err) {
      if (isCancelError(err)) {
        cancelled = true;
        break;
      }
      failed.push(`${entry.name}: ${err.message}`);
    }
  }
  removeJob(id);
  if (made.length) {
    invalidateFolderSizes();
    await load(state.path);
  }
  const done = made.length === 1 ? `Extracted ${made[0]}.` : made.length ? `Extracted ${made.length} ${here ? "items here" : "archives"}.` : "";
  if (failed.length) toast([done, ...failed].filter(Boolean).join(" "), true);
  else if (cancelled) toast(`${done} Extracting cancelled`.trim());
  else toast(done.replace(/\.$/, ""));
}

async function pdfExtractPages(entries) {
  const entry = (entries || []).find((item) => item && item.kind === "pdf");
  if (!entry) return;
  let pageCount = 0;
  try {
    const info = await api(`/api/pdf/info?path=${encodeURIComponent(entry.path)}`);
    pageCount = info.pages || 0;
  } catch (err) {
    toast(err.message, true);
    return;
  }
  $("pdf-extract-meta").textContent = pageCount
    ? `“${entry.name}” has ${pageCount} page${pageCount === 1 ? "" : "s"}.`
    : `“${entry.name}”`;
  $("pdf-extract-pages").value = pageCount > 1 ? "1" : "1";
  $("pdf-extract-mode-combined").checked = true;
  const dialog = $("pdf-extract-dialog");
  dialog.returnValue = "";
  dialog.showModal();
  $("pdf-extract-pages").focus();
  $("pdf-extract-pages").select();
  const ok = await new Promise((resolve) => {
    dialog.addEventListener("close", () => resolve(dialog.returnValue === "ok"), { once: true });
  });
  if (!ok) return;
  const pages = $("pdf-extract-pages").value.trim();
  const mode = $("pdf-extract-mode-separate").checked ? "separate" : "combined";
  if (!pages) {
    toast("Enter at least one page number", true);
    return;
  }
  const id = `pdf-extract-${++jobState.seq}`;
  upsertJob(id, {
    title: "Extract PDF pages",
    detail: entry.name,
    percent: null,
  });
  try {
    const data = await api("/api/pdf/extract", {
      method: "POST",
      json: { path: entry.path, pages, mode },
    });
    invalidateFolderSizes();
    await load(state.path);
    const count = (data.paths || []).length;
    toast(count === 1 ? "Created 1 PDF" : `Created ${count} PDFs`);
  } finally {
    removeJob(id);
  }
}

async function pdfSplitPages(entries) {
  const entry = (entries || []).find((item) => item && item.kind === "pdf");
  if (!entry) return;
  let pageCount = "?";
  try {
    const info = await api(`/api/pdf/info?path=${encodeURIComponent(entry.path)}`);
    pageCount = info.pages || "?";
  } catch (_) {
    /* confirm without count */
  }
  if (!await askConfirm(
    `Split “${entry.name}” into individual page PDFs${pageCount !== "?" ? ` (${pageCount} files)` : ""}?`,
    "Split",
  )) return;
  const id = `pdf-split-${++jobState.seq}`;
  upsertJob(id, {
    title: "Split PDF",
    detail: entry.name,
    percent: null,
  });
  try {
    const data = await api("/api/pdf/split", {
      method: "POST",
      json: { path: entry.path },
    });
    invalidateFolderSizes();
    await load(state.path);
    const count = (data.paths || []).length;
    toast(`Created ${count} page PDF${count === 1 ? "" : "s"}`);
  } finally {
    removeJob(id);
  }
}

async function pdfRotatePages(entries) {
  const entry = (entries || []).find((item) => item && item.kind === "pdf");
  if (!entry) return;
  let pageCount = 0;
  try {
    const info = await api(`/api/pdf/info?path=${encodeURIComponent(entry.path)}`);
    pageCount = info.pages || 0;
  } catch (err) {
    toast(err.message, true);
    return;
  }
  $("pdf-rotate-meta").textContent = pageCount
    ? `“${entry.name}” has ${pageCount} page${pageCount === 1 ? "" : "s"}. Leave pages blank to rotate all.`
    : `“${entry.name}”. Leave pages blank to rotate all.`;
  $("pdf-rotate-pages").value = "";
  $("pdf-rotate-degrees").value = "90";
  const dialog = $("pdf-rotate-dialog");
  dialog.returnValue = "";
  dialog.showModal();
  $("pdf-rotate-pages").focus();
  const ok = await new Promise((resolve) => {
    dialog.addEventListener("close", () => resolve(dialog.returnValue === "ok"), { once: true });
  });
  if (!ok) return;
  const pages = $("pdf-rotate-pages").value.trim();
  const degrees = Number($("pdf-rotate-degrees").value) || 90;
  const id = `pdf-rotate-${++jobState.seq}`;
  upsertJob(id, {
    title: "Rotate PDF",
    detail: entry.name,
    percent: null,
  });
  try {
    const data = await api("/api/pdf/rotate", {
      method: "POST",
      json: { path: entry.path, pages, degrees },
    });
    invalidateFolderSizes();
    await load(state.path);
    const name = (data.path || "").split("/").pop() || "rotated.pdf";
    toast(`Created ${name}`);
  } finally {
    removeJob(id);
  }
}

async function pdfMergeEntries(entries) {
  const items = (entries || []).filter((entry) => entry && entry.kind === "pdf");
  if (items.length < 2) {
    toast("Select at least two PDFs to join", true);
    return;
  }
  if (!await askConfirm(
    `Join ${items.length} PDFs into one file (written beside them, originals kept)?`,
    "Join",
  )) return;
  const id = `pdf-merge-${++jobState.seq}`;
  upsertJob(id, {
    title: "Join PDFs",
    detail: `${items.length} files`,
    percent: null,
  });
  try {
    const data = await api("/api/pdf/merge", {
      method: "POST",
      json: { paths: items.map((entry) => entry.path) },
    });
    invalidateFolderSizes();
    await load(state.path);
    const name = (data.path || "").split("/").pop() || "joined.pdf";
    toast(`Created ${name}`);
  } finally {
    removeJob(id);
  }
}

async function convertImages(entries, format) {
  const images = (entries || []).filter((entry) => entry && entry.kind === "image");
  if (!images.length || !format) return;
  const label = format === "jpeg" ? "JPEG" : String(format).toUpperCase();
  const id = `convert-${++jobState.seq}`;
  const controller = new AbortController();
  upsertJob(id, {
    title: `Convert to ${label}`,
    detail: images.length === 1 ? images[0].name : `${images.length} images`,
    percent: 0,
    cancelable: true,
    onCancel: () => controller.abort(),
  });
  let done = 0;
  let failed = 0;
  try {
    for (const entry of images) {
      if (controller.signal.aborted) {
        const err = new Error("Cancelled");
        err.name = "AbortError";
        err.cancel = true;
        throw err;
      }
      upsertJob(id, {
        title: `Convert to ${label}`,
        detail: `${entry.name} (${done + 1}/${images.length})`,
        percent: (done / images.length) * 100,
        cancelable: true,
        onCancel: () => controller.abort(),
      });
      try {
        await api("/api/convert-image", {
          method: "POST",
          json: { path: entry.path, format },
          signal: controller.signal,
        });
        done += 1;
      } catch (err) {
        if (isCancelError(err)) throw err;
        failed += 1;
        if (images.length === 1) throw err;
      }
    }
    invalidateFolderSizes();
    await load(state.path);
    if (failed && !done) throw new Error("Could not convert the selected images");
    if (failed) toast(`Converted ${done}, skipped ${failed}`, true);
    else toast(done === 1 ? `Saved as ${label}` : `Converted ${done} images to ${label}`);
  } catch (err) {
    if (isCancelError(err)) {
      toast(done ? `Converted ${done}, then cancelled` : "Conversion cancelled");
      if (done) {
        invalidateFolderSizes();
        await load(state.path);
      }
      return;
    }
    throw err;
  } finally {
    removeJob(id);
  }
}

async function bulkTagEntries(entries) {
  const items = (entries || []).filter((entry) => entry && entry.path);
  if (!items.length) return;

  const existing = [];
  const seen = new Set();
  for (const entry of items) {
    for (const tag of entry.tags || []) {
      const key = String(tag).toLowerCase();
      if (seen.has(key)) continue;
      seen.add(key);
      existing.push(String(tag));
    }
  }
  existing.sort((a, b) => a.localeCompare(b, undefined, { sensitivity: "base" }));

  const draft = {
    add: [],
    remove: new Set(),
  };

  const renderExisting = () => {
    const wrap = $("bulk-tag-existing-wrap");
    const box = $("bulk-tag-existing");
    if (!existing.length) {
      wrap.hidden = true;
      box.innerHTML = "";
      return;
    }
    wrap.hidden = false;
    box.innerHTML = existing.map((tag) => {
      const marked = draft.remove.has(tag.toLowerCase());
      return `<span class="tag-chip${marked ? " is-remove" : ""}">
        <span>${esc(tag)}</span>
        <button type="button" data-bulk-existing="${esc(tag)}" aria-label="${marked ? "Keep" : "Remove"} tag ${esc(tag)}">×</button>
      </span>`;
    }).join("");
  };

  const renderPending = () => {
    $("bulk-tag-pending").innerHTML = draft.add.map((tag) => (
      `<span class="tag-chip">
        <span>${esc(tag)}</span>
        <button type="button" data-bulk-pending="${esc(tag)}" aria-label="Remove tag ${esc(tag)}">×</button>
      </span>`
    )).join("");
  };

  const addPending = (raw) => {
    const parts = String(raw || "")
      .split(/[,;\n]+/)
      .map((part) => part.trim())
      .filter(Boolean);
    for (const tag of parts) {
      if (tag.length > 48) {
        toast("Tags must be 48 characters or fewer", true);
        continue;
      }
      const key = tag.toLowerCase();
      if (draft.add.some((item) => item.toLowerCase() === key)) continue;
      // If it was marked for removal, undo that instead of duplicating as add.
      if (draft.remove.has(key)) {
        draft.remove.delete(key);
        continue;
      }
      if (existing.some((item) => item.toLowerCase() === key)) {
        toast(`“${tag}” is already on the selection`);
        continue;
      }
      draft.add.push(tag);
    }
    renderPending();
    renderExisting();
  };

  $("bulk-tag-summary").textContent = `Apply to ${items.length} selected item${items.length === 1 ? "" : "s"}.`;
  $("bulk-tag-input").value = "";
  renderExisting();
  renderPending();

  const dialog = $("bulk-tag-dialog");
  const form = $("bulk-tag-form");
  const input = $("bulk-tag-input");
  dialog.showModal();
  input.focus();

  const onExistingClick = (event) => {
    const button = event.target.closest("[data-bulk-existing]");
    if (!button) return;
    const tag = button.dataset.bulkExisting;
    const key = tag.toLowerCase();
    if (draft.remove.has(key)) draft.remove.delete(key);
    else draft.remove.add(key);
    renderExisting();
  };
  const onPendingClick = (event) => {
    const button = event.target.closest("[data-bulk-pending]");
    if (!button) return;
    const tag = button.dataset.bulkPending;
    draft.add = draft.add.filter((item) => item.toLowerCase() !== tag.toLowerCase());
    renderPending();
  };
  const onInputKeydown = (event) => {
    if (event.key === "Enter") {
      event.preventDefault();
      const value = input.value.trim();
      if (!value) return;
      addPending(value);
      input.value = "";
    }
    if (event.key === "Backspace" && !input.value && draft.add.length) {
      draft.add.pop();
      renderPending();
    }
  };
  const onCancel = () => dialog.close();

  $("bulk-tag-existing").addEventListener("click", onExistingClick);
  $("bulk-tag-pending").addEventListener("click", onPendingClick);
  input.addEventListener("keydown", onInputKeydown);
  $("bulk-tag-cancel").addEventListener("click", onCancel);

  const applied = await new Promise((resolve) => {
    const onSubmit = (event) => {
      event.preventDefault();
      const typed = input.value.trim();
      if (typed) {
        addPending(typed);
        input.value = "";
      }
      if (!draft.add.length && !draft.remove.size) {
        toast("Add a tag or mark one to remove", true);
        return;
      }
      resolve({
        add: draft.add.slice(),
        remove: Array.from(draft.remove).map((key) => {
          const found = existing.find((tag) => tag.toLowerCase() === key);
          return found || key;
        }),
      });
      dialog.close();
    };
    const onClose = () => {
      form.removeEventListener("submit", onSubmit);
      $("bulk-tag-existing").removeEventListener("click", onExistingClick);
      $("bulk-tag-pending").removeEventListener("click", onPendingClick);
      input.removeEventListener("keydown", onInputKeydown);
      $("bulk-tag-cancel").removeEventListener("click", onCancel);
      // Cancel / Escape with no resolve from submit → null
      resolve(null);
    };
    form.addEventListener("submit", onSubmit);
    dialog.addEventListener("close", onClose, { once: true });
  });

  if (!applied) return;

  const paths = items.map((entry) => entry.path);
  for (const tag of applied.remove) {
    await api("/api/tags/bulk", {
      method: "POST",
      json: { paths, tag, action: "remove" },
    });
  }
  for (const tag of applied.add) {
    await api("/api/tags/bulk", {
      method: "POST",
      json: { paths, tag, action: "add" },
    });
  }
  const parts = [];
  if (applied.add.length) parts.push(`added ${applied.add.length}`);
  if (applied.remove.length) parts.push(`removed ${applied.remove.length}`);
  toast(`Tags ${parts.join(", ")}`);
  await load(state.path);
  if (state.current) loadAnnotations(state.current.path).catch(() => {});
}

function fileStem(name) {
  const base = String(name || "");
  const index = base.lastIndexOf(".");
  if (index <= 0) return base;
  return base.slice(0, index);
}

function applyRenamePattern(pattern, entry, index, total) {
  const ext = fileExtension(entry.name);
  const extPart = ext ? `.${ext}` : "";
  const parent = entry.path.includes("/")
    ? entry.path.slice(0, entry.path.lastIndexOf("/")).split("/").pop()
    : (state.me && state.me.rootName) || "Library";
  const n = index + 1;
  return String(pattern)
    .replaceAll("{name}", fileStem(entry.name))
    .replaceAll("{ext}", extPart)
    .replaceAll("{parent}", parent || "Library")
    .replaceAll("{nnn}", String(n).padStart(3, "0"))
    .replaceAll("{nn}", String(n).padStart(2, "0"))
    .replaceAll("{n}", String(n))
    .replaceAll("{total}", String(total));
}

function renderRenamePreview(entries, pattern) {
  const box = $("rename-preview");
  box.innerHTML = entries.map((entry, index) => {
    const next = applyRenamePattern(pattern, entry, index, entries.length);
    const same = next === entry.name;
    return `<div class="row"><span title="${esc(entry.name)}">${esc(entry.name)}</span><span class="arrow">→</span><span title="${esc(next)}"${same ? ' class="muted"' : ""}>${esc(next)}</span></div>`;
  }).join("");
}

async function renameEntries(entries) {
  const items = (entries || []).filter((entry) => entry && entry.path);
  if (!items.length) return;
  const dialog = $("rename-dialog");
  const input = $("rename-pattern");
  const hint = $("rename-hint");
  // Single item: start with the current name so it feels like a normal rename.
  // Tokens are still optional — type {name}/{ext}/{n} etc. when needed.
  input.value = items.length === 1 ? items[0].name : "{name}-{nn}{ext}";
  hint.hidden = items.length === 1;
  const refresh = () => renderRenamePreview(items, input.value);
  refresh();
  dialog.returnValue = "";
  dialog.showModal();
  input.focus();
  input.select();
  input.addEventListener("input", refresh);
  const ok = await new Promise((resolve) => {
    dialog.addEventListener("close", () => {
      input.removeEventListener("input", refresh);
      resolve(dialog.returnValue === "ok");
    }, { once: true });
  });
  if (!ok) return;
  const pattern = input.value.trim();
  if (!pattern) return;
  const plan = items.map((entry, index) => ({
    entry,
    name: applyRenamePattern(pattern, entry, index, items.length).trim(),
  })).filter((item) => item.name && item.name !== item.entry.name);
  if (!plan.length) {
    toast("Nothing to rename");
    return;
  }
  const names = new Set();
  for (const item of plan) {
    if (names.has(item.name.toLowerCase())) {
      throw new Error(`Pattern produces duplicate name “${item.name}”`);
    }
    names.add(item.name.toLowerCase());
  }
  for (const item of plan) {
    if (!item.entry.dir) {
      const fromExt = fileExtension(item.entry.name);
      const toExt = fileExtension(item.name);
      if (fromExt !== toExt) {
        const confirmed = await askConfirm(
          plan.length === 1
            ? `You are changing the file extension from ${extensionLabel(fromExt)} to ${extensionLabel(toExt)}.\n\n“${item.entry.name}” → “${item.name}”\n\nPrograms may no longer open this file correctly.`
            : `“${item.entry.name}” → “${item.name}” changes the extension. Continue with remaining renames?`,
          "Change extension",
        );
        if (!confirmed) return;
      }
    }
    await api("/api/rename", { method: "POST", json: { path: item.entry.path, name: item.name } });
  }
  toast(plan.length === 1 ? "Renamed" : `Renamed ${plan.length} items`);
  invalidateFolderSizes();
  await load(state.path);
}

// ---- Earlier versions of a file (kept when OwnNAS saves over it) ----

const VERSION_REASONS = { edit: "Before an edit", upload: "Before an upload replaced it", sync: "Before a sync replaced it", restore: "Before a version was restored" };
let versionsPath = "";
/// The versions listed, newest first, for comparing them.
let versionsShown = [];

/// Files whose versions can be compared: text, and the words of documents.
const COMPARABLE_ICONS = new Set(["word", "spreadsheet", "csv", "presentation", "markdown", "text", "html", "css", "javascript", "json", "config", "script", "code", "email", "calendar", "subtitle", "log", "key"]);
const NOT_COMPARABLE = new Set(["pages", "numbers", "key", "keynote", "db", "sqlite", "sqlite3", "db3", "mdb", "p12", "pfx"]);

function isComparable(path) {
  const name = path.split("/").pop();
  const dot = name.lastIndexOf(".");
  if (dot <= 0) return true;
  const extension = name.slice(dot + 1).toLowerCase();
  if (NOT_COMPARABLE.has(extension)) return false;
  return extension === "pdf" || extension === "svg" || extension === "epub" || COMPARABLE_ICONS.has(ICON_BY_EXTENSION.get(extension));
}

async function openVersions(path) {
  versionsPath = path;
  $("versions-title").textContent = `Versions of “${path.split("/").pop()}”`;
  $("versions-status").textContent = "Loading…";
  $("versions-list").replaceChildren();
  $("versions-note").textContent = "";
  if (!$("versions-dialog").open) $("versions-dialog").showModal();
  const data = await api(`/api/versions?path=${encodeURIComponent(path)}`);
  const write = state.me && !state.me.readonly;
  const versions = data.versions || [];
  versionsShown = versions;
  const comparable = isComparable(path);
  $("versions-status").textContent = versions.length
    ? `${versions.length} earlier version${versions.length === 1 ? "" : "s"}, newest first.`
    : "No earlier versions yet. One is kept each time OwnNAS saves over this file: an editor saving it, or an upload or a sync replacing it.";
  $("versions-list").replaceChildren(...versions.map((version, index) => {
    const item = document.createElement("li");
    item.className = "version";
    const info = document.createElement("div");
    info.className = "version-info";
    const when = document.createElement("strong");
    when.textContent = formatDate(version.savedAt);
    const detail = document.createElement("span");
    detail.className = "muted";
    detail.textContent = `${VERSION_REASONS[version.reason] || "Before a change"}${version.by ? ` by ${version.by}` : ""} · ${formatSize(version.size, false)} · last changed ${formatDate(version.modified)}`;
    info.append(when, detail);
    const actions = document.createElement("div");
    actions.className = "version-actions";
    const link = (label, download) => {
      const anchor = document.createElement("a");
      anchor.className = "button";
      anchor.textContent = label;
      anchor.href = `/api/versions/file?id=${version.id}${download ? "&download=1" : ""}`;
      if (!download) anchor.target = "_blank";
      anchor.rel = "noopener";
      return anchor;
    };
    if (comparable) {
      // What the change after this version did: to the next newer version, or the file now.
      const changes = document.createElement("button");
      changes.type = "button";
      changes.textContent = "Changes";
      changes.title = index === 0 ? "What changed from this version to the file as it is now" : "What changed from this version to the next one";
      changes.dataset.versionCompare = version.id;
      changes.dataset.versionWith = index === 0 ? "current" : versions[index - 1].id;
      actions.append(changes);
    }
    actions.append(link("Open", false), link("Download", true));
    if (write) {
      const restore = document.createElement("button");
      restore.type = "button";
      restore.textContent = "Restore";
      restore.dataset.versionRestore = version.id;
      restore.dataset.versionWhen = formatDate(version.savedAt);
      const remove = document.createElement("button");
      remove.type = "button";
      remove.className = "danger";
      remove.textContent = "Delete";
      remove.dataset.versionDelete = version.id;
      actions.append(restore, remove);
    }
    item.append(info, actions);
    return item;
  }));
  const limits = data.limits || {};
  const total = data.total || {};
  $("versions-note").textContent = `Each file keeps up to ${limits.perFile} versions for ${limits.days} days; files over ${formatSize(limits.maxFile, false)} are not versioned. All versions together take ${formatSize(total.bytes || 0, false)} of the ${formatSize(limits.maxTotal, false)} allowed (the oldest go first). They are kept in OwnNAS's data folder, not in the library.`;
}

$("versions-list").addEventListener("click", async (event) => {
  const restore = event.target.closest("[data-version-restore]");
  const remove = event.target.closest("[data-version-delete]");
  const compare = event.target.closest("[data-version-compare]");
  try {
    if (compare) {
      $("versions-dialog").close();
      await openCompare(Number(compare.dataset.versionCompare), compare.dataset.versionWith);
    } else if (restore) {
      $("versions-dialog").close();
      const ok = await askConfirm(`Put back the version from ${restore.dataset.versionWhen}? The file as it is now is kept as a version too.`, "Restore");
      if (ok) {
        await api("/api/versions/restore", { method: "POST", json: { id: Number(restore.dataset.versionRestore) } });
        toast("Version restored");
        await load(state.path, { keepPreview: true });
      }
      await openVersions(versionsPath);
    } else if (remove) {
      $("versions-dialog").close();
      const ok = await askConfirm("Delete this version for good? The file itself is not changed.", "Delete");
      if (ok) {
        await api("/api/versions/delete", { method: "POST", json: { id: Number(remove.dataset.versionDelete) } });
        toast("Version deleted");
      }
      await openVersions(versionsPath);
    }
  } catch (err) {
    toast(err.message, true);
  }
});

// ---- Comparing versions: what changed, line by line, with the changed words marked ----

let compareLayout = "unified";
try {
  if (localStorage.getItem("ownnas-compare-layout") === "split") compareLayout = "split";
} catch {}
let compareShown = null;

async function openCompare(from, to) {
  const name = versionsPath.split("/").pop();
  $("compare-title").textContent = `What changed in “${name}”`;
  const option = (value, label) => {
    const element = document.createElement("option");
    element.value = String(value);
    element.textContent = label;
    return element;
  };
  // Oldest first, as a change reads.
  const oldestFirst = [...versionsShown].reverse();
  $("compare-from").replaceChildren(...oldestFirst.map((v) => option(v.id, formatDate(v.savedAt))));
  $("compare-to").replaceChildren(...oldestFirst.map((v) => option(v.id, formatDate(v.savedAt))), option("current", "Now"));
  $("compare-from").value = String(from);
  $("compare-to").value = String(to);
  syncCompareLayout();
  if (!$("compare-dialog").open) $("compare-dialog").showModal();
  await showCompare();
}

function syncCompareLayout() {
  for (const button of document.querySelectorAll("[data-compare-layout]")) button.setAttribute("aria-pressed", String(button.dataset.compareLayout === compareLayout));
}

async function showCompare() {
  const from = $("compare-from").value;
  const to = $("compare-to").value;
  const summary = $("compare-summary");
  const body = $("compare-body");
  if (from === to) {
    summary.textContent = "Choose two different versions.";
    body.replaceChildren();
    return;
  }
  summary.textContent = "Comparing…";
  body.replaceChildren();
  compareDiff = null;
  const asked = `${from}:${to}`;
  compareShown = asked;
  try {
    const diff = await api(`/api/versions/compare?id=${encodeURIComponent(from)}&with=${encodeURIComponent(to)}`);
    if (compareShown !== asked) return;
    renderCompare(diff);
  } catch (err) {
    if (compareShown === asked) summary.textContent = err.message;
  }
}

function renderCompare(diff) {
  compareDiff = diff;
  // A phone has no room for two columns.
  const layout = window.matchMedia("(max-width: 700px)").matches ? "unified" : compareLayout;
  const summary = $("compare-summary");
  const body = $("compare-body");
  if (diff.identical) {
    summary.textContent = diff.note || "No changes: the text is the same.";
    body.replaceChildren();
    return;
  }
  const document_ = isDocumentName(versionsPath);
  const unit = document_ ? ["paragraph", "paragraphs"] : ["line", "lines"];
  const count = (n) => `${n.toLocaleString()} ${n === 1 ? unit[0] : unit[1]}`;
  const added = Object.assign(document.createElement("span"), { className: "added", textContent: `${count(diff.added)} added` });
  const removed = Object.assign(document.createElement("span"), { className: "removed", textContent: `${count(diff.removed)} removed` });
  summary.replaceChildren(added, ", ", removed, diff.truncated ? ". Only the first changes are shown." : ".", document_ ? " Documents are compared by their words, a paragraph to a line." : "");
  const table = document.createElement("table");
  table.className = `diff-table${layout === "split" ? " is-split" : ""}${document_ ? " is-document" : ""}`;
  // Fixed widths: with a fixed layout, the first row (a heading across them all) would set them.
  const columns = document.createElement("colgroup");
  for (const kind of layout === "split" ? ["num", "sign", "text", "num", "sign", "text"] : ["num", "num", "sign", "text"]) {
    columns.append(Object.assign(document.createElement("col"), { className: kind }));
  }
  table.append(columns);
  const tbody = document.createElement("tbody");
  const text = (line) => {
    const cell = document.createElement("td");
    cell.className = "text";
    if (!line) return cell;
    for (const [changed, piece] of line.parts) {
      if (changed) cell.append(Object.assign(document.createElement("mark"), { textContent: piece }));
      else cell.append(piece);
    }
    if (!line.parts.length) cell.append("\u200b");
    return cell;
  };
  const num = (value) => Object.assign(document.createElement("td"), { className: "num", textContent: value ?? "" });
  const sign = (kind) => Object.assign(document.createElement("td"), { className: "sign", textContent: kind === "add" ? "+" : kind === "del" ? "−" : "" });
  for (const hunk of diff.hunks) {
    const head = document.createElement("tr");
    head.className = "hunk";
    const label = Object.assign(document.createElement("td"), { colSpan: layout === "split" ? 6 : 4, textContent: `${document_ ? "Paragraph" : "Line"} ${hunk.newStart.toLocaleString()}` });
    head.append(label);
    tbody.append(head);
    if (layout === "unified") {
      for (const line of hunk.lines) {
        const row = document.createElement("tr");
        if (line.kind !== "same") row.className = line.kind;
        row.append(num(line.old), num(line.new), sign(line.kind), text(line));
        tbody.append(row);
      }
      continue;
    }
    // Side by side: what went beside what came in its place.
    let i = 0;
    const lines = hunk.lines;
    while (i < lines.length) {
      if (lines[i].kind === "same") {
        const row = document.createElement("tr");
        row.append(num(lines[i].old), sign(""), text(lines[i]), num(lines[i].new), sign(""), text(lines[i]));
        tbody.append(row);
        i += 1;
        continue;
      }
      const dels = [];
      const adds = [];
      while (i < lines.length && lines[i].kind === "del") dels.push(lines[i++]);
      while (i < lines.length && lines[i].kind === "add") adds.push(lines[i++]);
      for (let k = 0; k < Math.max(dels.length, adds.length); k++) {
        const left = dels[k];
        const right = adds[k];
        const row = document.createElement("tr");
        const cells = [num(left?.old), sign(left ? "del" : ""), text(left), num(right?.new), sign(right ? "add" : ""), text(right)];
        for (const cell of cells.slice(0, 3)) cell.classList.add(left ? "del" : "empty");
        for (const cell of cells.slice(3)) cell.classList.add(right ? "add" : "empty");
        row.append(...cells);
        tbody.append(row);
      }
    }
  }
  table.append(tbody);
  body.replaceChildren(table);
  body.scrollTop = 0;
}

/// The last comparison shown, drawn again when the layout changes.
let compareDiff = null;

function isDocumentName(path) {
  const extension = path.split(".").pop().toLowerCase();
  return extension === "pdf" || extension === "epub" || ["word", "spreadsheet", "presentation", "email"].includes(ICON_BY_EXTENSION.get(extension));
}

$("compare-from").addEventListener("change", () => showCompare());
$("compare-to").addEventListener("change", () => showCompare());
$("compare-back").addEventListener("click", () => {
  $("compare-dialog").close();
  openVersions(versionsPath).catch((err) => toast(err.message, true));
});
for (const button of document.querySelectorAll("[data-compare-layout]")) {
  button.addEventListener("click", () => {
    compareLayout = button.dataset.compareLayout;
    try {
      localStorage.setItem("ownnas-compare-layout", compareLayout);
    } catch {}
    syncCompareLayout();
    if (compareDiff && !compareDiff.identical) renderCompare(compareDiff);
  });
}

let duplicateGroups = [];

/// `folder` is the one to look in (the one shown unless given).
async function openDuplicatesFinder(folder = state.path) {
  const dialog = $("duplicates-dialog");
  $("duplicates-status").textContent = folder === state.path ? "Scanning this folder and subfolders…" : `Scanning “${folder.split("/").pop()}” and its subfolders…`;
  $("duplicates-results").innerHTML = "";
  $("duplicates-bar").hidden = true;
  $("duplicates-trash").hidden = true;
  duplicateGroups = [];
  dialog.showModal();
  const id = `dupes-${++jobState.seq}`;
  const controller = new AbortController();
  upsertJob(id, {
    title: "Duplicate scan",
    detail: "Comparing sizes and contents…",
    percent: null,
    cancelable: true,
    onCancel: () => controller.abort(),
  });
  try {
    const data = await api(`/api/duplicates?path=${encodeURIComponent(folder)}`, {
      signal: controller.signal,
    });
    removeJob(id);
    duplicateGroups = data.groups || [];
    if (!duplicateGroups.length) {
      $("duplicates-status").textContent = "No duplicates found under this folder.";
      return;
    }
    const copies = duplicateGroups.reduce((sum, group) => sum + group.copies.length - 1, 0);
    const more = data.truncated ? (data.indexed ? " Only the biggest are listed: remove these and look again for more." : " The search index is still being built, so only part of the folder was compared.") : "";
    $("duplicates-status").textContent = `${duplicateGroups.length.toLocaleString()} file${duplicateGroups.length === 1 ? "" : "s"} with ${copies.toLocaleString()} extra cop${copies === 1 ? "y" : "ies"}, taking ${formatSize(data.wasted || 0, false)} (same contents, compared byte for byte by SHA-256).${more}`;
    $("duplicates-bar").hidden = !(state.me && !state.me.readonly);
    renderDuplicates();
  } catch (err) {
    removeJob(id);
    if (isCancelError(err)) {
      $("duplicates-status").textContent = "Scan cancelled.";
      toast("Duplicate scan cancelled");
      return;
    }
    $("duplicates-status").textContent = err.message || "Scan failed";
    throw err;
  }
}

/// Which copy a rule keeps.
function keptCopy(copies, rule) {
  const depth = (path) => path.split("/").length;
  const sorted = [...copies].sort((a, b) => {
    if (rule === "oldest") return a.modified - b.modified || a.path.localeCompare(b.path);
    if (rule === "newest") return b.modified - a.modified || a.path.localeCompare(b.path);
    if (rule === "shortest") return depth(a.path) - depth(b.path) || a.path.length - b.path.length || a.path.localeCompare(b.path);
    return a.path.localeCompare(b.path);
  });
  return sorted[0].path;
}

function renderDuplicates() {
  const write = state.me && !state.me.readonly;
  const rule = $("duplicates-keep").value;
  $("duplicates-results").innerHTML = duplicateGroups.map((group, groupIndex) => {
    const keep = keptCopy(group.copies, rule);
    return `<section class="dup-group" data-group="${groupIndex}">
      <div class="dup-group-meta">${formatSize(group.size || 0, false)} · ${group.copies.length} copies · ${esc((group.sha256 || "").slice(0, 12))}…</div>
      <ul>${group.copies.map((copy) => `<li>
        ${write ? `<input type="checkbox" class="dup-remove" data-dup-path="${esc(copy.path)}" aria-label="Move to the Trash" ${copy.path === keep ? "" : "checked"}>` : ""}
        <button type="button" class="dup-path" data-dup-open="${esc(copy.path)}">${esc(copy.path)}</button>
        <span class="muted dup-date">${esc(formatDateShort(copy.modified))}</span>
        <span class="dup-fate"></span>
      </li>`).join("")}</ul>
    </section>`;
  }).join("");
  syncDuplicateChoices();
}

/// Labels each copy kept or going, never letting a group lose every copy, and sums it up.
function syncDuplicateChoices(changed) {
  let count = 0;
  let bytes = 0;
  for (const section of $("duplicates-results").querySelectorAll(".dup-group")) {
    const group = duplicateGroups[Number(section.dataset.group)];
    const boxes = [...section.querySelectorAll(".dup-remove")];
    if (boxes.length && boxes.every((box) => box.checked)) {
      // Every copy ticked: the one just ticked (or the first) stays.
      const keep = boxes.includes(changed) ? changed : boxes[0];
      keep.checked = false;
      if (changed) toast("At least one copy is always kept", true);
    }
    for (const box of boxes) {
      const fate = box.closest("li").querySelector(".dup-fate");
      fate.textContent = box.checked ? "to the Trash" : "keep";
      fate.className = `dup-fate ${box.checked ? "dup-going" : "dup-kept"}`;
      if (box.checked) {
        count += 1;
        bytes += group.size;
      }
    }
  }
  const button = $("duplicates-trash");
  button.hidden = !count;
  button.textContent = `Move ${count.toLocaleString()} cop${count === 1 ? "y" : "ies"} to the Trash (${formatSize(bytes, false)})`;
}

$("duplicates-keep").addEventListener("change", () => renderDuplicates());

$("duplicates-trash").addEventListener("click", async () => {
  const groups = [];
  for (const section of $("duplicates-results").querySelectorAll(".dup-group")) {
    const group = duplicateGroups[Number(section.dataset.group)];
    const boxes = [...section.querySelectorAll(".dup-remove")];
    const remove = boxes.filter((box) => box.checked).map((box) => box.dataset.dupPath);
    const keep = boxes.filter((box) => !box.checked).map((box) => box.dataset.dupPath);
    if (remove.length && keep.length) groups.push({ sha256: group.sha256, keep, remove });
  }
  const count = groups.reduce((sum, group) => sum + group.remove.length, 0);
  if (!count) return;
  $("duplicates-dialog").close();
  if (!await askConfirm(`Move ${count.toLocaleString()} duplicate cop${count === 1 ? "y" : "ies"} to the Trash? One copy of each file is kept, and each one is checked again before it goes.`, "Move to Trash")) {
    $("duplicates-dialog").showModal();
    return;
  }
  try {
    const result = await api("/api/duplicates/trash", { method: "POST", json: { groups } });
    const skipped = result.skipped || [];
    toast(`Moved ${result.trashed.toLocaleString()} cop${result.trashed === 1 ? "y" : "ies"} to the Trash, freeing ${formatSize(result.freed || 0, false)}${skipped.length ? `; ${skipped.length} left where they were (changed since)` : ""}`);
    invalidateFolderSizes();
    await load(state.path);
  } catch (err) {
    toast(err.message, true);
  }
});

$("duplicates-results").addEventListener("change", (event) => {
  const box = event.target.closest(".dup-remove");
  if (box) syncDuplicateChoices(box);
});

$("duplicates-results").addEventListener("click", async (event) => {
  const openBtn = event.target.closest("[data-dup-open]");
  if (!openBtn) return;
  const path = openBtn.dataset.dupOpen;
  const parent = path.includes("/") ? path.slice(0, path.lastIndexOf("/")) : "";
  $("duplicates-dialog").close();
  try {
    if (state.path !== parent) await go(parent);
    const entry = findEntry(path);
    if (entry) await openEntry(entry);
    else await openEntry({ path, name: path.split("/").pop(), dir: false, size: 0, modified: 0, kind: "file" });
  } catch (err) {
    toast(err.message, true);
  }
});

function focusSearch() {
  const input = $("search");
  input.focus();
  input.select();
}

function resetSearch() {
  state.filter = "";
  $("search").value = "";
  setSizeRange({ min: null, max: null });
  setFormats([]);
  clearDeepSearch();
}

function clearDeepSearch() {
  state.searchHits = [];
  showAskMode(false);
  const panel = $("search-panel");
  if (panel) panel.hidden = true;
  const box = $("search-results");
  if (box) { box.innerHTML = ""; observeModelThumbnails(box); }
  if (state.searchController) {
    state.searchController.abort();
    state.searchController = null;
  }
}

function syncSearchHint() {
  const hint = $("search-hint");
  if (!hint) return;
  const ocr = !!(state.me && state.me.ocr);
  hint.innerHTML = ocr
    ? `Searching this folder and below for partial file and folder names, folder descriptions, tags, and text in documents (including PDFs and OCR’d images). Press Enter. Use <code>tag:family</code> for an exact tag, <code>size:&gt;100MB</code> or <code>size:10MB..1GB</code> for files by size, <code>ext:pdf</code> or <code>ext:jpg,png</code> for files by format.`
    : `Searching this folder and below for partial file and folder names, folder descriptions, tags, and text in documents (including PDFs). Install <code>tesseract</code> for image OCR (<button type="button" class="link-button" data-open-helpers>check what is installed</button>). Press Enter. Use <code>tag:family</code> for an exact tag, <code>size:&gt;100MB</code> or <code>size:10MB..1GB</code> for files by size, <code>ext:pdf</code> or <code>ext:jpg,png</code> for files by format.`;
}

$("search-hint").addEventListener("click", (event) => {
  if (!event.target.closest("[data-open-helpers]")) return;
  openSettings("indexing");
  setTimeout(() => $("helpers-heading").scrollIntoView({ block: "start", behavior: "smooth" }), 50);
});

let searchAbort = null;

function openTagSearch(tag) {
  state.filter = `tag:${tag}`;
  $("search").value = state.filter;
  renderFiles();
  focusSearch();
  runDeepSearch().catch((err) => toast(err.message, true));
}

async function runDeepSearch() {
  const q = ($("search").value || "").trim();
  state.filter = q;
  const size = state.sizeRange;
  if (!q && !sizeRangeSet(size) && !state.formats.length) {
    clearDeepSearch();
    toast("Type something to search", true);
    return;
  }
  if (state.searchController) state.searchController.abort();
  const controller = new AbortController();
  state.searchController = controller;
  const panel = $("search-panel");
  const box = $("search-results");
  panel.hidden = false;
  showAskMode(false);
  syncSearchHint();
  box.replaceChildren(loadingStatus("Searching…"));
  try {
    let url = `/api/search?path=${encodeURIComponent(state.path)}&q=${encodeURIComponent(q)}`;
    if (size.min != null) url += `&min_size=${size.min}`;
    if (size.max != null) url += `&max_size=${size.max}`;
    if (state.formats.length) url += `&ext=${encodeURIComponent(state.formats.join(","))}`;
    state.meaningHits = [];
    const data = await api(url, { signal: controller.signal });
    if (state.searchController !== controller) return;
    state.searchHits = data.hits || [];
    renderSearchHits();
    // Words only (a size or format narrows by what files are, not what they say).
    const words = parseSearchTerms(q).words || q;
    if (words.trim() && !sizeRangeSet(size) && !state.formats.length && !state.meaningOff) {
      api(`/api/search/meaning?path=${encodeURIComponent(state.path)}&q=${encodeURIComponent(words)}`, { signal: controller.signal })
        .then((answer) => {
          if (answer.off) { state.meaningOff = true; return; }
          if (state.searchController !== null && state.searchController !== controller) return;
          state.meaningHits = answer.hits || [];
          if (state.meaningHits.length) renderSearchHits();
        })
        .catch(() => {});
    }
  } catch (err) {
    if (state.searchController !== controller) return;
    if (isCancelError(err)) {
      box.innerHTML = `<span class="search-message muted">Search cancelled</span>`;
      return;
    }
    box.innerHTML = `<span class="search-message muted">${esc(err.message || "Search failed")}</span>`;
    throw err;
  } finally {
    if (state.searchController === controller) state.searchController = null;
  }
}

/// The search's hits in the order the results' Sort asks for ("Best match": as the server gave
/// them, which for a search by size is the largest first).
function sortedSearchHits() {
  const hits = [...state.searchHits];
  const order = $("search-sort").value;
  const byName = (a, b) => (a.name || a.path).localeCompare(b.name || b.path, undefined, { numeric: true, sensitivity: "base" });
  if (order === "size-desc") hits.sort((a, b) => (b.size || 0) - (a.size || 0) || byName(a, b));
  else if (order === "size-asc") hits.sort((a, b) => (a.size || 0) - (b.size || 0) || byName(a, b));
  else if (order === "name") hits.sort(byName);
  else if (order === "modified") hits.sort((a, b) => (b.modified || 0) - (a.modified || 0) || byName(a, b));
  return hits;
}

function renderSearchHits() {
  const box = $("search-results");
  const hits = sortedSearchHits();
  // Documents close in meaning that the words did not find, below them.
  const found = new Set(hits.map((hit) => hit.path));
  const meaning = (state.meaningHits || []).filter((hit) => !found.has(hit.path));
  const close = meaning.length ? `<div class="search-meaning-head muted" title="Documents whose text is about what you searched for, though they may not have its words (Settings → Indexing → Ask)">Close in meaning</div>${meaning.map(searchHitCard).join("")}` : "";
  box.innerHTML = (hits.length
    ? hits.map(searchHitCard).join("")
    : `<span class="search-message muted">${nothingFound()} under this folder</span>`) + close;
  observeModelThumbnails(box);
  box.querySelectorAll("img").forEach((img) => {
    img.addEventListener("load", () => img.classList.add("loaded"));
    img.addEventListener("error", () => img.remove());
    if (img.complete && img.naturalWidth) img.classList.add("loaded");
  });
}

function searchHitCard(hit) {
      const kind = hit.dir ? "folder" : (hit.kind || "file");
      const name = hit.name || hit.path.split("/").pop();
      const folder = parentPath(hit.path);
      const extras = [];
      if (hit.matchedTag) extras.push(`<span class="tag-chip mini">#${esc(hit.matchedTag)}</span>`);
      if (hit.description) extras.push(`<span class="search-hit-description${hit.matchedDescription ? " matched" : ""}" title="${esc(hit.description)}">${esc(hit.description)}</span>`);
      if (hit.matchedContent) extras.push(`<span class="search-hit-snippet" title="${esc(hit.matchedContent)}">${esc(hit.matchedContent)}</span>`);
      const model = kind === "model3d" ? `<span class="model-thumbnail" data-model-path="${esc(hit.path)}" data-model-name="${esc(name)}" data-model-modified="${hit.modified || 0}" data-model-size="${hit.size || 0}"><span class="glyph kind-model3d" aria-hidden="true">${typeIcon("model3d")}</span></span>` : "";
      const image = !hit.dir && (kind === "image" || kind === "video" || kind === "svg")
        ? `<img alt="" loading="lazy" src="${kind === "svg" ? "/api/raw" : "/api/thumb"}?path=${encodeURIComponent(hit.path)}">`
        : "";
      const where = folder || (state.me && state.me.rootName) || "Library";
      const size = hit.dir ? "" : `<span class="search-hit-path search-hit-size">${esc(formatSize(hit.size || 0))}</span>`;
      return `<div class="search-hit-card"><button class="search-hit" type="button" data-hit="${esc(hit.path)}" data-dir="${hit.dir ? "1" : "0"}" title="${esc(hit.path)}">
        <span class="search-hit-thumb"><span class="glyph kind-${esc(kind)}" aria-hidden="true">${entryIcon({ ...hit, name, kind })}</span>${image}${model}</span>
        <span class="search-hit-details">
          <span class="search-hit-name">${esc(name)}</span>
          <span class="search-hit-path">${esc(where)}</span>
          ${size}
          ${extras.join("")}
        </span>
      </button><button class="search-hit-folder" type="button" data-hit-folder="${esc(hit.path)}" title="Open the containing folder (${esc(where)})" aria-label="Open the folder containing ${esc(name)}"><svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true"><path d="${ICON_FOLDER}" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"/></svg></button></div>`;
}

function nothingFound() {
  const terms = parseSearchTerms(state.filter);
  const sized = sizeRangeSet(sizeRangeAnd(terms.size, state.sizeRange));
  if (terms.formats.length || state.formats.length) return sized ? "No files of that format and size" : "No matching files of that format";
  return sized ? "No files of that size" : "No matches";
}

$("search-sort").addEventListener("change", () => renderSearchHits());

/// Sets the size filter's range (bytes, null for an open end) and shows it on its button.
function setSizeRange(range) {
  state.sizeRange = { min: range.min ?? null, max: range.max ?? null };
  const button = $("size-filter-btn");
  const set = sizeRangeSet(state.sizeRange);
  button.textContent = sizeRangeLabel(state.sizeRange);
  button.classList.toggle("active", set);
  button.title = set ? `Files of ${sizeRangeLabel(state.sizeRange)} (change or clear)` : "Find files by size";
}

/// Shows a size in the filter's box in the largest unit it is a whole (or tenth) of.
function fillSizeField(input, unitSelect, bytes, fallbackUnit) {
  if (bytes == null) {
    input.value = "";
    unitSelect.value = fallbackUnit;
    return;
  }
  const units = [1073741824, 1048576, 1024];
  const unit = units.find((u) => bytes >= u && Math.abs(bytes / u * 10 - Math.round(bytes / u * 10)) < 1e-6) || 1024;
  unitSelect.value = String(unit);
  input.value = String(Math.round(bytes / unit * 100) / 100);
}

function openSizeFilter(open) {
  const panel = $("size-filter");
  panel.hidden = !open;
  $("size-filter-btn").setAttribute("aria-expanded", open ? "true" : "false");
  if (!open) return;
  fillSizeField($("size-min"), $("size-min-unit"), state.sizeRange.min, "1048576");
  fillSizeField($("size-max"), $("size-max-unit"), state.sizeRange.max, "1073741824");
  $("size-min").focus();
}

function applySizeFilter() {
  const read = (input, unitSelect) => {
    const text = input.value.trim();
    if (!text) return null;
    const value = Number(text);
    if (!Number.isFinite(value) || value < 0) throw new Error("Enter a size of 0 or more");
    return Math.round(value * Number(unitSelect.value));
  };
  let range;
  try {
    range = { min: read($("size-min"), $("size-min-unit")), max: read($("size-max"), $("size-max-unit")) };
  } catch (err) {
    toast(err.message, true);
    return;
  }
  if (range.min != null && range.max != null && range.min > range.max) {
    toast("The smallest size is above the largest", true);
    return;
  }
  setSizeRange(range);
  openSizeFilter(false);
  renderFiles();
  if (sizeRangeSet(state.sizeRange) || state.formats.length || ($("search").value || "").trim()) runDeepSearch().catch((err) => toast(err.message, true));
  else clearDeepSearch();
}

$("size-filter-btn").addEventListener("click", () => openSizeFilter($("size-filter").hidden));
$("size-filter-apply").addEventListener("click", applySizeFilter);
$("size-filter-clear").addEventListener("click", () => {
  $("size-min").value = "";
  $("size-max").value = "";
  applySizeFilter();
});
$("size-filter").addEventListener("keydown", (event) => {
  if (event.key === "Enter") {
    event.preventDefault();
    applySizeFilter();
  } else if (event.key === "Escape") {
    event.preventDefault();
    event.stopPropagation();
    openSizeFilter(false);
    $("size-filter-btn").focus();
  }
});
/// The Format filter's quick picks: what people call a kind of file, and its extensions.
const FORMAT_PICKS = [
  ["Photos", "jpg jpeg png heic heif webp gif tif tiff bmp avif dng cr2 cr3 nef arw raf orf rw2"],
  ["Videos", "mp4 mov m4v mkv avi webm mpg mpeg wmv 3gp mts m2ts"],
  ["Music", "mp3 m4a flac wav ogg opus aac wma aif aiff"],
  ["PDF", "pdf"],
  ["Documents", "doc docx odt rtf pages txt md markdown"],
  ["Spreadsheets", "xls xlsx ods csv numbers"],
  ["Presentations", "ppt pptx odp key"],
  ["Archives", "zip rar 7z tar gz tgz bz2 xz"],
  ["3D and CAD", "stl obj 3mf step stp iges igs dxf dwg glb gltf ply"],
].map(([name, list]) => ({ name, list: list.split(" ") }));

/// How the filter's button shows formats: a pick's name, or the first extensions.
function formatsLabel(formats) {
  if (!formats.length) return "Format";
  const pick = FORMAT_PICKS.find(({ list }) => list.length === formats.length && list.every((ext) => formats.includes(ext)));
  if (pick) return pick.name;
  // jpg and jpeg are one format: named once.
  const named = formats.filter((ext) => !SAME_FORMAT.some((same) => same[1] === ext && formats.includes(same[0])));
  const shown = named.slice(0, 2).map((ext) => ext.toUpperCase()).join(", ");
  return named.length > 2 ? `${shown} +${named.length - 2}` : shown;
}

function setFormats(formats) {
  state.formats = formats;
  const button = $("format-filter-btn");
  button.textContent = formatsLabel(formats);
  button.classList.toggle("active", formats.length > 0);
  button.title = formats.length ? `Only ${formats.join(", ")} (change or clear)` : "Find files by format";
}

/// The picks, pressed when everything in them is in the box, and the formats in this folder.
function paintFormatPicks() {
  const chosen = readFormats($("format-input").value) || [];
  const button = ({ name, list }) => `<button type="button" data-formats="${esc(list.join(" "))}" aria-pressed="${list.every((ext) => chosen.includes(ext))}">${esc(name)}</button>`;
  $("format-picks").innerHTML = FORMAT_PICKS.map(button).join("");
  const counts = new Map();
  for (const entry of state.entries) {
    const ext = entry.dir ? "" : (/[^.]\.([a-z0-9]{1,8})$/i.exec(entry.name)?.[1] || "").toLowerCase();
    const list = ext && readFormats(ext);
    if (list) counts.set(list[0], (counts.get(list[0]) || 0) + 1);
  }
  const here = [...counts].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0])).slice(0, 8);
  $("format-here").hidden = !here.length;
  $("format-here").innerHTML = `<span class="muted">In this folder</span>${here.map(([ext]) => button({ name: ext.toUpperCase(), list: readFormats(ext) })).join("")}`;
}

function openFormatFilter(open) {
  $("format-filter").hidden = !open;
  $("format-filter-btn").setAttribute("aria-expanded", open ? "true" : "false");
  if (!open) return;
  $("format-input").value = state.formats.join(", ");
  paintFormatPicks();
  $("format-input").focus();
}

function applyFormatFilter() {
  const formats = readFormats($("format-input").value);
  if (!formats) {
    toast("Write extensions, such as pdf or jpg, png", true);
    return;
  }
  setFormats(formats);
  openFormatFilter(false);
  renderFiles();
  if (formats.length || sizeRangeSet(state.sizeRange) || ($("search").value || "").trim()) runDeepSearch().catch((err) => toast(err.message, true));
  else clearDeepSearch();
}

$("format-filter-btn").addEventListener("click", () => openFormatFilter($("format-filter").hidden));
$("format-filter-apply").addEventListener("click", applyFormatFilter);
$("format-filter-clear").addEventListener("click", () => {
  $("format-input").value = "";
  applyFormatFilter();
});
$("format-input").addEventListener("input", paintFormatPicks);
$("format-filter").addEventListener("click", (event) => {
  const pick = event.target.closest("[data-formats]");
  if (!pick) return;
  const list = pick.dataset.formats.split(" ");
  const chosen = readFormats($("format-input").value) || [];
  const next = pick.getAttribute("aria-pressed") === "true" ? chosen.filter((ext) => !list.includes(ext)) : [...new Set([...chosen, ...list])];
  $("format-input").value = next.join(", ");
  paintFormatPicks();
  $("format-filter").querySelector(`[data-formats="${pick.dataset.formats}"]`)?.focus();
});
$("format-filter").addEventListener("keydown", (event) => {
  if (event.key === "Enter" && event.target === $("format-input")) {
    event.preventDefault();
    applyFormatFilter();
  } else if (event.key === "Escape") {
    event.preventDefault();
    event.stopPropagation();
    openFormatFilter(false);
    $("format-filter-btn").focus();
  }
});
document.addEventListener("pointerdown", (event) => {
  if ($("format-filter").hidden || event.target.closest("#format-filter, #format-filter-btn")) return;
  openFormatFilter(false);
});

document.addEventListener("pointerdown", (event) => {
  if ($("size-filter").hidden || event.target.closest("#size-filter, #size-filter-btn")) return;
  openSizeFilter(false);
});

$("search-results").addEventListener("click", (event) => {
  // The folder a match is in, with the match selected there.
  const folderButton = event.target.closest("[data-hit-folder]");
  if (folderButton) {
    const path = folderButton.dataset.hitFolder;
    resetSearch();
    renderFiles();
    state.reveal = path;
    // Reloaded even when it is the folder shown, so the selection is made once it is listed.
    go(parentPath(path)).catch((err) => toast(err.message, true));
    return;
  }
  const button = event.target.closest("[data-hit]");
  if (!button) return;
  const hit = state.searchHits.find((hit) => hit.path === button.dataset.hit);
  if (!hit) return;
  resetSearch();
  renderFiles();
  if (hit.dir) go(hit.path).catch((err) => toast(err.message, true));
  else openEntry({ ...hit, size: hit.size || 0, modified: hit.modified || 0 }).catch((err) => toast(err.message, true));
});

$("activity-btn").addEventListener("click", async () => {
  try {
    const data = await api("/api/activity");
    const events = data.events || [];
    $("activity-list").innerHTML = events.length
      ? events.map((item) => `<li><span>${esc(item.username)} ${esc(item.action)} ${esc(item.detail)}</span><span class="muted">${esc(formatDate(item.createdAt))}</span></li>`).join("")
      : `<li>No activity yet</li>`;
    $("activity-dialog").showModal();
  } catch (err) {
    toast(err.message, true);
  }
});

function blobToBase64(blob) {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      const result = String(reader.result || "");
      const comma = result.indexOf(",");
      resolve(comma >= 0 ? result.slice(comma + 1) : result);
    };
    reader.onerror = () => reject(new Error("Could not read image data"));
    reader.readAsDataURL(blob);
  });
}

function loadImageElement(url) {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error("Could not load image"));
    img.src = url;
  });
}

async function openImageEditor(entry) {
  if (!entry || entry.kind !== "image") return;
  const body = $("preview-body");
  const sourceUrl = `/api/raw?path=${encodeURIComponent(entry.path)}&t=${Date.now()}`;
  body.innerHTML = `<div class="image-editor"><p class="muted">Loading editor…</p></div>`;
  const img = await loadImageElement(sourceUrl);
  const editor = {
    rotation: 0,
    crop: null,
    dragging: false,
    start: null,
    source: img,
  };
  body.innerHTML = `
    <div class="image-editor" data-image-editor="1">
      <div class="image-editor-toolbar">
        <button type="button" data-img="rotate">Rotate 90°</button>
        <button type="button" data-img="reset-crop">Clear crop</button>
        <button type="button" data-img="cancel">Cancel</button>
        <button type="button" data-img="save">Save</button>
      </div>
      <p class="muted">Drag on the image to set a crop. Save overwrites the file.</p>
      <div class="image-editor-stage">
        <canvas></canvas>
        <div class="crop-rect" hidden></div>
      </div>
    </div>`;
  const canvas = body.querySelector("canvas");
  const stage = body.querySelector(".image-editor-stage");
  const cropEl = body.querySelector(".crop-rect");
  const ctx = canvas.getContext("2d");

  function draw() {
    const rad = (editor.rotation % 360) * Math.PI / 180;
    const swapped = editor.rotation % 180 !== 0;
    const w = swapped ? img.naturalHeight : img.naturalWidth;
    const h = swapped ? img.naturalWidth : img.naturalHeight;
    canvas.width = w;
    canvas.height = h;
    ctx.save();
    ctx.translate(w / 2, h / 2);
    ctx.rotate(rad);
    ctx.drawImage(img, -img.naturalWidth / 2, -img.naturalHeight / 2);
    ctx.restore();
    updateCropOverlay();
  }

  function canvasPoint(event) {
    const rect = canvas.getBoundingClientRect();
    const x = ((event.clientX - rect.left) / rect.width) * canvas.width;
    const y = ((event.clientY - rect.top) / rect.height) * canvas.height;
    return {
      x: Math.max(0, Math.min(canvas.width, x)),
      y: Math.max(0, Math.min(canvas.height, y)),
    };
  }

  function updateCropOverlay() {
    if (!editor.crop) {
      cropEl.hidden = true;
      return;
    }
    const rect = canvas.getBoundingClientRect();
    const stageRect = stage.getBoundingClientRect();
    const scaleX = rect.width / canvas.width;
    const scaleY = rect.height / canvas.height;
    const left = rect.left - stageRect.left + editor.crop.x * scaleX;
    const top = rect.top - stageRect.top + editor.crop.y * scaleY;
    cropEl.hidden = false;
    cropEl.style.left = `${left}px`;
    cropEl.style.top = `${top}px`;
    cropEl.style.width = `${Math.max(1, editor.crop.w) * scaleX}px`;
    cropEl.style.height = `${Math.max(1, editor.crop.h) * scaleY}px`;
  }

  draw();

  stage.addEventListener("pointerdown", (event) => {
    if (event.target !== canvas && event.target !== stage) return;
    editor.dragging = true;
    editor.start = canvasPoint(event);
    editor.crop = { x: editor.start.x, y: editor.start.y, w: 0, h: 0 };
    stage.setPointerCapture(event.pointerId);
    updateCropOverlay();
  });
  stage.addEventListener("pointermove", (event) => {
    if (!editor.dragging || !editor.start) return;
    const point = canvasPoint(event);
    const x = Math.min(editor.start.x, point.x);
    const y = Math.min(editor.start.y, point.y);
    const w = Math.abs(point.x - editor.start.x);
    const h = Math.abs(point.y - editor.start.y);
    editor.crop = { x, y, w, h };
    updateCropOverlay();
  });
  stage.addEventListener("pointerup", () => {
    editor.dragging = false;
    if (editor.crop && (editor.crop.w < 2 || editor.crop.h < 2)) editor.crop = null;
    updateCropOverlay();
  });
  window.addEventListener("resize", updateCropOverlay);

  body.querySelector("[data-img='rotate']").addEventListener("click", () => {
    editor.rotation = (editor.rotation + 90) % 360;
    editor.crop = null;
    draw();
  });
  body.querySelector("[data-img='reset-crop']").addEventListener("click", () => {
    editor.crop = null;
    updateCropOverlay();
  });
  body.querySelector("[data-img='cancel']").addEventListener("click", () => {
    window.removeEventListener("resize", updateCropOverlay);
    openEntry(entry).catch((err) => toast(err.message, true));
  });
  body.querySelector("[data-img='save']").addEventListener("click", async () => {
    try {
      const out = document.createElement("canvas");
      const crop = editor.crop && editor.crop.w >= 2 && editor.crop.h >= 2
        ? editor.crop
        : { x: 0, y: 0, w: canvas.width, h: canvas.height };
      out.width = Math.max(1, Math.round(crop.w));
      out.height = Math.max(1, Math.round(crop.h));
      out.getContext("2d").drawImage(
        canvas,
        crop.x, crop.y, crop.w, crop.h,
        0, 0, out.width, out.height,
      );
      const ext = fileExtension(entry.name);
      const mime = ext === "jpg" || ext === "jpeg" ? "image/jpeg"
        : ext === "webp" ? "image/webp"
        : "image/png";
      const quality = mime === "image/jpeg" ? 0.92 : undefined;
      const blob = await new Promise((resolve, reject) => {
        out.toBlob((value) => (value ? resolve(value) : reject(new Error("Could not encode image"))), mime, quality);
      });
      const data = await blobToBase64(blob);
      await api("/api/write-image", { method: "POST", json: { path: entry.path, data } });
      toast("Image saved");
      window.removeEventListener("resize", updateCropOverlay);
      invalidateFolderSizes();
      await load(state.path);
      const refreshed = findEntry(entry.path) || { ...entry, modified: Date.now() / 1000 };
      await openEntry(refreshed);
    } catch (err) {
      toast(err.message, true);
    }
  });
}

$("preview-prev").addEventListener("click", () => imageStep(-1));
$("preview-next").addEventListener("click", () => imageStep(1));
$("preview-edit-image").addEventListener("click", () => {
  if (state.current) openImageEditor(state.current).catch((err) => toast(err.message, true));
});
/// The preview's "Find similar" button, for the photo or video it shows.
function syncSimilarButton() {
  $("preview-similar").hidden = !canFindSimilar(state.current);
}

$("preview-similar").addEventListener("click", () => {
  if (state.current) findSimilar(state.current.path).catch((err) => toast(err.message, true));
});

$("preview-hash").addEventListener("click", async () => {
  if (!state.current) return;
  $("preview-hash").textContent = "Hashing…";
  try {
    const data = await api(`/api/hash?path=${encodeURIComponent(state.current.path)}`);
    $("preview-meta").textContent = `${$("preview-meta").textContent} · ${data.sha256}`;
    $("preview-hash").textContent = "SHA-256";
  } catch (err) {
    $("preview-hash").textContent = "SHA-256";
    toast(err.message, true);
  }
});
$("preview-duplicate").addEventListener("click", () => {
  if (state.current) duplicateEntry(state.current).catch((err) => toast(err.message, true));
});
$("preview-move").addEventListener("click", () => {
  if (state.current) moveEntry(state.current).catch((err) => toast(err.message, true));
});

$("clipboard-clear").addEventListener("click", clearClipboard);
$("clipboard-paste").addEventListener("click", () => {
  if (remotesOpen()) {
    remotesApi?.pasteHere();
    return;
  }
  pasteClipboard(state.path).catch((err) => toast(err.message, true));
});

$("bookmarks").addEventListener("click", (event) => {
  const button = event.target.closest("[data-go]");
  if (!button) return;
  closeLibrary();
  go(button.dataset.go).catch((err) => toast(err.message, true));
});
/// Goes to a file's folder and opens it.
async function openFileByPath(path) {
  const parent = path.includes("/") ? path.slice(0, path.lastIndexOf("/")) : "";
  if (state.path !== parent) await go(parent);
  const entry = findEntry(path);
  if (entry) await openEntry(entry);
  else await openEntry({ path, name: path.split("/").pop(), dir: false, size: 0, modified: 0, kind: "file" });
}

$("recents").addEventListener("click", async (event) => {
  const button = event.target.closest("[data-open]");
  if (!button) return;
  try {
    closeLibrary();
    await openFileByPath(button.dataset.open);
  } catch (err) {
    toast(err.message, true);
  }
});

window.addEventListener("beforeunload", event => { if (state.editor?.dirty) { event.preventDefault(); event.returnValue = ""; } });

// Moving thumbnails for Live and Motion Photos, in the Gallery and the file list.
import("/assets/motion-thumbs.js").then((module) => module.start()).catch(() => {});

// ---- Folder descriptions and Ask (folder_notes.rs, folder_ask.rs) ----

/// A folder that can have a description: inside the library, outside the Trash.
function describableFolder(path) {
  return !!path && !inTrashPath(path);
}

/// The New folder and Describe dialog. `create` asks for a name too. Resolves to
/// { name, description, leaveOut } or null when cancelled.
function folderNoteDialog({ create = false, path = "", name = "", description = "", leaveOut = false, inherited = null, rules = "", canEditRules = false } = {}) {
  const dialog = $("folder-note-dialog");
  $("folder-note-title").textContent = create ? "New folder" : `Describe “${path.split("/").pop()}”`;
  $("folder-note-name-row").hidden = !create;
  $("folder-note-name").value = name;
  $("folder-note-name").required = create;
  $("folder-note-text").value = description;
  $("folder-note-leave").checked = leaveOut;
  $("folder-note-rules-row").hidden = create || !canEditRules;
  $("folder-note-rules").value = rules;
  $("folder-note-suggest").hidden = create;
  $("folder-note-ok").textContent = create ? "Create" : "Save";
  const hint = $("folder-note-inherited");
  hint.hidden = !inherited;
  hint.textContent = inherited ? `Without one, it belongs to “${libraryPath(inherited.path)}”: ${inherited.description}` : "";
  const suggest = async () => {
    const button = $("folder-note-suggest");
    button.disabled = true;
    try {
      const { draft } = await api(`/api/folder-note/suggest?path=${encodeURIComponent(path)}`);
      if (!draft) { toast("Nothing to suggest from yet: the folder is empty or not indexed"); return; }
      const box = $("folder-note-text");
      box.value = box.value.trim() ? `${box.value.trim()}\n${draft}` : draft;
      box.focus();
    } catch (err) {
      toast(err.message, true);
    } finally {
      button.disabled = false;
    }
  };
  $("folder-note-suggest").onclick = () => { suggest(); };
  dialog.returnValue = "";
  dialog.showModal();
  (create ? $("folder-note-name") : $("folder-note-text")).focus();
  if (create) $("folder-note-name").select();
  return new Promise((resolve) => {
    dialog.addEventListener("close", () => {
      if (dialog.returnValue !== "ok") { resolve(null); return; }
      resolve({ name: $("folder-note-name").value.trim(), description: $("folder-note-text").value.trim(), leaveOut: $("folder-note-leave").checked, rules: $("folder-note-rules").value.trim() });
    }, { once: true });
  });
}

async function createFolder() {
  const answer = await folderNoteDialog({ create: true, name: "New folder" });
  if (!answer || !answer.name) return;
  await api("/api/mkdir", { method: "POST", json: { path: state.path, name: answer.name, description: answer.description || null } });
  const made = joinRel(state.path, answer.name);
  if (answer.leaveOut) await api("/api/folder-note", { method: "POST", json: { path: made, leaveOut: true } }).catch(() => {});
  toast(answer.description ? "Folder created and described" : "Folder created");
  invalidateFolderSizes();
  await load(state.path);
}

/// Describe this folder…: writes or changes its description, and whether Ask leaves it out.
async function describeFolder(path) {
  const note = await api(`/api/folder-note?path=${encodeURIComponent(path)}`);
  if (!note.canEdit) { toast("This account cannot change this folder", true); return; }
  const own = note.own || {};
  const answer = await folderNoteDialog({ path, description: own.description || "", leaveOut: !!own.leaveOut, inherited: note.inherited, rules: own.agentRules || "", canEditRules: !!note.canEditRules });
  if (!answer) return;
  const body = { path, description: answer.description, leaveOut: answer.leaveOut };
  if (note.canEditRules) body.agentRules = answer.rules;
  await api("/api/folder-note", { method: "POST", json: body });
  toast(answer.description || answer.rules ? "Saved" : "Description removed");
  await load(state.path, { keepSelection: true, keepPreview: true });
}

/// The folder's README.md, if it has one: name and modification time, from the listing.
function folderReadme() {
  return (state.entries || []).find((entry) => !entry.dir && /^readme\.md$/i.test(entry.name)) || null;
}

/// README pages already fetched, by path and modification time.
const readmeCache = new Map();

/// The top of the folder view: its description (or the one it belongs to above it), the rules
/// for AI agents that apply here, and the folder's README.md below them.
function renderFolderNote() {
  const box = $("folder-note");
  const note = state.note;
  const own = note && note.own && note.own.description ? note.own : null;
  const inherited = !own && note && note.inherited ? note.inherited : null;
  const leftOut = note && note.leftOutBy;
  const rules = (note && note.rules) || [];
  const readme = folderReadme();
  const write = state.me && !state.me.readonly && describableFolder(state.path);
  if (!own && !inherited && !leftOut && !rules.length && !readme) {
    box.hidden = true;
    box.replaceChildren();
    return;
  }
  box.hidden = false;
  const parts = [];
  if (own) parts.push(`<p class="folder-note-text">${esc(own.description)}</p>`);
  if (inherited) parts.push(`<p class="folder-note-text folder-note-from">Part of <button type="button" class="link-button" data-note-go="${esc(inherited.path)}">${esc(libraryPath(inherited.path))}</button>: ${esc(inherited.description)}</p>`);
  if (rules.length) {
    const items = rules.map((item) => {
      const from = item.path && item.path !== state.path ? ` <span class="muted">(from <button type="button" class="link-button" data-note-go="${esc(item.path)}">${esc(libraryPath(item.path))}</button>)</span>` : "";
      return `<li><span class="folder-note-text">${esc(item.rules)}</span>${from}</li>`;
    }).join("");
    parts.push(`<details class="folder-note-rules-shown"><summary>Rules for AI agents</summary><ul>${items}</ul></details>`);
  }
  const meta = [];
  if (leftOut) meta.push(leftOut === state.path ? "Left out of Ask" : `Left out of Ask with “${esc(libraryPath(leftOut))}”`);
  if (own && own.updatedBy) meta.push(`Described by ${esc(own.updatedBy)}, ${esc(formatDate(own.updatedAt))}`);
  if (write && (own || inherited || leftOut || rules.length)) meta.push(`<button type="button" class="link-button" data-note-edit>${own ? "Edit" : "Describe this folder…"}</button>`);
  if (readme && state.me && !state.me.readonly) meta.push(`<button type="button" class="link-button" data-readme-open>Edit README</button>`);
  if (meta.length) parts.push(`<p class="folder-note-meta muted">${meta.join(" · ")}</p>`);
  if (readme) parts.push(`<div class="folder-readme" data-readme-for="${esc(readme.path)}"><div class="md-preview folder-readme-body muted">Loading README…</div><button type="button" class="link-button folder-readme-more" data-readme-more hidden>Show all</button></div>`);
  box.innerHTML = parts.join("");
  if (readme) showReadme(readme).catch(() => {
    const body = box.querySelector(".folder-readme-body");
    if (body) body.textContent = "Could not read the README.";
  });
}

/// The fields at the top of a Markdown file (its front matter), as `records.rs` reads them: a
/// kind and its fields, or null when it names no kind. Lists come back as arrays.
function readRecord(text) {
  const lines = text.replace(/^\uFEFF/, "").replace(/\r\n/g, "\n").split("\n");
  if (lines[0].trimEnd() !== "---") return null;
  const end = lines.findIndex((line, at) => at > 0 && /^(---|\.\.\.)\s*$/.test(line));
  if (end < 0) return null;
  const unquote = (value) => {
    value = value.trim();
    if (/^".*"$/.test(value)) { try { return JSON.parse(value); } catch { return value.slice(1, -1); } }
    if (/^'.*'$/.test(value)) return value.slice(1, -1).replace(/''/g, "'");
    return value.replace(/\s#.*$/, "").trim();
  };
  const fields = [];
  for (let at = 1; at < end; at++) {
    const match = /^([^\s#-][^:]*):(?:\s+(.*))?$/.exec(lines[at]);
    if (!match) continue;
    let value = (match[2] || "").trim();
    let shown;
    if (/^\[.*\]$/.test(value)) {
      shown = value.slice(1, -1).split(",").map(unquote).filter(Boolean);
    } else if (!value) {
      const items = [];
      while (at + 1 < end && /^\s*-\s+/.test(lines[at + 1])) items.push(unquote(lines[++at].replace(/^\s*-\s+/, "")));
      shown = items;
    } else {
      shown = unquote(value);
    }
    fields.push([match[1].trim(), shown]);
  }
  const kind = fields.find(([name]) => name.toLowerCase() === "kind");
  if (!kind || !kind[1] || Array.isArray(kind[1])) return null;
  return { kind: kind[1], fields: fields.filter(([name, value]) => !/^(kind|title)$/i.test(name) && (Array.isArray(value) ? value.length : value !== "")) };
}

/// A folder's kind and fields, shown above its README: what the folder is, at a glance.
function recordCard(text) {
  const record = readRecord(text);
  if (!record) return "";
  const value = (one) => {
    const link = /^\[\[(.+)\]\]$/.exec(one);
    return link ? `<a href="#" data-record-link="${esc(link[1])}">${esc(link[1].split("/").pop())}</a>` : esc(one);
  };
  const rows = record.fields.map(([name, shown]) => `<dt>${esc(name)}</dt><dd>${Array.isArray(shown) ? shown.map(value).join(", ") : value(shown)}</dd>`).join("");
  return `<div class="record-card"><span class="record-kind" title="What this folder is: its kind, from the README's front matter">${esc(record.kind)}</span>${rows ? `<dl>${rows}</dl>` : ""}</div>`;
}

/// Adds the records that link to a folder to its card: the machines at a place, the licenses
/// for it, whatever names it in a link field.
async function showLinkedFrom(card, folder) {
  let related;
  try { related = await api(`/api/related?path=${encodeURIComponent(folder)}`); } catch { return; }
  if (!card.isConnected) return;
  // Links written by name ([[Acme]]) lead where the server found them; those that lead nowhere say so.
  for (const link of related.linksTo || []) {
    const inner = link.written.replace(/^\[\[|\]\]$/g, "");
    for (const anchor of card.querySelectorAll("[data-record-link]")) {
      if (anchor.dataset.recordLink !== inner) continue;
      if (link.path !== undefined) {
        anchor.dataset.recordLink = link.path;
        if (link.title) anchor.textContent = link.title;
      } else {
        anchor.replaceWith(Object.assign(document.createElement("span"), { textContent: `${inner} (not found)`, className: "muted" }));
      }
    }
  }
  const incoming = related.linkedFrom || [];
  if (!incoming.length) return;
  const shown = incoming.slice(0, 12).map((link) => `<a href="#" data-record-link="${esc(link.path)}" data-record-folder="${link.folder ? 1 : 0}" title="${esc(`${link.kind} · ${link.field}`)}">${esc(link.title)}</a>`).join(", ");
  const more = incoming.length > 12 ? ` and ${incoming.length - 12} more` : "";
  let list = card.querySelector("dl");
  if (!list) { list = document.createElement("dl"); card.append(list); }
  list.insertAdjacentHTML("beforeend", `<dt>Linked from</dt><dd>${shown}${more}</dd>`);
}

/// Fills in the README below the description, folded when it is long.
async function showReadme(readme) {
  const key = `${readme.path}\n${readme.modified}`;
  let html = readmeCache.get(key);
  if (html === undefined) {
    // Large files are not pages to read at the top of a folder.
    if (readme.size > 512 * 1024) {
      html = `<p class="muted">The README is too long to show here: open it to read it.</p>`;
    } else {
      const response = await fetch(`/api/raw?path=${encodeURIComponent(readme.path)}&t=${readme.modified}`, { credentials: "same-origin" });
      if (!response.ok) throw new Error("Could not read the README");
      const text = await response.text();
      html = recordCard(text) + renderMarkdown(text, parentPath(readme.path));
    }
    readmeCache.set(key, html);
  }
  const holder = $("folder-note").querySelector(`[data-readme-for="${CSS.escape(readme.path)}"]`);
  if (!holder) return;
  const body = holder.querySelector(".folder-readme-body");
  body.classList.remove("muted");
  body.innerHTML = html;
  if (body.querySelector(".record-card")) showLinkedFrom(body.querySelector(".record-card"), parentPath(readme.path));
  const more = holder.querySelector("[data-readme-more]");
  const folded = body.scrollHeight > body.clientHeight + 4;
  more.hidden = !folded;
  holder.classList.toggle("is-folded", folded);
}

/// Add a README: makes README.md in the folder with its name as a title, and opens it.
async function addReadme() {
  const name = state.path ? state.path.split("/").pop() : ((state.me && state.me.rootName) || "Library");
  // /api/write saves only a file that is there, so make it first.
  const made = await api("/api/create", { method: "POST", json: { path: state.path, name: "README.md", kind: "md" } });
  const path = made.path;
  await api("/api/write", { method: "POST", json: { path, content: `# ${name}\n\nWhat this folder holds, for whom, and how it is kept.\n` } });
  await load(state.path, { keepSelection: true });
  await openFileByPath(path);
}

$("folder-note").addEventListener("click", (event) => {
  const goTo = event.target.closest("[data-note-go]");
  if (goTo) { go(goTo.dataset.noteGo).catch((err) => toast(err.message, true)); return; }
  const recordLink = event.target.closest("[data-record-link]");
  if (recordLink) {
    event.preventDefault();
    // A link to a folder (no extension) opens the folder; one to a file opens the file.
    const target = recordLink.dataset.recordLink.replace(/^\//, "");
    const folder = recordLink.dataset.recordFolder ? recordLink.dataset.recordFolder === "1" : !/\.[^/.]+$/.test(target);
    (folder ? go(target) : openFileByPath(target)).catch((err) => toast(err.message, true));
    return;
  }
  if (event.target.closest("[data-readme-open]")) { const readme = folderReadme(); if (readme) openFileByPath(readme.path).catch((err) => toast(err.message, true)); return; }
  const more = event.target.closest("[data-readme-more]");
  if (more) {
    const holder = more.closest(".folder-readme");
    const open = holder.classList.toggle("is-open");
    more.textContent = open ? "Show less" : "Show all";
    return;
  }
  if (event.target.closest("[data-note-edit]")) describeFolder(state.path).catch((err) => toast(err.message, true));
});

/// Ask: the question in the search box, answered with described folders and files in them.
async function runAsk() {
  const q = ($("search").value || "").trim();
  if (!q) {
    focusSearch();
    toast("Type a question in the search box, then choose Ask");
    return;
  }
  if (state.searchController) state.searchController.abort();
  const controller = new AbortController();
  state.searchController = controller;
  $("search-panel").hidden = false;
  showAskMode(true);
  $("search-hint").textContent = "";
  const box = $("search-results");
  box.replaceChildren(loadingStatus("Looking through the described folders…"));
  try {
    const data = await api(`/api/ask?path=${encodeURIComponent(state.path)}&q=${encodeURIComponent(q)}`, { signal: controller.signal });
    if (state.searchController !== controller) return;
    renderAsk(data);
  } catch (err) {
    if (state.searchController !== controller) return;
    box.innerHTML = `<span class="search-message muted">${esc(isCancelError(err) ? "Cancelled" : (err.message || "Ask failed"))}</span>`;
  } finally {
    if (state.searchController === controller) state.searchController = null;
  }
}

function renderAsk(data) {
  const folders = data.folders || [];
  state.searchHits = [];
  for (const folder of folders) {
    state.searchHits.push({ path: folder.path, name: folder.name, dir: true, kind: "folder" });
    for (const file of folder.files) state.searchHits.push({ ...file, dir: false });
  }
  $("search-hint").textContent = data.byMeaning
    ? "Described folders closest in meaning to the question, with the files in each that fit it best."
    : `Described folders whose description or files have the question’s words.${data.modelOn ? " Matching by meaning starts once the model is downloaded." : " An administrator can turn on matching by meaning in Settings → Indexing → Ask."}`;
  const box = $("search-results");
  if (!folders.length) {
    box.innerHTML = `<span class="search-message muted">No described folder matches. Describe folders from their right-click menu (Describe this folder…) so Ask can find them.</span>`;
    return;
  }
  box.innerHTML = folders.map((folder) => {
    const where = parentPath(folder.path) || (state.me && state.me.rootName) || "Library";
    const files = folder.files.map((file) => `<li><button type="button" class="ask-file" data-hit="${esc(file.path)}" data-dir="0" title="${esc(file.path)}">
        <span class="glyph kind-${esc(file.kind || "file")}" aria-hidden="true">${entryIcon({ ...file, dir: false })}</span>
        <span class="ask-file-name">${esc(file.name)}</span>
        <span class="ask-file-where muted">${esc(parentPath(file.path).slice(folder.path.length + 1))}</span>
        ${file.snippet ? `<span class="search-hit-snippet">${esc(file.snippet)}</span>` : ""}
      </button></li>`).join("");
    return `<section class="ask-folder">
      <button type="button" class="ask-folder-head" data-hit="${esc(folder.path)}" data-dir="1" title="Open ${esc(folder.path)}">
        <span class="glyph kind-folder" aria-hidden="true">${entryIcon({ path: folder.path, name: folder.name, dir: true, kind: "folder" })}</span>
        <span class="ask-folder-name">${esc(folder.name)}</span>
        <span class="ask-folder-where muted">${esc(where)}</span>
      </button>
      <p class="ask-folder-description">${esc(folder.description)}</p>
      ${files ? `<ul class="ask-files">${files}</ul>` : ""}
    </section>`;
  }).join("");
}

$("ask-btn").addEventListener("click", () => { runAsk(); });

/// The results panel as Ask's answer (one folder under another, no sorting) or as search's.
function showAskMode(on) {
  const title = $("search-panel-title");
  if (!title) return;
  title.textContent = on ? "Ask" : "Search results";
  $("search-results").classList.toggle("ask-results", on);
  $("search-sort").closest("label").hidden = on;
}

// Settings → Indexing → Ask: matching by meaning, and the languages (which choose the model).
async function refreshAskSettings() {
  const data = await api("/api/ask/settings");
  const admin = !!data.canChange;
  $("ask-model").checked = data.enabled;
  $("ask-model").disabled = !admin || !data.available;
  $("ask-admin").hidden = admin;
  const model = data.model;
  const other = data.models.find((candidate) => candidate.id !== model.id);
  $("ask-model-info").textContent = data.available
    ? ` For the languages below: ${model.name}, ${megabytes(model.size)} to download once; understands ${model.languages}. ${model.why} (${other.name}, ${megabytes(other.size)}, is used ${other.multilingual ? "when any language besides English is on" : "when only English is on"}.)`
    : " Not available on this device: Ask goes by the words of the question.";
  const index = data.index || {};
  let line = "";
  if (data.enabled && data.download && data.download.downloading) line = `Downloading ${model.name}… ${Math.round(100 * (data.download.done || 0) / (data.download.total || 1))}%`;
  else if (data.enabled && data.download && data.download.error) line = `The download stopped: ${data.download.error}`;
  else if (data.enabled && !data.ready) line = "Waiting for the model…";
  else if (data.enabled) line = index.working ? `Reading descriptions… ${index.ready} of ${index.described}` : `${index.ready} of ${index.described} described folders ready${index.error ? ` (${index.error})` : ""}.`;
  $("ask-state").textContent = line;
  const documents = data.documents || {};
  const reading = documents.status || {};
  $("ask-documents").checked = !!documents.enabled;
  $("ask-documents").disabled = !admin || !data.enabled;
  $("ask-documents-state").textContent = !documents.enabled ? "" : !data.enabled ? "Needs matching by meaning, above." : reading.error ? `Stopped: ${reading.error}` : `${reading.working ? "Reading documents… " : ""}${reading.ready || 0} of ${reading.documents || 0} documents read by meaning.`;
  const list = $("ask-language-list");
  // Built again only when it changes, so a refresh never takes a click away.
  const key = `${admin}:${data.languages.join(",")}`;
  if (list.dataset.key !== key) {
    list.dataset.key = key;
    list.replaceChildren(...data.offered.map((language) => {
    const label = document.createElement("label");
    const input = document.createElement("input");
    input.type = "checkbox";
    input.value = language.code;
    input.checked = data.languages.includes(language.code);
    input.disabled = !admin;
    label.append(input, ` ${language.name}`);
    return label;
  }));
  }
  clearTimeout(refreshAskSettings.timer);
  if (!$("settings").hidden && !$("settings-indexing").hidden && data.enabled && (!data.ready || index.working || data.documents?.status?.working)) {
    refreshAskSettings.timer = setTimeout(() => refreshAskSettings().catch(() => {}), 1500);
  }
}

async function saveAskSettings(change) {
  try {
    await api("/api/ask/settings", { method: "POST", json: change });
  } catch (err) {
    toast(err.message, true);
  }
  refreshAskSettings().catch(() => {});
}

$("ask-model").addEventListener("change", (event) => saveAskSettings({ enabled: event.target.checked }));
$("ask-documents").addEventListener("change", (event) => {
  state.meaningOff = false;
  saveAskSettings({ documents: event.target.checked });
});
$("ask-language-list").addEventListener("change", () => {
  const languages = [...$("ask-language-list").querySelectorAll("input:checked")].map((input) => input.value);
  saveAskSettings({ languages: languages.length ? languages : ["en"] });
});

// ---- Folder history: snapshots of a whole folder, what changed, and putting things back ----

let keepHistoryPath = "";
let historyPath = "";
let historyShown = [];
let historyBrowsing = null;

async function openKeepHistory(path) {
  keepHistoryPath = path;
  const name = path.split("/").pop();
  $("keep-history-title").textContent = `Keep the history of “${name}”`;
  $("keep-history-status").textContent = "Loading…";
  $("keep-history-off").hidden = true;
  if (!$("keep-history-dialog").open) $("keep-history-dialog").showModal();
  const data = await api(`/api/history?path=${encodeURIComponent(path)}`);
  const setting = data.setting || { every: "changes", months: 12, excludes: [] };
  $("keep-history-every").value = setting.every;
  $("keep-history-months").value = String(setting.months);
  $("keep-history-excludes").value = (setting.excludes || []).join("\n");
  $("keep-history-off").hidden = !data.on;
  $("keep-history-save").textContent = data.on ? "Save" : "Keep history";
  $("keep-history-save").disabled = !!data.problem && !data.on;
  $("keep-history-status").textContent = data.problem
    ? (data.on ? `Last try: ${data.problem}` : data.problem)
    : data.holding && data.holding !== path
      ? `“${data.holding}” keeps the history of everything in it, this folder too.`
      : data.on ? `${data.snapshots.length} snapshot${data.snapshots.length === 1 ? "" : "s"} kept.` : "";
  if (data.holding && data.holding !== path && !data.on) $("keep-history-save").disabled = true;
}

$("keep-history-form").addEventListener("submit", async (event) => {
  if (event.submitter && event.submitter.value !== "save") return;
  event.preventDefault();
  const body = {
    path: keepHistoryPath,
    on: true,
    every: $("keep-history-every").value,
    months: Number($("keep-history-months").value),
    excludes: $("keep-history-excludes").value.split("\n").map((line) => line.trim()).filter(Boolean),
  };
  try {
    const wasOn = !$("keep-history-off").hidden;
    await api("/api/history/settings", { method: "POST", json: body });
    $("keep-history-dialog").close();
    toast(wasOn ? "Saved" : "Keeping its history: the first snapshot is being taken");
    await load(state.path, { keepPreview: true }).catch(() => {});
    if (historyPath === keepHistoryPath && $("history-dialog").open) openHistory(historyPath).catch(() => {});
  } catch (err) {
    $("keep-history-status").textContent = err.message;
  }
});

$("keep-history-off").addEventListener("click", async () => {
  const name = keepHistoryPath.split("/").pop();
  const ok = await askConfirm(`Stop keeping the history of “${name}” and delete its snapshots? The folder itself stays as it is; only its earlier states go, and this cannot be undone.`, "Stop and delete snapshots");
  if (!ok) return;
  try {
    await api("/api/history/settings", { method: "POST", json: { path: keepHistoryPath, on: false } });
    $("keep-history-dialog").close();
    if ($("history-dialog").open) $("history-dialog").close();
    toast(`“${name}” no longer keeps its history`);
    await load(state.path, { keepPreview: true }).catch(() => {});
  } catch (err) {
    toast(err.message, true);
  }
});

function snapshotSeconds(snapshot) {
  return Math.floor(Date.parse(snapshot.time) / 1000) || 0;
}

async function openHistory(path) {
  historyPath = path;
  historyBrowsing = null;
  $("history-title").textContent = `History of “${path.split("/").pop()}”`;
  $("history-status").textContent = "Loading…";
  $("history-browse").hidden = true;
  $("history-list").hidden = false;
  if (!$("history-dialog").open) $("history-dialog").showModal();
  const data = await api(`/api/history?path=${encodeURIComponent(path)}`);
  if (!data.on) {
    $("history-status").textContent = data.holding ? `“${data.holding}” keeps the history of this folder.` : "This folder does not keep its history.";
    $("history-list").replaceChildren();
    return;
  }
  const write = state.me && !state.me.readonly && data.canChange;
  $("history-now").hidden = !write;
  $("history-settings").hidden = !write;
  historyShown = data.snapshots || [];
  const every = { changes: "after changes", hourly: "at most hourly", daily: "at most daily" }[data.setting.every] || "";
  const kept = data.setting.months ? `kept for ${data.setting.months >= 12 ? `${data.setting.months / 12} year${data.setting.months === 12 ? "" : "s"}` : `${data.setting.months} months`}` : "kept for ever";
  const busy = data.working ? " Taking a snapshot now…" : data.waiting ? " A snapshot is waiting for the folder to be quiet." : "";
  $("history-status").textContent = `${historyShown.length} snapshot${historyShown.length === 1 ? "" : "s"}, taken ${every}, ${kept}. All history on this server takes ${formatSize(data.storeSize || 0, false)}.${busy}${data.problem ? ` Last try: ${data.problem}` : ""}`;
  $("history-list").replaceChildren(...historyShown.map((snapshot, index) => historyRow(snapshot, index === historyShown.length - 1, write)));
  clearTimeout(openHistory.timer);
  if (data.working || data.waiting) openHistory.timer = setTimeout(() => { if ($("history-dialog").open && !historyBrowsing) openHistory(path).catch(() => {}); }, 4000);
}

function historyRow(snapshot, first, write) {
  const item = document.createElement("li");
  item.className = "history-snapshot";
  const head = document.createElement("div");
  head.className = "history-snapshot-head";
  const info = document.createElement("div");
  const when = document.createElement("strong");
  when.textContent = formatDate(snapshotSeconds(snapshot));
  const counts = document.createElement("div");
  counts.className = "history-counts muted";
  const parts = first
    ? [`First snapshot: ${snapshot.files.toLocaleString()} files`]
    : [
        snapshot.added ? `<span class="added">+${snapshot.added.toLocaleString()} new</span>` : "",
        snapshot.changed ? `${snapshot.changed.toLocaleString()} changed` : "",
        snapshot.removed ? `<span class="removed">−${snapshot.removed.toLocaleString()} gone</span>` : "",
      ].filter(Boolean);
  counts.innerHTML = `${parts.join(" · ") || "Folders or details changed"} · ${esc(formatSize(snapshot.bytes, false))} in all`;
  info.append(when, counts);
  const actions = document.createElement("div");
  actions.className = "history-actions";
  const button = (label, run, title = "") => {
    const b = document.createElement("button");
    b.type = "button";
    b.textContent = label;
    if (title) b.title = title;
    b.addEventListener("click", () => run(b));
    return b;
  };
  let changesList = null;
  if (!first) actions.append(button("What changed", async (b) => {
    if (changesList) { changesList.remove(); changesList = null; return; }
    b.disabled = true;
    try {
      const data = await api(`/api/history/changes?path=${encodeURIComponent(historyPath)}&id=${snapshot.id}`);
      changesList = document.createElement("ul");
      changesList.className = "history-changes";
      const HOW = { "+": ["+", "how-add", "New"], "-": ["−", "how-remove", "Gone"], M: ["~", "", "Changed"], T: ["~", "", "Became a file or folder"], U: ["·", "", "Only its details (such as its date) changed"] };
      const changes = data.changes || [];
      changesList.replaceChildren(...(changes.length ? changes.slice(0, 500).map((change) => {
        const row = document.createElement("li");
        const [mark, cls, title] = HOW[change.how] || ["~", "", "Changed"];
        row.innerHTML = `<span class="how ${cls}" title="${esc(title)}">${mark}</span><span class="path">${esc(change.path)}</span>`;
        if (change.how !== "-") {
          const open = document.createElement("a");
          open.textContent = "Open";
          open.href = `/api/history/file?path=${encodeURIComponent(historyPath)}&id=${snapshot.id}&inside=${encodeURIComponent(change.path)}`;
          open.target = "_blank";
          open.rel = "noopener";
          open.title = "This file as it was in this snapshot";
          if (!change.dir) row.append(open);
        }
        return row;
      }) : [Object.assign(document.createElement("li"), { textContent: "Only folders or details changed." })]));
      if (changes.length > 500) changesList.append(Object.assign(document.createElement("li"), { textContent: `…and ${changes.length - 500} more` }));
      item.append(changesList);
    } catch (err) {
      toast(err.message, true);
    } finally {
      b.disabled = false;
    }
  }));
  actions.append(button("Browse", () => browseHistory(snapshot, "").catch((err) => toast(err.message, true)), "The folder as it was in this snapshot"));
  if (write) {
    actions.append(button("Restore a copy", () => restoreFromHistory(snapshot, "", false), "Puts the whole folder as it was beside it, as a new folder"));
    actions.append(button("Restore here…", () => restoreFromHistory(snapshot, "", true), "Puts the folder back as it was; what is there now goes to the Trash"));
  }
  head.append(info, actions);
  item.append(head);
  return item;
}

async function browseHistory(snapshot, inside) {
  historyBrowsing = { snapshot, inside };
  const data = await api(`/api/history/list?path=${encodeURIComponent(historyPath)}&id=${snapshot.id}&inside=${encodeURIComponent(inside)}`);
  $("history-list").hidden = true;
  $("history-browse").hidden = false;
  const name = historyPath.split("/").pop();
  $("history-browse-where").textContent = `${name}${inside ? `/${inside}` : ""} · as of ${formatDate(snapshotSeconds(snapshot))}`;
  const write = state.me && !state.me.readonly;
  const rows = [];
  if (inside) {
    const up = document.createElement("li");
    const back = Object.assign(document.createElement("button"), { type: "button", className: "link", textContent: "↑ Up" });
    back.addEventListener("click", () => browseHistory(snapshot, inside.includes("/") ? inside.slice(0, inside.lastIndexOf("/")) : "").catch((err) => toast(err.message, true)));
    up.append(back);
    if (write) {
      const actions = document.createElement("span");
      actions.className = "history-actions";
      for (const [label, replace] of [["Restore this folder as a copy", false], ["Restore this folder here…", true]]) {
        const b = Object.assign(document.createElement("button"), { type: "button", textContent: label });
        b.addEventListener("click", () => restoreFromHistory(snapshot, inside, replace));
        actions.append(b);
      }
      up.append(actions);
    }
    rows.push(up);
  }
  for (const entry of data.items || []) {
    const row = document.createElement("li");
    const name = document.createElement(entry.dir ? "button" : "span");
    name.className = entry.dir ? "link name" : "name";
    name.textContent = entry.dir ? `📁 ${entry.name}` : entry.name;
    if (entry.dir) {
      name.type = "button";
      name.addEventListener("click", () => browseHistory(snapshot, entry.path).catch((err) => toast(err.message, true)));
    }
    const actions = document.createElement("span");
    actions.className = "history-actions";
    if (!entry.dir) {
      const size = Object.assign(document.createElement("span"), { className: "muted", textContent: formatSize(entry.size, false) });
      const url = `/api/history/file?path=${encodeURIComponent(historyPath)}&id=${snapshot.id}&inside=${encodeURIComponent(entry.path)}`;
      const open = Object.assign(document.createElement("a"), { className: "button", textContent: "Open", href: url, target: "_blank", rel: "noopener" });
      const download = Object.assign(document.createElement("a"), { className: "button", textContent: "Download", href: `${url}&download=1` });
      actions.append(size, open, download);
    }
    if (write) {
      const copy = Object.assign(document.createElement("button"), { type: "button", textContent: "Restore a copy" });
      copy.addEventListener("click", () => restoreFromHistory(snapshot, entry.path, false));
      const here = Object.assign(document.createElement("button"), { type: "button", textContent: "Restore here…" });
      here.addEventListener("click", () => restoreFromHistory(snapshot, entry.path, true));
      actions.append(copy, here);
    }
    row.append(name, actions);
    rows.push(row);
  }
  if (!(data.items || []).length) rows.push(Object.assign(document.createElement("li"), { className: "muted", textContent: "Empty" }));
  $("history-items").replaceChildren(...rows);
}

async function restoreFromHistory(snapshot, inside, replace) {
  const what = inside ? `“${inside.split("/").pop()}”` : `“${historyPath.split("/").pop()}”`;
  const when = formatDate(snapshotSeconds(snapshot));
  if (replace) {
    const ok = await askConfirm(`Put ${what} back as it was on ${when}? What is there now goes to the Trash, and a snapshot of it is taken first, so this can be undone.`, "Restore here");
    if (!ok) return;
  }
  try {
    const result = await api("/api/history/restore", { method: "POST", json: { path: historyPath, id: snapshot.id, inside, replace } });
    toast(replace ? `${what} is back as it was on ${when}` : `Restored as “${result.path.split("/").pop()}”`);
    await load(state.path, { keepPreview: true }).catch(() => {});
  } catch (err) {
    toast(err.message, true);
  }
}

$("history-browse-back").addEventListener("click", () => {
  historyBrowsing = null;
  $("history-browse").hidden = true;
  $("history-list").hidden = false;
});
$("history-now").addEventListener("click", async () => {
  try {
    await api("/api/history/snapshot", { method: "POST", json: { path: historyPath } });
    toast("Taking a snapshot (if anything changed since the last one)");
    setTimeout(() => openHistory(historyPath).catch(() => {}), 1500);
  } catch (err) {
    toast(err.message, true);
  }
});
$("history-settings").addEventListener("click", () => openKeepHistory(historyPath).catch((err) => toast(err.message, true)));
