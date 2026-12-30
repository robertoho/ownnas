// Settings → AI agents: the keys that let an AI agent use the library over MCP, what each one
// can reach (the whole library or chosen folders) and do there (read, or also organise), what
// each one has done, and the changes organising keys made or are waiting to have approved, with
// Undo. Also the file explorer's "Share with AI agent…" dialog (who has access, and a key for
// just the items chosen) and "AI agent access…" dialog (allow or exclude for every key or some).
// Loaded on demand by app.js.

let ctx = null;
let section = null;

export function init(context) {
  ctx = context;
}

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

const WHOLE_LIBRARY = "";
const DAY = 86400;
const EXPIRY_CHOICES = [["", "Never"], ["30", "In 30 days"], ["90", "In 90 days"], ["365", "In a year"]];
const OUTCOMES = { ok: "Allowed", refused: "Refused", failed: "Failed" };

const date = (seconds) => new Date(seconds * 1000).toLocaleDateString([], { day: "numeric", month: "short", year: "numeric" });
const dateTime = (seconds) => new Date(seconds * 1000).toLocaleString([], { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit", second: "2-digit" });
const endpoint = () => `${location.origin}/mcp`;

// What the form holds survives a refresh of the list.
const freshScopes = () => ({ files: true, journal: false, organise: false, write: false });
const draft = { name: "", scope: "folders", folders: [], expires: "", scopes: freshScopes(), approve: true };
const STATUSES = { pending: "Waiting for you", done: "Made", declined: "Declined", failed: "Failed", undone: "Undone", expired: "Expired" };
/// The same for a file an agent offered for a folder it may only read.
const OFFER_STATUSES = { pending: "Offered", done: "Accepted", declined: "Declined", failed: "Failed", undone: "Accepted, then undone", expired: "Expired" };
const isOffer = (change) => !!(change.arguments && change.arguments.offer);
// What each scope lets a key do, for the checkboxes on making and changing a key.
const SCOPES = [
  ["files", "Files", "list, search, read and look at files in the folders chosen"],
  ["journal", "Journal", "read and add to the user's journal (the Journal folder): a daily log of what was done, and topic pages about projects, learning and analyses. The key is given the Journal folder, which is made if it is not there, and every entry can be undone here."],
  ["organise", "Organise", "also tag, make folders, rename, move, move to the Trash, and arrange albums. Needs Files. Nothing is deleted for good, and protected files are left alone. Every change can be undone here."],
  ["write", "Write", "also make text files, change passages, add rows to tables, and copy. Needs Files and Organise. What a file held is kept in its history first, so this can be undone too."],
];

/// "Files, Journal" for a key's scopes.
function scopesText(key) {
  const scopes = key.scopes || {};
  const names = SCOPES.filter(([name]) => scopes[name]).map(([, label]) => label);
  return names.length ? names.join(", ") : key.level;
}

const makesChanges = (scopes) => scopes.journal || scopes.organise || scopes.write;

/// Checkboxes for a key's scopes, kept consistent: Write ticks Organise, and both tick Files;
/// unticking Files or Organise unticks what needs it. `onChange` is told after each change.
function scopeBoxes(scopes, onChange) {
  const boxes = {};
  const rows = SCOPES.map(([name, label, about]) => {
    const box = el("input", { type: "checkbox", value: name, checked: !!scopes[name] });
    boxes[name] = box;
    box.addEventListener("change", () => {
      scopes[name] = box.checked;
      if (name === "write" && box.checked) scopes.organise = true;
      if ((name === "organise" || name === "write") && box.checked) scopes.files = true;
      if (name === "organise" && !box.checked) scopes.write = false;
      if (name === "files" && !box.checked) { scopes.organise = false; scopes.write = false; }
      for (const [other] of SCOPES) boxes[other].checked = !!scopes[other];
      onChange(name);
    });
    return el("label", { class: "agent-scope-choice" }, box, el("span", {}, el("strong", {}, label), el("span", { class: "muted" }, ` — ${about}`)));
  });
  return rows;
}

async function copy(text, done) {
  try {
    await navigator.clipboard.writeText(text);
    ctx.toast(done);
  } catch {
    ctx.toast("Could not copy: select the text and copy it yourself", true);
  }
}

/// The one time a key's secret is shown, with what an agent needs to connect.
function secretCard(name, token) {
  const config = JSON.stringify({ mcpServers: { ownnas: { type: "http", url: endpoint(), headers: { Authorization: `Bearer ${token}` } } } }, null, 2);
  const card = el("div", { class: "backup-card agent-secret", role: "status" },
    el("p", { class: "backup-headline" }, `Key for ${name}`),
    el("p", {}, "Copy it now. It is shown only once and OwnNAS keeps no way to read it back."),
    el("code", { class: "agent-token" }, token),
    el("div", { class: "agent-actions" },
      el("button", { type: "button", onclick: () => copy(token, "Key copied") }, "Copy key"),
      el("button", { type: "button", onclick: () => copy(config, "Settings copied") }, "Copy MCP settings"),
      el("button", { type: "button", onclick: () => card.remove() }, "Done")));
  return card;
}

function folderLabel(path) {
  return path === WHOLE_LIBRARY ? "Whole library" : path;
}

function createForm() {
  const name = el("input", { type: "text", maxlength: "80", required: true, value: draft.name, placeholder: "For example: Claude on my laptop", "aria-label": "Key name" });
  name.addEventListener("input", () => { draft.name = name.value; });

  const expires = el("select", { "aria-label": "Key expires" }, EXPIRY_CHOICES.map(([value, label]) => el("option", { value, selected: value === draft.expires }, label)));
  expires.addEventListener("change", () => { draft.expires = expires.value; });

  const chosen = el("div", { class: "agent-folders" });
  const wholeNote = el("p", { class: "muted" }, "The agent can use every file in the library, including folders added later.");
  const add = el("button", { type: "button" }, "Add folder…");
  const foldersBlock = el("div", { class: "agent-scope-folders" }, chosen, add);

  const paint = () => {
    foldersSet.hidden = !draft.scopes.files;
    foldersBlock.hidden = draft.scope !== "folders";
    wholeNote.hidden = draft.scope !== "whole";
    chosen.replaceChildren(...draft.folders.map((folder) => el("span", { class: "tag-chip agent-chip" },
      folder,
      el("button", { type: "button", class: "agent-chip-remove", "aria-label": `Remove ${folder}`, title: "Remove", onclick: () => { draft.folders = draft.folders.filter((item) => item !== folder); paint(); } }, "×"))));
    if (!draft.folders.length) chosen.append(el("p", { class: "muted" }, "No folders chosen yet."));
  };

  add.addEventListener("click", async () => {
    const folder = await ctx.pickFolder({ title: "Folder the agent can read", ok: "Add this folder" });
    if (folder === null || folder === undefined) return;
    if (folder === WHOLE_LIBRARY) {
      ctx.toast('That is the whole library: choose "Whole library" above to give all of it', true);
      return;
    }
    if (!draft.folders.includes(folder)) draft.folders.push(folder);
    paint();
  });

  const scopeChoice = (value, label) => {
    const input = el("input", { type: "radio", name: "agent-scope", value, checked: draft.scope === value });
    input.addEventListener("change", () => { draft.scope = value; paint(); });
    return el("label", { class: "agent-scope-choice" }, input, el("span", {}, label));
  };

  const approveBox = el("input", { type: "checkbox", checked: draft.approve });
  approveBox.addEventListener("change", () => { draft.approve = approveBox.checked; });
  const approveRow = el("label", { class: "agent-scope-choice" }, approveBox,
    el("span", {}, "Ask me before each change", el("span", { class: "muted" }, " — changes wait here until you approve them")));
  approveRow.hidden = !makesChanges(draft.scopes);
  const scopeRows = scopeBoxes(draft.scopes, (name) => {
    approveRow.hidden = !makesChanges(draft.scopes);
    // The journal is kept without asking each time (every entry can be undone); tick to ask.
    if (name === "journal" && draft.scopes.journal && !draft.scopes.organise) {
      draft.approve = false;
      approveBox.checked = false;
    }
    paint();
  });
  const foldersSet = el("fieldset", { class: "agent-scope" },
    el("legend", {}, "Which folders"),
    scopeChoice("folders", "Only these folders"),
    scopeChoice("whole", "Whole library"),
    foldersBlock,
    wholeNote);

  const submit = el("button", { type: "submit", class: "primary" }, "Create key");
  const form = el("form", { class: "backup-card agent-form" },
    el("label", { class: "agent-field" }, el("span", {}, "Name"), name),
    el("fieldset", { class: "agent-scope" },
      el("legend", {}, "What it can use"),
      scopeRows,
      el("p", { class: "muted" }, "You can change these later with What it can do… on the key."),
      approveRow),
    foldersSet,
    el("label", { class: "agent-field" }, el("span", {}, "Expires"), expires),
    el("div", { class: "agent-actions" }, submit));

  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    const scopes = { ...draft.scopes };
    const folders = !scopes.files ? [] : draft.scope === "whole" ? [WHOLE_LIBRARY] : draft.folders;
    if (!draft.name.trim()) return ctx.toast("Give the key a name", true);
    if (!scopes.files && !scopes.journal) return ctx.toast("Tick Files, Journal, or both", true);
    if (scopes.files && !folders.length) return ctx.toast("Add at least one folder, or choose the whole library", true);
    const verb = scopes.write ? "read, organise and change" : scopes.organise ? "read and organise" : "read";
    if (scopes.files && draft.scope === "whole" && !(await ctx.askConfirm(`This key will be able to ${verb} every file in the library, apart from hidden files and the Trash. Create it?`, "Create key"))) return;
    submit.disabled = true;
    try {
      const body = { name: draft.name.trim(), scopes, approve: makesChanges(scopes) && draft.approve, folders };
      if (draft.expires) body.expiresAt = Math.floor(Date.now() / 1000) + Number(draft.expires) * DAY;
      const made = await ctx.api("/api/agent-keys", { method: "POST", json: body });
      const label = body.name;
      Object.assign(draft, { name: "", scope: "folders", folders: [], expires: "", scopes: freshScopes(), approve: true });
      await render();
      section.querySelector("[data-agent-secret]").append(secretCard(label, made.token));
    } catch (err) {
      ctx.toast(err.message, true);
    } finally {
      submit.disabled = false;
    }
  });

  paint();
  return form;
}

