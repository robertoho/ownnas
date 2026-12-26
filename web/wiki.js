// The wiki: the journal's topic pages as pages to browse. A home with the areas, what changed
// lately and by whom, and the latest days of the log; a page with its links, what links to it
// and its contents; and a search over all of it. The pages are Markdown files that agents write
// through MCP and people edit here. Loaded on demand by app.js, which calls show(), hide() and
// refresh().

function el(tag, attrs = {}, ...children) {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(attrs)) {
    if (value === false || value === undefined || value === null) continue;
    if (key === "class") node.className = value;
    else if (key.startsWith("on")) node.addEventListener(key.slice(2), value);
    else node.setAttribute(key, value === true ? "" : value);
  }
  for (const child of children.flat(Infinity)) {
    if (child === null || child === undefined || child === false) continue;
    node.append(child instanceof Node ? child : String(child));
  }
  return node;
}

export const hashOf = (topic) => `#wiki/${topic.split("/").map(encodeURIComponent).join("/")}`;

function topicOf(hash) {
  const rest = hash.replace(/^#wiki\/?/, "");
  try { return rest.split("/").map(decodeURIComponent).join("/"); } catch { return rest; }
}

/// Markdown as plain words, for a line about a page.
const plain = (text) => text
  .replace(/\[\[([^\]|#]+)(?:#[^\]|]*)?(?:\|([^\]]+))?\]\]/g, (_, target, shown) => shown || target.split("/").pop())
  .replace(/!?\[([^\]]*)\]\([^)]*\)/g, "$1")
  .replace(/(\*\*|__|`)(.+?)\1/g, "$2")
  .replace(/^\s*(?:#{1,6}|[-*+]|>)\s+/gm, "");

/// "today 09:14", "yesterday 18:30", "3 days ago", or the date.
function whenText(seconds) {
  const when = new Date(seconds * 1000);
  const midnight = (date) => new Date(date.getFullYear(), date.getMonth(), date.getDate());
  const now = new Date();
  const days = Math.round((midnight(now) - midnight(when)) / 86400000);
  const time = when.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  if (days <= 0) return `today ${time}`;
  if (days === 1) return `yesterday ${time}`;
  if (days < 7) return `${days} days ago`;
  return when.toLocaleDateString([], { day: "numeric", month: "short", year: when.getFullYear() === now.getFullYear() ? undefined : "numeric" });
}

/// "Friday 25 December" for a day of the log.
const dayText = (day) => new Date(`${day}T12:00`).toLocaleDateString([], { weekday: "long", day: "numeric", month: "long", year: day.startsWith(String(new Date().getFullYear())) ? undefined : "numeric" });

const changedText = (page) => `${whenText(page.modified)}${page.by ? ` by ${page.by}` : ""}`;

export function mountWiki(host, ctx) {
  let list = null;
  let topic = "";
  let query = "";
  let asked = 0;
  let searchTimer = 0;

  const search = el("input", { type: "search", class: "wiki-search", placeholder: "Search the wiki and the log", "aria-label": "Search the wiki", autocomplete: "off" });
  const add = el("button", { type: "button", onclick: () => newPage() }, "New page");
  const tree = el("nav", { class: "wiki-tree", "aria-label": "Wiki pages" });
  const main = el("div", { class: "wiki-main" });
  host.replaceChildren(
    el("div", { class: "wiki-head" }, el("a", { class: "wiki-home", href: "#wiki" }, "Wiki"), search, add),
    el("div", { class: "wiki-body" }, tree, main),
  );

  search.addEventListener("input", () => {
    clearTimeout(searchTimer);
    searchTimer = setTimeout(() => { query = search.value.trim(); render(); }, 200);
  });
  search.addEventListener("keydown", (event) => {
    if (event.key !== "Escape" || !search.value) return;
    event.stopPropagation();
    clearSearch();
    render();
  });

  function clearSearch() {
    clearTimeout(searchTimer);
    search.value = "";
    query = "";
  }

  const pageLink = (page, ...more) => el("a", { href: hashOf(page.topic), ...Object.assign({}, ...more) }, page.title);

  /// Pages by the area (top folder) they are in; those beside the areas come first.
  function areas() {
    const found = new Map();
    for (const page of list.pages) {
      if (!found.has(page.area)) found.set(page.area, []);
      found.get(page.area).push(page);
    }
    for (const pages of found.values()) pages.sort((a, b) => a.title.localeCompare(b.title));
    return [...found].sort(([a], [b]) => a.localeCompare(b));
  }

  function paintTree() {
    tree.replaceChildren(...areas().flatMap(([area, pages]) => [
      area ? el("h3", {}, area) : null,
      el("ul", {}, pages.map((page) => el("li", {}, pageLink(page, page.topic === topic ? { "aria-current": "page" } : {})))),
    ]).filter(Boolean));
    tree.querySelector("[aria-current]")?.scrollIntoView({ block: "nearest" });
  }

  function paintHome() {
    if (!list.pages.length && !list.days.length) {
      main.replaceChildren(el("div", { class: "wiki-empty" },
        el("p", {}, "No pages yet."),
        el("p", { class: "muted" }, `The wiki is made of the pages in “${list.folder}”: what your agents remember through MCP, and what you write here. Give an agent the Journal in Settings → Agents, or start a page yourself.`)));
      return;
    }
    const recent = list.pages.slice(0, 8);
    main.replaceChildren(
      el("section", {}, el("h2", {}, "Changed lately"),
        el("ul", { class: "wiki-recent" }, recent.map((page) => el("li", {},
          el("div", { class: "wiki-recent-top" }, pageLink(page), page.area ? el("span", { class: "muted" }, page.area) : null, el("span", { class: "muted wiki-when" }, changedText(page))),
          page.summary ? el("p", { class: "muted" }, plain(page.summary)) : null)))),
      ...areas().filter(([area]) => area).map(([area, pages]) => el("section", {}, el("h2", {}, area, el("span", { class: "muted" }, ` ${pages.length}`)),
        el("div", { class: "wiki-cards" }, pages.map((page) => el("a", { class: "wiki-card", href: hashOf(page.topic) },
          el("strong", {}, page.title),
          page.status && page.status !== "active" ? el("span", { class: "wiki-status" }, page.status) : null,
          el("span", { class: "muted wiki-card-text" }, plain(page.summary) || "Nothing written yet")))))),
      list.days.length ? el("section", {}, el("h2", {}, "Log"),
        el("ul", { class: "wiki-days" }, list.days.slice(0, 14).map((day) => el("li", {}, el("a", { href: hashOf(day) }, dayText(day)))))) : "",
      tidying(),
    );
  }

  /// The page's text with its links told apart: those that lead to a page, and those that do not.
  function bodyOf(page) {
    const lines = page.text.replace(/\r\n/g, "\n").split("\n");
    // The title is shown above.
    const heading = lines.findIndex((line) => line.startsWith("# "));
    if (heading >= 0 && lines[heading].slice(2).trim() === page.title) lines.splice(heading, 1);
    const body = el("article", { class: "md-preview wiki-text" });
    body.innerHTML = ctx.renderMarkdown(lines.join("\n"), page.path.slice(0, page.path.lastIndexOf("/")));
    const links = new Map(Object.entries(page.links).map(([name, target]) => [name.toLowerCase(), target]));
    for (const link of body.querySelectorAll("[data-wiki]")) {
      const target = links.get(link.dataset.wiki.trim().toLowerCase());
      // "[[ABOX/Kamery]]" reads as the page's name; one given its own words keeps them.
      if (link.textContent === link.dataset.wiki) link.textContent = link.dataset.wiki.split("/").pop();
      if (target) {
        link.href = hashOf(target);
        link.title = target;
      } else {
        link.classList.add("is-missing");
        link.title = ctx.canWrite() ? "There is no such page yet: click to start it" : "There is no such page yet";
        link.addEventListener("click", (event) => { event.preventDefault(); if (ctx.canWrite()) newPage(link.dataset.wiki); });
      }
    }
    return body;
  }

  function contents(body) {
    const headings = [...body.querySelectorAll("h3, h4")];
    if (headings.length < 3) return null;
    return el("section", {}, el("h3", {}, "On this page"),
      el("ul", {}, headings.map((heading) => el("li", {}, el("button", { type: "button", class: "link-button", onclick: () => heading.scrollIntoView({ behavior: "smooth", block: "start" }) }, heading.textContent)))));
  }

  function paintPage(page) {
    const body = bodyOf(page);
    const title = page.log ? dayText(page.topic) : page.title;
    const linked = page.linkedFrom.length ? el("section", {}, el("h3", {}, "Linked from"), el("ul", {}, page.linkedFrom.map((from) => el("li", {}, el("a", { href: hashOf(from.topic), title: from.topic }, from.title))))) : null;
    const days = page.days.length ? el("section", {}, el("h3", {}, "In the log"), el("ul", {}, page.days.map((day) => el("li", {}, el("a", { href: hashOf(day) }, dayText(day)))))) : null;
    const aside = [contents(body), linked, days].filter(Boolean);
    main.replaceChildren(el("div", { class: `wiki-page${aside.length ? "" : " is-alone"}` },
      el("header", { class: "wiki-page-head" },
        el("h1", {}, title),
        el("div", { class: "wiki-page-tools" },
          ctx.canWrite() ? el("button", { type: "button", onclick: () => ctx.openPage(page.path, true).catch((err) => ctx.toast(err.message, true)) }, "Edit") : null,
          ctx.canWrite() && !page.log ? el("button", { type: "button", onclick: () => renamePage(page) }, "Rename") : null,
          el("button", { type: "button", onclick: () => ctx.openVersions(page.path) }, "History"),
          el("button", { type: "button", onclick: () => ctx.showInFolder(page.path) }, "Show in folder")),
        el("p", { class: "muted wiki-page-about" },
          page.area ? `${page.area} · ` : "", page.status ? `${page.status} · ` : "", `changed ${changedText(page)}`),
        page.labels.length ? el("p", { class: "wiki-labels" }, page.labels.map((label) => el("button", { type: "button", class: "notes-label", title: `Search for ${label}`, onclick: () => { search.value = label; query = label; render(); } }, label))) : null),
      body,
      aside.length ? el("aside", { class: "wiki-aside" }, aside) : null));
  }

  function paintFound(answer) {
    if (!answer.found.length) {
      main.replaceChildren(el("p", { class: "wiki-empty muted" }, `Nothing in the wiki has “${query}”.`));
      return;
    }
    main.replaceChildren(el("section", {}, el("h2", {}, answer.more ? "The best matches" : "Found"),
      el("ul", { class: "wiki-recent" }, answer.found.map((hit) => el("li", {},
        el("div", { class: "wiki-recent-top" },
          el("a", { href: hashOf(hit.topic) }, hit.kind === "log" ? dayText(hit.topic) : hit.title),
          el("span", { class: "muted" }, hit.kind === "log" ? "log" : hit.topic.includes("/") ? hit.topic.split("/")[0] : "")),
        hit.passages.slice(0, 2).map((passage) => el("p", { class: "muted" }, plain(passage))))))));
  }

  function paintMissing(name) {
    main.replaceChildren(el("div", { class: "wiki-empty" },
      el("p", {}, `There is no page “${name}” yet.`),
      ctx.canWrite() ? el("button", { type: "button", class: "primary", onclick: () => newPage(name) }, "Start it") : null));
  }

  /// Another name, or another area; the links to the page follow.
  async function renamePage(page) {
    const wanted = await ctx.askText("Rename or move the page", "Area and name. Links to the page follow.", page.topic, "Rename");
    if (!wanted || !wanted.trim() || wanted.trim() === page.topic) return;
    try {
      const moved = await ctx.api("/api/wiki/move", { method: "POST", json: { topic: page.topic, to: wanted.trim() } });
      ctx.toast(moved.links ? `Renamed. Links changed on ${moved.links} ${moved.links === 1 ? "page" : "pages"}.` : "Renamed.");
      location.hash = hashOf(moved.topic);
    } catch (err) {
      ctx.toast(err.message, true);
    }
  }

  /// What may need tidying: links to pages not written, pages of one name, and so on. Folded, as
  /// these are hints.
  function tidying() {
    const { missing, same, alone, empty, long, quiet } = list.check;
    const byTopic = new Map(list.pages.map((page) => [page.topic, page]));
    const to = (topic) => el("a", { href: hashOf(topic), title: topic }, byTopic.get(topic)?.title || topic);
    const listed = (topics, name = to) => topics.map((topic, at) => [at ? ", " : "", name(topic)]);
    // Pages of one name are told apart by their areas.
    const full = (topic) => el("a", { href: hashOf(topic) }, topic);
    const kinds = [
      [missing.length, "Links to pages not written yet", missing.map((item) => el("li", {}, el("strong", {}, item.link), " on ", listed(item.on), item.near.length ? [". Perhaps ", listed(item.near, full), "?"] : null))],
      [same.length, "Pages with the same name", same.map((topics) => el("li", {}, listed(topics, full)))],
      ...[[empty, "Nothing written yet"], [alone, "Not linked to any other page"], [long, "Long: may read better as several pages"], [quiet, "Active, but not changed for 90 days"]]
        .map(([topics, label]) => [topics.length, label, el("li", {}, listed(topics))]),
    ].filter(([count]) => count);
    if (!kinds.length) return "";
    const total = kinds.reduce((sum, [count]) => sum + count, 0);
    return el("section", {}, el("details", { class: "wiki-check" },
      el("summary", {}, "Worth tidying", el("span", { class: "muted" }, ` ${total}`)),
      kinds.map(([, label, items]) => [el("h3", {}, label), el("ul", {}, items)])));
  }

  async function newPage(name = "") {
    // Beside the page it is started from, unless it says where.
    const area = topic && !name.includes("/") ? list?.pages.find((page) => page.topic === topic)?.area || "" : "";
    const wanted = await ctx.askText("New wiki page", "Area and name, such as “Projects/Garden”", area ? `${area}/${name}` : name, "Start it");
    if (!wanted || !wanted.trim()) return;
    try {
      const made = await ctx.api("/api/wiki", { method: "POST", json: { topic: wanted.trim() } });
      clearSearch();
      location.hash = hashOf(made.topic);
      await ctx.openPage(made.path, true);
    } catch (err) {
      ctx.toast(err.message, true);
    }
  }

  /// Shows the search, the page or the home. An answer that comes after another was asked for
  /// is not shown.
  async function render() {
    const turn = ++asked;
    const [wanted, words] = [topic, query];
    try {
      const pages = ctx.api("/api/wiki");
      const inner = words ? ctx.api(`/api/wiki/search?q=${encodeURIComponent(words)}`)
        : wanted ? ctx.api(`/api/wiki/page?topic=${encodeURIComponent(wanted)}`).catch((err) => { if (err.status === 404) return null; throw err; })
          : null;
      const [all, answer] = await Promise.all([pages, inner]);
      if (turn !== asked) return;
      list = all;
      if (answer && !words) topic = answer.topic;
      paintTree();
      if (words) paintFound(answer);
      else if (!wanted) paintHome();
      else if (answer) paintPage(answer);
      else paintMissing(wanted);
    } catch (err) {
      if (turn === asked) main.replaceChildren(el("p", { class: "wiki-empty muted" }, err.message));
    }
  }

  return {
    async show(hash) {
      host.hidden = false;
      add.hidden = !ctx.canWrite();
      const next = topicOf(hash);
      const moved = next !== topic || query;
      clearSearch();
      topic = next;
      await render();
      if (moved) main.scrollTop = 0;
    },
    hide() {
      asked += 1;
      clearSearch();
      host.hidden = true;
    },
    refresh: () => render(),
  };
}