/// An MCP client asking to connect with OAuth (#oauth?…): what its key may use, chosen as when a
/// key is made, then Allow or Don't allow. Either way the browser goes back to the client.
export function connectForm(dialog, client, params) {
  const scopes = freshScopes();
  const choice = { scope: "folders", folders: [], approve: true };
  const chosen = el("div", { class: "agent-folders" });
  const add = el("button", { type: "button" }, "Add folder…");
  const foldersBlock = el("div", { class: "agent-scope-folders" }, chosen, add);
  const wholeNote = el("p", { class: "muted" }, "It can use every file in the library, including folders added later.");
  const scopeChoice = (value, label) => {
    const input = el("input", { type: "radio", name: "oauth-scope", value, checked: choice.scope === value });
    input.addEventListener("change", () => { choice.scope = value; paint(); });
    return el("label", { class: "agent-scope-choice" }, input, el("span", {}, label));
  };
  const foldersSet = el("fieldset", { class: "agent-scope" },
    el("legend", {}, "Which folders"), scopeChoice("folders", "Only these folders"), scopeChoice("whole", "Whole library"), foldersBlock, wholeNote);
  const approveBox = el("input", { type: "checkbox", checked: choice.approve });
  approveBox.addEventListener("change", () => { choice.approve = approveBox.checked; });
  const approveRow = el("label", { class: "agent-scope-choice" }, approveBox,
    el("span", {}, "Ask me before each change", el("span", { class: "muted" }, " — changes wait in Settings → AI agents until you approve them")));
  const paint = () => {
    foldersSet.hidden = !scopes.files;
    foldersBlock.hidden = choice.scope !== "folders";
    wholeNote.hidden = choice.scope !== "whole";
    approveRow.hidden = !makesChanges(scopes);
    chosen.replaceChildren(...choice.folders.map((folder) => el("span", { class: "tag-chip agent-chip" },
      folder,
      el("button", { type: "button", class: "agent-chip-remove", "aria-label": `Remove ${folder}`, title: "Remove", onclick: () => { choice.folders = choice.folders.filter((item) => item !== folder); paint(); } }, "×"))));
    if (!choice.folders.length) chosen.append(el("p", { class: "muted" }, "No folders chosen yet."));
  };
  add.addEventListener("click", async () => {
    const folder = await ctx.pickFolder({ title: "A folder it can use", ok: "Add this folder" });
    if (folder === null || folder === undefined) return;
    if (folder === WHOLE_LIBRARY) return ctx.toast('That is the whole library: choose "Whole library" to give all of it', true);
    if (!choice.folders.includes(folder)) choice.folders.push(folder);
    paint();
  });
  const scopeRows = scopeBoxes(scopes, (name) => {
    // As when a key is made: the journal is kept without asking each time.
    if (name === "journal" && scopes.journal && !scopes.organise) { choice.approve = false; approveBox.checked = false; }
    paint();
  });
  const deny = el("button", { type: "button" }, "Don't allow");
  const allow = el("button", { type: "button", class: "primary" }, "Allow");
  const answer = async (refuse) => {
    const folders = !scopes.files ? [] : choice.scope === "whole" ? [WHOLE_LIBRARY] : choice.folders;
    if (!refuse) {
      if (!scopes.files && !scopes.journal) return ctx.toast("Tick Files, Journal, or both", true);
      if (scopes.files && !folders.length) return ctx.toast("Add at least one folder, or choose the whole library", true);
    }
    deny.disabled = allow.disabled = true;
    try {
      const result = await ctx.api("/api/oauth/approve", { method: "POST", json: { ...params, deny: refuse, folders, scopes: { ...scopes }, approve: makesChanges(scopes) && choice.approve } });
      location.href = result.redirect;
    } catch (err) {
      ctx.toast(err.message, true);
      deny.disabled = allow.disabled = false;
    }
  };
  deny.addEventListener("click", () => answer(true));
  allow.addEventListener("click", () => answer(false));
  const form = el("form", { method: "dialog", class: "agent-form" },
    el("h3", {}, `Connect “${client.name}” to OwnNAS`),
    el("p", { class: "muted" }, `It will reach your library over MCP with a key of its own, which you can watch, change and revoke in Settings → AI agents. After you answer, you go back to ${client.backTo}.`),
    el("fieldset", { class: "agent-scope" }, el("legend", {}, "What it can use"), scopeRows, approveRow),
    foldersSet,
    el("div", { class: "dialog-actions" }, deny, el("span", { class: "spacer" }), allow));
  dialog.replaceChildren(form);
  paint();
}

// ---- Changes waiting for an administrator, whichever key asked ----

let waitingHost = null;
let waitingShown = "";
let jumpToWaiting = false;
let notice = null;
const DISMISSED_KEY = "ownnas-agent-notice-dismissed";
const NOTIFIED_KEY = "ownnas-agent-notified";
const NOTICE_ROWS = 3;

function storedNumber(storage, key) {
  try { return Number(storage().getItem(key)) || 0; } catch { return 0; }
}
function storeNumber(storage, key, value) {
  try { storage().setItem(key, String(value)); } catch { /* shown again next time */ }
}
const perTab = () => sessionStorage;
const perBrowser = () => localStorage;

/// Approves or declines changes, one after another, and says what became of them.
async function decide(changes, approve) {
  let done = 0;
  let wrong = "";
  for (const { id } of changes) {
    try {
      const { change } = await ctx.api("/api/agent-keys/changes/decide", { method: "POST", json: { id, approve } });
      // Approved, but it could not be carried out (the file is gone, say).
      if (approve && change.status !== "done") wrong = change.result || "The change could not be made";
      else done += 1;
    } catch (err) {
      wrong = err.message;
    }
  }
  if (wrong) ctx.toast(changes.length > 1 ? `${done} of ${changes.length} done. ${wrong}` : wrong, true);
  else ctx.toast(changes.length > 1 ? `${approve ? "Approved" : "Declined"} ${done} changes` : approve ? "Approved: the change is made" : "Declined: nothing was changed");
  if (ctx.onAgentChangesDecided) await ctx.onAgentChangesDecided();
}

/// One waiting change: who asks, for what, and the buttons to answer.
function waitingRow(change, after) {
  const answer = (approve) => async (event) => {
    const row = event.currentTarget.closest("li");
    for (const button of row.querySelectorAll("button")) button.disabled = true;
    await decide([change], approve);
    if (after) await after();
  };
  return el("li", { class: "agent-waiting-row" },
    el("p", { class: "agent-waiting-what" }, el("strong", {}, change.keyName), change.offer ? " offers a file: " : " asks: ", change.summary),
    el("div", { class: "agent-actions" },
      el("button", { type: "button", class: "primary", onclick: answer(true) }, change.offer ? "Accept" : "Approve"),
      el("button", { type: "button", onclick: answer(false) }, "Decline"),
      change.offer ? el("a", { href: `/api/agent-keys/changes/offer?id=${change.id}`, target: "_blank", rel: "noopener" }, "Look") : null,
      el("span", { class: "muted" }, dateTime(change.at))));
}

/// System notifications, for when OwnNAS is not the window in front. Browsers allow them only
/// over HTTPS (or on this computer), and only after the person says yes.
const canNotify = () => window.isSecureContext && "Notification" in window;

function notifyButton() {
  if (!canNotify() || Notification.permission !== "default") return null;
  const button = el("button", { type: "button", class: "link-button", onclick: async () => {
    let answer = "default";
    try { answer = await Notification.requestPermission(); } catch { /* not offered here */ }
    if (answer === "granted") ctx.toast("You will be notified while OwnNAS is open in this browser");
    if (answer !== "default") button.remove();
  } }, "Notify me when I'm in another window");
  return button;
}

function notifySystem(waiting) {
  const last = storedNumber(perBrowser, NOTIFIED_KEY);
  const fresh = waiting.filter((change) => change.id > last);
  if (!fresh.length) return;
  storeNumber(perBrowser, NOTIFIED_KEY, fresh[0].id);
  if (!canNotify() || Notification.permission !== "granted" || (!document.hidden && document.hasFocus())) return;
  try {
    const one = fresh.length === 1;
    const shown = new Notification(one ? `${fresh[0].keyName} asks to make a change` : `${fresh.length} agent changes are waiting for you`, {
      body: one ? fresh[0].summary : fresh.slice(0, NOTICE_ROWS).map((change) => change.summary).join("\n"),
      tag: `ownnas-agent-change-${fresh[0].id}`,
    });
    shown.onclick = () => { window.focus(); openWaiting(); };
  } catch { /* phones refuse these from a page: the card still shows */ }
}

/// Settings → AI agents, at the changes waiting.
export function openWaiting() {
  jumpToWaiting = true;
  ctx.openSettings();
  hideNotice();
}

function hideNotice() {
  if (notice) notice.remove();
  notice = null;
}

/// The card over the page. It stays until each change is answered or it is dismissed, and comes
/// back when an agent asks for something else.
function paintNotice(pending, waiting) {
  const dismissed = storedNumber(perTab, DISMISSED_KEY);
  const fresh = waiting.filter((change) => change.id > dismissed);
  // Settings shows the same list.
  if (!fresh.length || sectionShown()) return hideNotice();
  const shown = `${pending}:${fresh.map((change) => change.id).join()}`;
  if (notice && notice.dataset.shown === shown) return;
  hideNotice();
  const rest = pending - Math.min(fresh.length, NOTICE_ROWS);
  notice = el("section", { class: "agent-notice", role: "status", "aria-label": "Changes agents ask for", "data-shown": shown },
    el("div", { class: "agent-notice-head" },
      el("strong", {}, pending === 1 ? "An agent change needs your approval" : `${pending} agent changes need your approval`),
      el("button", { type: "button", class: "agent-notice-close", "aria-label": "Hide until an agent asks again", title: "Hide until an agent asks again", onclick: () => {
        storeNumber(perTab, DISMISSED_KEY, waiting[0].id);
        hideNotice();
      } }, "✕")),
    el("ul", {}, fresh.slice(0, NOTICE_ROWS).map((change) => waitingRow(change))),
    el("div", { class: "agent-notice-foot" },
      el("button", { type: "button", class: "link-button", onclick: openWaiting }, rest > 0 ? `See all ${pending}` : "Open in Settings"),
      notifyButton()));
  document.body.append(notice);
}

const sectionShown = () => !!section && section.isConnected && section.getClientRects().length > 0;

function paintWaiting(pending, waiting) {
  if (!waitingHost) return;
  waitingShown = `${pending}:${waiting.map((change) => change.id).join()}`;
  waitingHost.hidden = !waiting.length;
  waitingHost.replaceChildren(...(!waiting.length ? [] : [
    el("p", { class: "backup-headline" }, `${pending} change${pending === 1 ? "" : "s"} waiting for your approval`),
    el("ul", { class: "agent-waiting-list" }, waiting.map((change) => waitingRow(change, () => render()))),
    pending > waiting.length ? el("p", { class: "muted" }, `These are the newest ${waiting.length}. The others follow as you answer.`) : null,
    el("div", { class: "agent-actions" },
      waiting.length > 1 ? el("button", { type: "button", onclick: async (event) => {
        event.currentTarget.disabled = true;
        // In the order they were asked for: a later one may need an earlier one.
        await decide(waiting.slice().reverse(), true);
        await render();
      } }, pending > waiting.length ? `Approve these ${waiting.length}` : `Approve all ${waiting.length}`) : null,
      notifyButton()),
  ].filter(Boolean)));
}

/// Told by app.js every few seconds what is waiting: `{ pending, waiting }`.
export function updateWaiting({ pending, waiting }) {
  notifySystem(waiting);
  if (sectionShown() && waitingShown !== `${pending}:${waiting.map((change) => change.id).join()}`) paintWaiting(pending, waiting);
  paintNotice(pending, waiting);
}

function keyStatus(key, now) {
  if (key.revokedAt) return `Revoked ${date(key.revokedAt)}`;
  if (key.expiresAt && key.expiresAt <= now) return `Expired ${date(key.expiresAt)}`;
  return key.expiresAt ? `Expires ${date(key.expiresAt)}` : "Does not expire";
}

/// A key's changes: what it asked for and what became of it, with Approve, Decline and Undo.
async function paintChanges(key, host) {
  const { changes } = await ctx.api(`/api/agent-keys/changes?id=${key.id}&limit=200`);
  const act = async (url, json) => {
    try {
      const { change } = await ctx.api(url, { method: "POST", json });
      if (change && change.status === "failed") ctx.toast(change.result || "The change could not be made", true);
      if (ctx.onAgentChangesDecided) ctx.onAgentChangesDecided();
      await render({ open: key.id });
    } catch (err) {
      ctx.toast(err.message, true);
      await paintChanges(key, host);
    }
  };
  const today = new Date();
  today.setHours(0, 0, 0, 0);
  const since = Math.floor(today.getTime() / 1000);
  const undoableToday = changes.filter((change) => change.canUndo && change.at >= since).length;
  const pending = changes.filter((change) => change.status === "pending");
  const bulk = el("div", { class: "agent-actions" },
    pending.length > 1 ? el("button", { type: "button", onclick: async () => {
      await decide(pending.slice().sort((a, b) => a.id - b.id), true);
      await render({ open: key.id });
    } }, `Approve all ${pending.length}`) : null,
    undoableToday ? el("button", { type: "button", onclick: async () => {
      if (!(await ctx.askConfirm(`Undo the ${undoableToday} change${undoableToday === 1 ? "" : "s"} "${key.name}" made today, newest first?`, "Undo"))) return;
      try {
        const result = await ctx.api("/api/agent-keys/changes/undo-since", { method: "POST", json: { keyId: key.id, since } });
        ctx.toast(result.skipped.length ? `Undid ${result.undone}. ${result.skipped.length} could not be undone: ${result.skipped[0].why}` : `Undid ${result.undone} change${result.undone === 1 ? "" : "s"}`, result.skipped.length > 0);
      } catch (err) {
        ctx.toast(err.message, true);
      }
      await render({ open: key.id });
    } }, "Undo today's changes") : null);
  host.replaceChildren(
    changes.length
      ? el("ul", { class: "agent-log-list agent-changes" }, changes.map((change) => el("li", { class: `agent-change agent-change-${change.status}` },
        el("span", { class: "muted" }, dateTime(change.at)), " ",
        el("strong", {}, `${(isOffer(change) ? OFFER_STATUSES : STATUSES)[change.status] || change.status}:`), el("span", {}, change.summary),
        isOffer(change) && change.status === "pending" ? el("span", { class: "agent-change-actions" },
          el("a", { href: `/api/agent-keys/changes/offer?id=${change.id}`, target: "_blank", rel: "noopener" }, "Look"), " ",
          el("a", { href: `/api/agent-keys/changes/offer?id=${change.id}&download=true` }, "Download")) : null,
        change.status === "expired" && change.result ? el("span", { class: "muted" }, ` — ${change.result}`) : null,
        change.status === "failed" && change.result ? el("span", { class: "muted" }, ` — ${change.result}`) : null,
        change.decidedBy && change.status !== "done" ? el("span", { class: "muted" }, ` (${change.decidedBy})`) : null,
        change.status === "pending" ? el("span", { class: "agent-change-actions" },
          el("button", { type: "button", class: "primary", onclick: () => act("/api/agent-keys/changes/decide", { id: change.id, approve: true }) }, isOffer(change) ? "Accept" : "Approve"),
          el("button", { type: "button", onclick: () => act("/api/agent-keys/changes/decide", { id: change.id, approve: false }) }, "Decline")) : null,
        change.canUndo ? el("span", { class: "agent-change-actions" },
          el("button", { type: "button", onclick: () => act("/api/agent-keys/changes/undo", { id: change.id }) }, "Undo")) : null)))
      : el("p", { class: "muted" }, "It has not changed anything yet."),
    bulk);
}

/// A key's tools, limits, and folders it may only read.
async function settingsDialog(key) {
  let catalog;
  try {
    catalog = await ctx.api("/api/agent-keys/tools");
  } catch (err) {
    ctx.toast(err.message, true);
    return;
  }
  const scopes = key.scopes || {};
  const levels = [
    scopes.files && "read",
    (scopes.files || scopes.journal) && "journalRead",
    scopes.journal && "journal",
    scopes.organise && "organise",
    scopes.write && "write",
  ].filter(Boolean);
  const titles = { read: "Files", journalRead: "Reading the journal", journal: "Adding to the journal", organise: "Organising", write: "Writing" };
  const boxes = [];
  const groups = levels.map((level) => el("fieldset", { class: "agent-scope agent-tools" },
    el("legend", {}, titles[level]),
    catalog.tools[level].map((tool) => {
      const box = el("input", { type: "checkbox", value: tool.name, checked: !key.tools || key.tools.includes(tool.name) });
      boxes.push(box);
      return el("label", { class: "agent-scope-choice" }, box, el("span", {}, tool.title, el("code", { class: "muted" }, ` ${tool.name}`)));
    })));
  const readOnly = !makesChanges(scopes) ? [] : key.folders.map((folder) => {
    const box = el("input", { type: "checkbox", value: folder, checked: (key.readOnly || []).includes(folder) });
    // Only for a key that can write files: what it would have made waits for you to accept.
    const offers = scopes.write ? el("input", { type: "checkbox", value: folder, checked: (key.offers || []).includes(folder), disabled: !box.checked }) : null;
    if (offers) box.addEventListener("change", () => { offers.disabled = !box.checked; });
    return { box, offers, node: el("div", {},
      el("label", { class: "agent-scope-choice" }, box, el("span", {}, "Only read ", el("strong", {}, folderLabel(folder)))),
      offers ? el("label", { class: "agent-scope-choice agent-offer-choice" }, offers, el("span", {}, "but take the files it offers, for you to accept")) : null) };
  });
  const extensions = el("input", { type: "text", spellcheck: "false", autocomplete: "off", value: (key.extensions || []).join(", "), placeholder: "Every file", "aria-label": "Only these file extensions" });
  const number = (value, fallback) => el("input", { type: "number", min: "0", step: "1", value: value ?? "", placeholder: String(fallback) });
  const calls = number(key.callsPerMinute, catalog.defaults.callsPerMinute);
  const changes = number(key.dailyChanges, catalog.defaults.dailyChanges);
  const upload = el("input", { type: "number", min: "1", step: "1", value: key.uploadMb ?? "", placeholder: "No limit" });
  const save = el("button", { type: "button", class: "primary" }, "Save");
  const dialog = el("dialog", { class: "workspace-editor agent-settings" },
    el("h3", {}, `Limits & tools: ${key.name}`),
    el("p", { class: "muted" }, "The tools this key may use. Untick the ones it doesn't need."),
    groups,
    readOnly.length ? el("fieldset", { class: "agent-scope" }, el("legend", {}, "Folders it may only read"),
      el("p", { class: "muted" }, "It can still look in them, but not change anything there. A folder of its own inside one stays writable."),
      scopes.write ? el("p", { class: "muted" }, "Taking offers: a file it uploads or writes there is kept apart, and waits here under its changes for you to look at and accept or decline. Ones no one decides on are deleted after 30 days. It is told what became of each.") : null,
      readOnly.map((item) => item.node)) : null,
    el("label", { class: "agent-field" }, el("span", {}, "Only these file extensions"), extensions),
    el("p", { class: "muted" }, "Such as md, txt, pdf. It then sees and changes only files ending in them (folders can still be browsed), makes only such files, and leaves alone folders holding other kinds. Empty: every file."),
    el("label", { class: "agent-field" }, el("span", {}, "Requests a minute"), calls),
    !makesChanges(scopes) ? null : el("label", { class: "agent-field" }, el("span", {}, "Changes a day before it asks"), changes),
    !scopes.write ? null : el("label", { class: "agent-field" }, el("span", {}, "Largest upload (MB)"), upload),
    !scopes.write ? null : el("p", { class: "muted" }, "The biggest file it may upload in one go. Empty: no limit. The file travels inside the agent's request, so very large ones can be slow."),
    el("div", { class: "dialog-actions" }, el("span", { class: "spacer" }), el("button", { type: "button", onclick: () => dialog.close() }, "Cancel"), save));
  dialog.addEventListener("close", () => dialog.remove());
  save.addEventListener("click", async () => {
    const chosen = boxes.filter((box) => box.checked).map((box) => box.value);
    if (!chosen.length) return ctx.toast("Leave the key at least one tool", true);
    const body = {
      id: key.id,
      tools: chosen.length === boxes.length ? null : chosen,
      callsPerMinute: calls.value === "" ? null : Number(calls.value),
      dailyChanges: changes.value === "" ? null : Number(changes.value),
      uploadMb: upload.value === "" ? null : Number(upload.value),
      readOnly: readOnly.filter((item) => item.box.checked).map((item) => item.box.value),
      offers: readOnly.filter((item) => item.box.checked && item.offers && item.offers.checked).map((item) => item.box.value),
      extensions: extensions.value.split(/[\s,;]+/).map((ext) => ext.trim()).filter(Boolean),
    };
    save.disabled = true;
    try {
      await ctx.api("/api/agent-keys/settings", { method: "POST", json: body });
      dialog.close();
      ctx.toast("Saved. It applies from the agent's next request.");
      await render({ open: key.id });
    } catch (err) {
      ctx.toast(err.message, true);
    } finally {
      save.disabled = false;
    }
  });
  document.body.append(dialog);
  dialog.showModal();
}

/// What a key may use (Files, Journal, Organise, Write), given or taken away without a new
/// secret, so the agent using it goes on working.
function scopesDialog(key) {
  const scopes = { files: false, journal: false, organise: false, write: false, ...(key.scopes || {}) };
  const save = el("button", { type: "button", class: "primary" }, "Save");
  const rows = scopeBoxes(scopes, () => {});
  const dialog = el("dialog", { class: "workspace-editor agent-settings" },
    el("h3", {}, `What it can do: ${key.name}`),
    el("p", { class: "muted" }, "Tick what this key may use, untick what to take away. The key itself stays the same, so the agent keeps working; it applies from its next request."),
    el("fieldset", { class: "agent-scope" }, el("legend", {}, "What it can use"), rows),
    el("div", { class: "dialog-actions" }, el("span", { class: "spacer" }), el("button", { type: "button", onclick: () => dialog.close() }, "Cancel"), save));
  dialog.addEventListener("close", () => dialog.remove());
  save.addEventListener("click", async () => {
    if (!scopes.files && !scopes.journal) return ctx.toast("Tick Files, Journal, or both", true);
    save.disabled = true;
    try {
      await ctx.api("/api/agent-keys/scopes", { method: "POST", json: { id: key.id, ...scopes } });
      dialog.close();
      ctx.toast("Saved. It applies from the agent's next request.");
      if (ctx.onAgentAccessChange) ctx.onAgentAccessChange();
      await render({ open: key.id });
    } catch (err) {
      ctx.toast(err.message, true);
    } finally {
      save.disabled = false;
    }
  });
  document.body.append(dialog);
  dialog.showModal();
}

/// The folders (or single files) a key may use, changed without a new secret.
function scopeDialog(key) {
  let whole = key.folders.includes(WHOLE_LIBRARY);
  let chosen = whole ? [] : key.folders.slice();
  const list = el("div", { class: "agent-folders" });
  const addFolder = el("button", { type: "button" }, "Add folder…");
  const addFile = el("button", { type: "button" }, "Add file…");
  const wholeBox = el("input", { type: "checkbox", checked: whole });
  const save = el("button", { type: "button", class: "primary" }, "Save");
  const paint = () => {
    list.replaceChildren(...chosen.map((path) => el("span", { class: "tag-chip agent-chip" },
      path,
      el("button", { type: "button", class: "agent-chip-remove", "aria-label": `Remove ${path}`, title: "Remove", onclick: () => { chosen = chosen.filter((item) => item !== path); paint(); } }, "×"))));
    if (!chosen.length && !whole) list.append(el("p", { class: "muted" }, "Nothing chosen yet."));
    list.hidden = whole;
    addFolder.hidden = whole;
    addFile.hidden = whole;
  };
  const add = async (files) => {
    const path = await ctx.pickFolder({ title: files ? "Folder or file the agent can use" : "Folder the agent can use", ok: "Add this folder", files });
    if (path === null || path === undefined) return;
    if (path === WHOLE_LIBRARY) return ctx.toast('That is the whole library: tick "The whole library" to give all of it', true);
    if (!chosen.includes(path)) chosen.push(path);
    paint();
  };
  addFolder.addEventListener("click", () => add(false));
  addFile.addEventListener("click", () => add(true));
  wholeBox.addEventListener("change", () => { whole = wholeBox.checked; paint(); });
  const dialog = el("dialog", { class: "workspace-editor agent-settings" },
    el("h3", {}, `Folders & files: ${key.name}`),
    el("p", { class: "muted" }, "Where this key may look. The agent keeps using the same key; the change applies from its next request."),
    el("label", { class: "agent-scope-choice" }, wholeBox, el("span", {}, "The whole library", el("span", { class: "muted" }, " — every file, including folders added later"))),
    list,
    el("div", { class: "agent-actions" }, addFolder, addFile),
    el("div", { class: "dialog-actions" }, el("span", { class: "spacer" }), el("button", { type: "button", onclick: () => dialog.close() }, "Cancel"), save));
  dialog.addEventListener("close", () => dialog.remove());
  save.addEventListener("click", async () => {
    const folders = whole ? [WHOLE_LIBRARY] : chosen;
    if (!folders.length) return ctx.toast("Add at least one folder or file, or choose the whole library", true);
    save.disabled = true;
    try {
      await ctx.api("/api/agent-keys/folders", { method: "POST", json: { id: key.id, folders } });
      dialog.close();
      ctx.toast("Saved. It applies from the agent's next request.");
      await render({ open: key.id });
    } catch (err) {
      ctx.toast(err.message, true);
    } finally {
      save.disabled = false;
    }
  });
  paint();
  document.body.append(dialog);
  dialog.showModal();
}

/// What a key did over the last 30 days: calls a day, by tool, and its changes.
async function paintUsage(key, host) {
  const usage = await ctx.api(`/api/agent-keys/usage?id=${key.id}&days=30`);
  const total = usage.days.reduce((sum, day) => sum + day.calls, 0);
  const refused = usage.days.reduce((sum, day) => sum + day.refused, 0);
  const most = Math.max(1, ...usage.days.map((day) => day.calls));
  const byDay = new Map(usage.days.map((day) => [day.day, day]));
  const today = Math.floor(Date.now() / 1000 / DAY) * DAY;
  const bars = el("div", { class: "agent-usage-bars", role: "img", "aria-label": `${total} calls in 30 days` },
    Array.from({ length: 30 }, (_, index) => {
      const day = today - (29 - index) * DAY;
      const found = byDay.get(day) || { calls: 0, refused: 0 };
      const bar = el("span", {
        class: `agent-usage-bar${found.refused ? " has-refused" : ""}`,
        title: `${date(day)}: ${found.calls} calls${found.refused ? `, ${found.refused} refused` : ""}`,
      });
      // Set through the style object: the page's policy refuses style attributes.
      bar.style.height = `${Math.max(2, Math.round((found.calls / most) * 100))}%`;
      return bar;
    }));
  const changes = Object.entries(usage.changes).map(([status, count]) => `${count} ${(STATUSES[status] || status).toLowerCase()}`).join(", ");
  const rows = usage.tools.sort((a, b) => Object.values(b.outcomes).reduce((x, y) => x + y, 0) - Object.values(a.outcomes).reduce((x, y) => x + y, 0));
  host.replaceChildren(
    el("p", {}, `${total} calls in the last 30 days${refused ? `, ${refused} refused` : ""}.${changes ? ` Changes: ${changes}.` : ""}`),
    bars,
    rows.length ? el("table", { class: "agent-usage-table" },
      el("thead", {}, el("tr", {}, el("th", {}, "Tool"), el("th", {}, "Allowed"), el("th", {}, "Refused"), el("th", {}, "Failed"))),
      el("tbody", {}, rows.map((row) => el("tr", {},
        el("td", {}, el("code", {}, row.tool)),
        el("td", {}, row.outcomes.ok || 0),
        el("td", { class: row.outcomes.refused ? "agent-usage-refused" : "" }, row.outcomes.refused || 0),
        el("td", {}, (row.outcomes.failed || 0) + (row.outcomes.pending || 0)))))) : null);
}

function keyCard(key, now, waiting, open, probing) {
  const active = !key.revokedAt && !(key.expiresAt && key.expiresAt <= now);
  const logHost = el("div", { class: "agent-log", hidden: true });
  const scope = key.folders.length
    ? key.folders.map((folder) => el("span", { class: `tag-chip mini agent-chip${folder === WHOLE_LIBRARY ? " agent-chip-whole" : ""}` }, folderLabel(folder), (key.offers || []).includes(folder) ? " (read only, takes offers)" : (key.readOnly || []).includes(folder) ? " (read only)" : ""))
    : el("span", { class: "muted" }, "Its folders are gone, so it can read nothing.");
  const excluded = (key.excluded || []).length
    ? el("div", { class: "agent-folders agent-excluded" }, el("span", { class: "muted" }, "Excluded:"),
      key.excluded.map((path) => el("span", { class: "tag-chip mini agent-chip agent-chip-excluded" }, folderLabel(path),
        active && el("button", { type: "button", class: "agent-chip-remove", "aria-label": `Stop excluding ${path}`, title: "Stop excluding", onclick: () => unexclude(path, [key.id]) }, "×"))))
    : null;
  const showLog = el("button", { type: "button" }, "Activity");
  showLog.addEventListener("click", async () => {
    if (!logHost.hidden) {
      logHost.hidden = true;
      return;
    }
    try {
      const { entries } = await ctx.api(`/api/agent-keys/log?id=${key.id}&limit=100`);
      logHost.replaceChildren(entries.length
        ? el("ul", { class: "agent-log-list" }, entries.map((entry) => el("li", {},
          el("span", { class: "muted" }, dateTime(entry.at)), " ",
          `${OUTCOMES[entry.outcome] || entry.outcome}: ${entry.tool}`,
          entry.path ? el("code", {}, ` ${entry.path}`) : null,
          entry.detail ? el("span", { class: "muted" }, ` ${entry.detail}`) : null)))
        : el("p", { class: "muted" }, "It has not been used yet."));
      logHost.hidden = false;
    } catch (err) {
      ctx.toast(err.message, true);
    }
  });
  const organises = makesChanges(key.scopes || {});
  const usageHost = el("div", { class: "agent-log", hidden: true });
  const showUsage = el("button", { type: "button", onclick: async () => {
    if (!usageHost.hidden) {
      usageHost.hidden = true;
      return;
    }
    try {
      await paintUsage(key, usageHost);
      usageHost.hidden = false;
    } catch (err) {
      ctx.toast(err.message, true);
    }
  } }, "Usage");
  const changesHost = el("div", { class: "agent-log", hidden: true });
  const showChanges = (organises || waiting > 0) && el("button", { type: "button", "aria-expanded": "false" }, waiting ? `Changes (${waiting} waiting)` : "Changes");
  const toggleChanges = async () => {
    if (!changesHost.hidden) {
      changesHost.hidden = true;
      showChanges.setAttribute("aria-expanded", "false");
      return;
    }
    try {
      await paintChanges(key, changesHost);
      changesHost.hidden = false;
      showChanges.setAttribute("aria-expanded", "true");
    } catch (err) {
      ctx.toast(err.message, true);
    }
  };
  if (showChanges) {
    showChanges.addEventListener("click", async () => {
      await toggleChanges();
      if (!changesHost.hidden) changesHost.scrollIntoView({ block: "nearest" });
    });
    if (open) toggleChanges();
  }
  const approval = organises && active && el("button", { type: "button", onclick: async () => {
    try {
      await ctx.api("/api/agent-keys/approval", { method: "POST", json: { id: key.id, approve: !key.approve } });
      await render({ open: key.id });
    } catch (err) {
      ctx.toast(err.message, true);
    }
  } }, key.approve ? "Stop asking before changes" : "Ask before changes");
  const revoke = active && el("button", { type: "button", class: "danger", onclick: async () => {
    if (!(await ctx.askConfirm(`Revoke "${key.name}"? Agents using it lose access at once, and this can't be undone.`, "Revoke"))) return;
    try {
      await ctx.api("/api/agent-keys/revoke", { method: "POST", json: { id: key.id } });
      await render();
    } catch (err) {
      ctx.toast(err.message, true);
    }
  } }, "Revoke");
  return el("div", { class: `backup-card agent-key${active ? "" : " agent-key-inactive"}` },
    el("p", { class: "backup-headline agent-key-name" }, key.name),
    el("div", { class: "agent-folders" }, scope),
    excluded,
    el("p", { class: "muted" }, `${scopesText(key)}${organises ? (key.approve ? ", asks first" : ", without asking") : ""}${key.tools ? ` · ${key.tools.length} chosen tools` : ""} · ${keyStatus(key, now)} · Made by ${key.createdBy} on ${date(key.createdAt)} · ${key.lastUsedAt ? `Last used ${dateTime(key.lastUsedAt)}` : "Never used"}`),
    probing ? el("p", { class: "backup-card agent-waiting agent-probing", role: "status" }, `Refused ${probing.refused} times in the last hour: it may be trying to reach files it wasn't given. Look at its Activity, and revoke it if that's not expected.`) : null,
    key.extensions ? el("p", { class: "muted" }, `Only ${key.extensions.map((ext) => `.${ext}`).join(", ")} files`) : null,
    el("div", { class: "agent-actions" }, showLog, showUsage, showChanges, approval,
      active && el("button", { type: "button", onclick: () => scopesDialog(key) }, "What it can do…"),
      active && el("button", { type: "button", onclick: () => scopeDialog(key) }, "Folders & files…"),
      active && el("button", { type: "button", onclick: () => settingsDialog(key) }, "Limits & tools…"), revoke),
    logHost,
    usageHost,
    changesHost);
}

/// Lifts an exclusion set on exactly `path`: for the keys given, or (`null`) the one for every key.
async function unexclude(path, keys) {
  try {
    await ctx.api("/api/agent-keys/rules", { method: "POST", json: { paths: [path], keys, rule: "unexclude" } });
    ctx.toast(`No longer excluded: ${folderLabel(path)}`);
    if (ctx.onAgentAccessChange) ctx.onAgentAccessChange();
    await render({ open: keys && keys[0] });
  } catch (err) {
    ctx.toast(err.message, true);
  }
}

async function render({ open } = {}) {
  if (!section || !section.isConnected) return;
  const [{ keys, pending = {}, excludedForEveryKey = [] }, attention] = await Promise.all([ctx.api("/api/agent-keys"), ctx.api("/api/agent-keys/attention").catch(() => ({ pending: 0, waiting: [], probing: [] }))]);
  waitingHost = el("div", { class: "backup-card agent-waiting", role: "status" });
  paintWaiting(attention.pending, attention.waiting);
  const now = Math.floor(Date.now() / 1000);
  // replaceChildren would show a null as the text "null".
  section.replaceChildren(...[
    el("h3", {}, "AI agents"),
    waitingHost,
    el("p", { class: "muted" }, "A key lets an AI agent search and read the library over MCP, and, if you allow it, organise it. You choose what each key can reach. Agents never delete anything for good, and never see hidden files or the Trash."),
    el("p", {}, "Address for agents: ", el("code", {}, endpoint()), " ", el("button", { type: "button", class: "agent-copy", onclick: () => copy(endpoint(), "Address copied") }, "Copy")),
    el("div", { "data-agent-secret": true }),
    el("h3", {}, "New key"),
    createForm(),
    el("h3", {}, "Keys"),
    excludedForEveryKey.length ? el("div", { class: "backup-card agent-every-excluded" },
      el("p", { class: "backup-headline" }, "Excluded for every key"),
      el("p", { class: "muted" }, "No key reaches these, even inside its folders, including keys made later. Set from the file explorer: right-click → AI agent access…"),
      el("div", { class: "agent-folders" }, excludedForEveryKey.map((path) => el("span", { class: "tag-chip mini agent-chip agent-chip-excluded" }, folderLabel(path),
        el("button", { type: "button", class: "agent-chip-remove", "aria-label": `Stop excluding ${path}`, title: "Stop excluding", onclick: () => unexclude(path, null) }, "×"))))) : null,
    ...(keys.length ? keys.map((key) => keyCard(key, now, pending[key.id] || 0, open === key.id, attention.probing.find((entry) => entry.id === key.id))) : [el("p", { class: "muted" }, "No keys yet, so no agent can connect.")])].filter(Boolean));
  if (jumpToWaiting) {
    jumpToWaiting = false;
    // The section scrolls inside itself: its first line, not the section.
    section.firstElementChild.scrollIntoView({ block: "start" });
  }
}

export async function renderSettings(host) {
  section = host;
  await render();
}

const REACH = {
  allowed: "Shared",
  inside: "Shared",
  excluded: "Excluded",
  excludedInside: "Excluded",
  none: "Not shared",
};

/// One key's reach of one item, in words: "Shared (in Docs)", "Excluded for every key"…
function reachText(reach) {
  const base = REACH[reach.state] || reach.state;
  if (reach.state === "inside") return `${base} (in ${folderLabel(reach.by)})`;
  if (reach.state === "allowed") return `${base} (given)`;
  if (reach.state === "excluded" || reach.state === "excludedInside") {
    const where = reach.state === "excludedInside" ? ` (in ${folderLabel(reach.by)})` : "";
    return `${base}${reach.everyKey ? " for every key" : ""}${where}`;
  }
  return base;
}

const shared = (state) => state === "allowed" || state === "inside";
const keptOut = (state) => state === "excluded" || state === "excludedInside";

/// The file explorer's dialog: how each key reaches the chosen folders and files, and buttons
/// to allow or exclude them for every key or the ones ticked.
export async function accessDialog(paths, title) {
  if (!paths.length) return;
  let keys = [];
  let items = [];
  const whoEvery = el("input", { type: "radio", name: "agent-access-who", value: "every", checked: true });
  const whoChosen = el("input", { type: "radio", name: "agent-access-who", value: "chosen" });
  const ticked = new Set();
  const table = el("div", { class: "agent-access-keys" }, el("p", { class: "muted" }, "Loading…"));
  const summary = el("div", { class: "agent-access-summary" });
  const notes = el("div", { class: "agent-access-notes", role: "status" });
  const allow = el("button", { type: "button", class: "primary", title: "Give these to the keys, and lift an exclusion of exactly these" }, "Allow");
  const exclude = el("button", { type: "button", class: "danger", title: "Keep these out of the keys' reach, even inside folders they were given" }, "Exclude");
  const clear = el("button", { type: "button", title: "Take away what was set on exactly these items, either way" }, "Remove rules");
  const count = paths.length === 1 ? "this item" : `these ${paths.length} items`;

  const paint = () => {
    const chosenMode = whoChosen.checked;
    const everyOut = items.filter((item) => item.excludedForEveryKey).length;
    summary.replaceChildren(...[
      everyOut ? el("p", { class: "agent-access-warning" }, items.length === 1 ? "Excluded for every key, including keys made later." : `${everyOut} of ${items.length} excluded for every key, including keys made later.`) : null,
      items.length < paths.length ? el("p", { class: "muted" }, `${paths.length - items.length} of the items can never be given to an agent (hidden, or in the Trash).`) : null,
    ].filter(Boolean));
    if (!keys.length) {
      table.replaceChildren(el("p", { class: "muted" }, "No keys work right now. Excluding for every key still holds for keys made later. Make keys in Settings → AI agents."));
      return;
    }
    table.replaceChildren(...keys.map((key) => {
      const reaches = items.map((item) => ({ path: item.path, reach: item.keys.find((reach) => reach.keyId === key.id) })).filter((entry) => entry.reach);
      const sharedCount = reaches.filter((entry) => shared(entry.reach.state)).length;
      const outCount = reaches.filter((entry) => keptOut(entry.reach.state)).length;
      let status;
      let tone = "none";
      if (reaches.length === 1) {
        status = reachText(reaches[0].reach);
        tone = shared(reaches[0].reach.state) ? "shared" : keptOut(reaches[0].reach.state) ? "excluded" : "none";
      } else if (sharedCount === reaches.length) {
        status = `All ${reaches.length} shared`;
        tone = "shared";
      } else if (outCount === reaches.length) {
        status = `All ${reaches.length} excluded`;
        tone = "excluded";
      } else if (!sharedCount && !outCount) {
        status = "Not shared";
      } else {
        status = [sharedCount && `${sharedCount} shared`, outCount && `${outCount} excluded`, reaches.length - sharedCount - outCount && `${reaches.length - sharedCount - outCount} not shared`].filter(Boolean).join(", ");
        tone = "mixed";
      }
      const box = el("input", { type: "checkbox", checked: ticked.has(key.id), disabled: !chosenMode, "aria-label": `Choose ${key.name}` });
      box.addEventListener("change", () => { if (box.checked) ticked.add(key.id); else ticked.delete(key.id); });
      const details = reaches.length > 1 ? el("details", { class: "agent-access-details" }, el("summary", {}, "Each item"),
        el("ul", {}, reaches.map((entry) => el("li", {}, el("code", {}, folderLabel(entry.path)), " ", reachText(entry.reach))))) : null;
      return el("div", { class: "agent-access-key" },
        el("label", { class: "agent-scope-choice" }, box, el("span", {}, el("strong", {}, key.name), el("span", { class: "muted" }, ` · ${scopesText(key)}`))),
        el("span", { class: `agent-access-state agent-access-${tone}` }, status),
        details);
    }));
  };

  const load = async () => {
    const [listed, access] = await Promise.all([ctx.api("/api/agent-keys"), ctx.api("/api/agent-keys/access", { method: "POST", json: { paths } })]);
    const now = Math.floor(Date.now() / 1000);
    keys = listed.keys.filter((key) => !key.revokedAt && !(key.expiresAt && key.expiresAt <= now));
    items = access.items;
    for (const id of [...ticked]) if (!keys.some((key) => key.id === id)) ticked.delete(id);
    paint();
  };

  const act = async (rule, button) => {
    const every = whoEvery.checked;
    if (!every && !ticked.size) return ctx.toast("Tick at least one key, or choose every key", true);
    if (rule === "exclude" && every && !(await ctx.askConfirm(`Exclude ${count} for every AI agent key, including keys made later?`, "Exclude"))) return;
    button.disabled = true;
    try {
      const result = await ctx.api("/api/agent-keys/rules", { method: "POST", json: { paths, keys: every ? null : [...ticked], rule } });
      notes.replaceChildren(...(result.notes || []).map((note) => el("p", { class: "agent-access-warning" }, note)));
      ctx.toast(rule === "allow" ? "Allowed. It applies from each agent's next request." : rule === "exclude" ? "Excluded. It applies from each agent's next request." : "Rules removed");
      await load();
      if (ctx.onAgentAccessChange) ctx.onAgentAccessChange();
      render().catch(() => {});
    } catch (err) {
      ctx.toast(err.message, true);
    } finally {
      button.disabled = false;
    }
  };
  allow.addEventListener("click", () => act("allow", allow));
  exclude.addEventListener("click", () => act("exclude", exclude));
  clear.addEventListener("click", () => act("clear", clear));
  whoEvery.addEventListener("change", paint);
  whoChosen.addEventListener("change", paint);

  const dialog = el("dialog", { class: "workspace-editor agent-settings agent-access" },
    el("h3", {}, `AI agent access: ${title}`),
    el("p", { class: "muted" }, "Which MCP keys may reach ", count, ". An exclusion always wins: an excluded item stays out of reach even inside a folder a key was given."),
    summary,
    el("fieldset", { class: "agent-scope" }, el("legend", {}, "For"),
      el("label", { class: "agent-scope-choice" }, whoEvery, el("span", {}, "Every key", el("span", { class: "muted" }, " — an exclusion also holds for keys made later"))),
      el("label", { class: "agent-scope-choice" }, whoChosen, el("span", {}, "The keys ticked below"))),
    table,
    notes,
    el("div", { class: "dialog-actions" }, clear, el("span", { class: "spacer" }), el("button", { type: "button", onclick: () => dialog.close() }, "Close"), exclude, allow));
  dialog.addEventListener("close", () => dialog.remove());
  document.body.append(dialog);
  dialog.showModal();
  try {
    await load();
  } catch (err) {
    dialog.close();
    throw err;
  }
}

const SHARE_EXPIRY = [["", "Never"], ["7", "In 7 days"], ["30", "In 30 days"], ["90", "In 90 days"]];

/// "Share with AI agent…" from the file explorer, like sharing a folder in a cloud drive: who
/// has access now (with Remove), sharing with a key that exists, or a new key for just these
/// items, whose secret and MCP settings are shown once to copy.
export async function shareDialog(paths, title) {
  if (!paths.length) return;
  let keys = [];
  let items = [];
  const count = paths.length === 1 ? "this item" : `these ${paths.length} items`;
  const people = el("div", { class: "agent-access-keys" }, el("p", { class: "muted" }, "Loading…"));
  const existing = el("select", { "aria-label": "Key to share with" });
  const shareExisting = el("button", { type: "button" }, "Share");
  const existingRow = el("div", { class: "agent-share-row" }, existing, shareExisting);
  const name = el("input", { type: "text", maxlength: "80", value: `${title}`.slice(0, 80), "aria-label": "Name of the new key" });
  const level = el("select", { "aria-label": "What the agent can do" },
    el("option", { value: "read" }, "Can read"),
    el("option", { value: "organise" }, "Can read and organise"),
    el("option", { value: "write" }, "Can read, organise and write"));
  const expires = el("select", { "aria-label": "Key expires" }, SHARE_EXPIRY.map(([value, label]) => el("option", { value, selected: value === "30" }, label)));
  const create = el("button", { type: "button", class: "primary" }, "Create key");
  const secretHost = el("div");
  const changed = () => {
    if (ctx.onAgentAccessChange) ctx.onAgentAccessChange();
    render().catch(() => {});
  };

  const paint = () => {
    const withAccess = keys.map((key) => {
      const reaches = items.map((item) => ({ path: item.path, reach: item.keys.find((reach) => reach.keyId === key.id) })).filter((entry) => entry.reach && shared(entry.reach.state));
      return { key, reaches };
    }).filter((entry) => entry.reaches.length);
    people.replaceChildren(...(withAccess.length ? withAccess.map(({ key, reaches }) => {
      const how = reaches.length === items.length && reaches.every((entry) => entry.reach.state === "allowed")
        ? "Shared directly"
        : reaches.length === 1 && items.length === 1
          ? `Through ${folderLabel(reaches[0].reach.by)}`
          : `${reaches.length} of ${items.length} items`;
      const remove = el("button", { type: "button", class: "agent-share-remove" }, "Remove");
      remove.addEventListener("click", () => removeAccess(key, reaches, remove));
      return el("div", { class: "agent-access-key" },
        el("span", {}, el("strong", {}, key.name), el("span", { class: "muted" }, ` · ${scopesText(key)}`), el("br"), el("span", { class: "muted agent-share-how" }, how)),
        remove);
    }) : [el("p", { class: "muted" }, `No AI agent can reach ${count} yet.`)]));
    const others = keys.filter((key) => !withAccess.some((entry) => entry.key.id === key.id && entry.reaches.length === items.length));
    existing.replaceChildren(...others.map((key) => el("option", { value: String(key.id) }, `${key.name} · ${scopesText(key)}`)));
    existingRow.hidden = !others.length;
  };

  const load = async () => {
    const [listed, access] = await Promise.all([ctx.api("/api/agent-keys"), ctx.api("/api/agent-keys/access", { method: "POST", json: { paths } })]);
    const now = Math.floor(Date.now() / 1000);
    keys = listed.keys.filter((key) => !key.revokedAt && !(key.expiresAt && key.expiresAt <= now));
    items = access.items;
    paint();
  };

  /// Takes these items away from a key: an item given directly loses its entry, one reached
  /// through a folder is excluded. A key left with nothing else is revoked instead.
  const removeAccess = async (key, reaches, button) => {
    const direct = reaches.filter((entry) => entry.reach.state === "allowed").map((entry) => entry.path);
    const through = reaches.filter((entry) => entry.reach.state === "inside").map((entry) => entry.path);
    const onlyThese = key.folders.length && key.folders.every((folder) => direct.includes(folder));
    button.disabled = true;
    try {
      if (onlyThese) {
        if (!(await ctx.askConfirm(`“${key.name}” can reach nothing else. Revoke the key? Agents using it lose access at once.`, "Revoke"))) return;
        await ctx.api("/api/agent-keys/revoke", { method: "POST", json: { id: key.id } });
        ctx.toast(`Revoked “${key.name}”`);
      } else {
        if (direct.length) await ctx.api("/api/agent-keys/rules", { method: "POST", json: { paths: direct, keys: [key.id], rule: "clear" } });
        if (through.length) await ctx.api("/api/agent-keys/rules", { method: "POST", json: { paths: through, keys: [key.id], rule: "exclude" } });
        ctx.toast(through.length ? `Removed for “${key.name}”: excluded inside its folder` : `Removed for “${key.name}”`);
      }
      await load();
      changed();
    } catch (err) {
      ctx.toast(err.message, true);
    } finally {
      button.disabled = false;
    }
  };

  shareExisting.addEventListener("click", async () => {
    const id = Number(existing.value);
    if (!id) return;
    shareExisting.disabled = true;
    try {
      const result = await ctx.api("/api/agent-keys/rules", { method: "POST", json: { paths, keys: [id], rule: "allow" } });
      for (const note of result.notes || []) ctx.toast(note, true);
      if (!(result.notes || []).length) ctx.toast("Shared. It applies from the agent's next request.");
      await load();
      changed();
    } catch (err) {
      ctx.toast(err.message, true);
    } finally {
      shareExisting.disabled = false;
    }
  });

  create.addEventListener("click", async () => {
    if (!name.value.trim()) return ctx.toast("Give the key a name", true);
    create.disabled = true;
    try {
      const body = { name: name.value.trim(), level: level.value, approve: level.value !== "read", folders: paths };
      if (expires.value) body.expiresAt = Math.floor(Date.now() / 1000) + Number(expires.value) * DAY;
      const made = await ctx.api("/api/agent-keys", { method: "POST", json: body });
      secretHost.replaceChildren(secretCard(body.name, made.token));
      secretHost.scrollIntoView({ block: "nearest", behavior: "smooth" });
      await load();
      changed();
    } catch (err) {
      ctx.toast(err.message, true);
    } finally {
      create.disabled = false;
    }
  });

  const advanced = el("button", { type: "button", title: "Allow or exclude for every key or chosen ones" }, "Allow or exclude…");
  const dialog = el("dialog", { class: "workspace-editor agent-settings agent-access agent-share" },
    el("h3", {}, `Share with AI agents: ${title}`),
    el("p", { class: "muted" }, "An AI agent such as Claude can use what you share here over MCP, with a key. Hidden files and the Trash are never shared."),
    el("h3", {}, "Who has access"),
    people,
    existingRow,
    el("h3", {}, "New key for ", count),
    el("p", { class: "muted" }, "It reaches only ", count, ". Changes by an organising key wait for your approval."),
    el("div", { class: "agent-share-new" },
      el("label", { class: "agent-field" }, el("span", {}, "Name"), name),
      el("label", { class: "agent-field" }, el("span", {}, "Access"), level),
      el("label", { class: "agent-field" }, el("span", {}, "Expires"), expires)),
    el("div", { class: "agent-actions" }, create),
    secretHost,
    el("div", { class: "dialog-actions" }, advanced, el("span", { class: "spacer" }), el("button", { type: "button", onclick: () => dialog.close() }, "Done")));
  advanced.addEventListener("click", () => {
    dialog.close();
    accessDialog(paths, title).catch((err) => ctx.toast(err.message, true));
  });
  dialog.addEventListener("close", () => dialog.remove());
  document.body.append(dialog);
  dialog.showModal();
  try {
    await load();
  } catch (err) {
    dialog.close();
    throw err;
  }
}
