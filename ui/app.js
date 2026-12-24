"use strict";
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

let snap = null;
let system = { default_magnet: false, default_torrent: false, autostart: false, notifications: true, own_size: false, os: "" };
let view = "queue"; // or "settings" or "news"
let changes = ""; // CHANGELOG.md, once asked for
let pairingWith = null; // address list being paired with
let pairingNow = false;
let finishInSettings = false;
let update = { current: "", available: null, supported: false, auto: false, installing: false, news: false };

const STATUS = {
  sender: { waiting: "Waiting for the server", sending: "Sending", received: "Sent, opening", opened: "Opened on the server", failed: "Failed" },
  receiver: { waiting: "Waiting", sending: "Sending", received: "Opening", opened: "Opened", failed: "Failed" },
};

// Text always goes in as text, never as HTML: names come from the internet.
function el(tag, props, ...children) {
  const node = document.createElement(tag);
  for (const [k, v] of Object.entries(props || {})) {
    if (k.startsWith("on")) node.addEventListener(k.slice(2), v);
    else if (k === "class") node.className = v;
    else if (k in node) node[k] = v;
    else node.setAttribute(k, v);
  }
  node.append(...children.flat().filter((c) => c !== null && c !== undefined && c !== false));
  return node;
}

let noticeTimer;
function notice(message) {
  const box = document.getElementById("notice");
  box.textContent = String(message);
  box.hidden = false;
  clearTimeout(noticeTimer);
  noticeTimer = setTimeout(() => { box.hidden = true; }, 9000);
}

async function call(command, args) {
  try {
    return await invoke(command, args);
  } catch (e) {
    notice(e);
    return undefined;
  }
}

function button(label, onclick, cls, extra) {
  return el("button", { class: cls || "", type: "button", onclick, ...extra }, label);
}

function render() {
  if (!snap) return;
  // Don't rebuild under someone's fingers; keep typed text and focus.
  const active = document.activeElement;
  const kept = {};
  document.querySelectorAll("input[id]").forEach((i) => { kept[i.id] = i.value; });
  const focus = active && active.id ? [active.id, active.selectionStart, active.selectionEnd] : null;

  const page = snap.role === "unset" ? chooseRole() : view === "settings" ? settings() : view === "news" ? news() : queue();
  document.getElementById("app").replaceChildren(...page.flat().filter(Boolean));

  for (const [id, value] of Object.entries(kept)) {
    const input = document.getElementById(id);
    if (input) input.value = value;
  }
  if (focus) {
    const again = document.getElementById(focus[0]);
    if (again) {
      again.focus();
      if (again.setSelectionRange && focus[1] !== null && focus[1] !== undefined) again.setSelectionRange(focus[1], focus[2]);
    }
  }
}

function chooseRole() {
  const choice = (role, title, text) =>
    el("button", { class: "choice", type: "button", onclick: () => call("set_role", { role }) },
      roleImage(role), el("span", {}, el("strong", {}, title), el("span", { class: "soft" }, text)));
  return [
    el("h1", {}, "What should this computer do?"),
    choice("sender", "Client", "For the computer you browse on. Magnet links and .torrent files you click there go to the server."),
    choice("receiver", "Server", "For the computer with your torrent app. Links from the client open there as if you had clicked them."),
  ];
}

function header(title, action) {
  return el("header", {}, el("h1", {}, title), action);
}

// The arrow goes into the screen where links are sent, and out where they arrive.
const imageFor = (role) => (role === "receiver" ? "receive.svg" : "send.svg");
const roleImage = (role) => el("img", { class: "role", src: imageFor(role), alt: "" });

// One element for good, so it doesn't flicker when the page is redrawn.
const logoImage = el("img", { class: "logo", alt: "" });
function logo() {
  const src = imageFor(snap.role);
  if (logoImage.getAttribute("src") !== src) logoImage.src = src;
  return logoImage;
}

function peerLine() {
  const sender = snap.role === "sender";
  if (!snap.peers.length) return null;
  return snap.peers.map((p) =>
    el("div", { class: "state" }, el("span", { class: "dot" + (p.online ? " on" : "") }),
      p.online ? `Connected to ${p.name}` : sender ? `${p.name} is not reachable. Links will wait here.` : `${p.name} is not connected`));
}

function queue() {
  const sender = snap.role === "sender";
  const paired = snap.peers.length > 0;
  const done = snap.items.filter((i) => i.status === "opened").map((i) => i.id);
  return [
    logo(),
    el("div", { class: "mode" }, el("strong", {}, sender ? "Client" : "Server"), sender ? "Sends links to the server" : "Opens links from the client"),
    header(sender ? "Links to send" : "Received links", button("Settings", showSettings)),
    updateBanner(),
    newsBanner(),
    snap.intake_problem && sender && el("section", { class: "problem" }, snap.intake_problem),
    snap.problem && el("section", { class: "problem" }, snap.problem),
    !paired || snap.pairing_code ? (sender ? pairSender() : pairReceiver()) : null,
    paired && todo(),
    paired && el("section", {}, peerLine()),
    snap.items.length
      ? el("section", {},
          el("div", { class: "rows" }, snap.items.map(itemRow)),
          done.length > 0 && el("div", { class: "form" }, button(`Clear ${done.length} opened`, () => call("delete", { ids: done }))))
      : el("section", { class: "empty" }, el("p", {}, sender ? "Nothing here yet. Click a magnet link or open a .torrent file." : "Nothing has arrived yet.")),
    sender && addForm(),
  ];
}

function itemRow(i) {
  const words = STATUS[snap.role][i.status];
  const retry = i.reopen ? null
    : i.status === "failed" ? button("Try again", () => call("retry", { id: i.id }), "link")
    : i.status === "opened" ? button("Open again", () => call("retry", { id: i.id }), "link") : null;
  return el("div", { class: "row item" },
    el("div", { class: "grow" },
      el("div", { class: "name" }, i.name),
      el("div", { class: "status " + i.status }, i.error ? `${words}: ${i.error}` : words),
      el("div", { class: "soft status" }, `${i.kind === "magnet" ? "Magnet link" : "Torrent file"}, ${new Date(i.created_at).toLocaleString([], { dateStyle: "medium", timeStyle: "short" })}`),
      i.saved_to && el("div", { class: "soft path" }, `Saved to ${i.saved_to}`)),
    snap.role === "sender"
      ? el("div", { class: "links" }, retry, button("Open here", () => call("open_here", { id: i.id }), "link", { "aria-label": `Open ${i.name} on this computer` }))
      : retry,
    button("Remove", () => call("delete", { ids: [i.id] }), "link", {
      "aria-label": `Remove ${i.name}`,
      title: i.original && snap.intake.delete_on_remove ? `Also deletes ${i.original}` : "",
    }));
}

function addForm() {
  return el("section", {},
    el("h2", {}, "Add by hand"),
    el("p", { class: "soft" }, "Paste a magnet link, or drop .torrent files on this window."),
    el("form", { class: "form", onsubmit: async (e) => {
      e.preventDefault();
      const input = document.getElementById("paste");
      if (input.value.trim() && (await call("add_text", { text: input.value })) !== undefined) input.value = "";
    } },
      el("input", { id: "paste", type: "text", placeholder: "magnet:?xt=…", "aria-label": "Magnet link", autocomplete: "off", spellcheck: false }),
      el("button", { class: "main", type: "submit" }, "Add")),
    el("div", { class: "form" }, button("Choose .torrent files", () => call("pick_torrents"))));
}

function updateBanner() {
  if (!update.available) return null;
  return el("section", {}, el("div", { class: "row" },
    el("div", { class: "grow" }, el("h2", {}, `Version ${update.available} is available`),
      el("div", { class: "soft" }, updateText())),
    updateButton()));
}

function newsBanner() {
  if (!update.news || update.available) return null;
  return el("section", {}, el("div", { class: "row" },
    el("h2", { class: "grow" }, `Torrent Link Relay is now version ${update.current}`),
    button("Dismiss", () => call("seen_news"), "link"),
    button("What's new", showNews)));
}

function showSettings() {
  view = "settings";
  refreshSystem();
  render();
}

async function showNews() {
  changes = (await call("changelog")) || "";
  view = "news";
  render();
  scrollTo(0, 0);
  call("seen_news");
}

// Shows the headings and lists that CHANGELOG.md is made of.
function news() {
  const versions = changes.split(/^## /m).slice(1).map((part) => {
    const [title, ...lines] = part.trim().split("\n");
    const points = lines.filter((l) => l.startsWith("- ")).map((l) => el("li", {}, l.slice(2).replace(/[*`]/g, "")));
    return el("section", {}, el("h2", {}, title), el("ul", {}, points));
  });
  return [header("What's new", button("Done", () => { view = "queue"; render(); })), ...versions];
}

function updateText() {
  if (update.installing) return "Downloading. Torrent Link Relay restarts when it's done.";
  return update.auto ? "It installs by itself when you're not using this window." : "Torrent Link Relay restarts to install it. Your list and pairing stay.";
}

function updateButton() {
  return button(update.installing ? "Updating…" : "Update now", () => call("install_update"), "main", { disabled: update.installing });
}

async function checkUpdate() {
  const now = await call("check_update");
  if (!now) return;
  update = now;
  if (!now.available) notice("You have the latest version.");
  render();
}

// Remaining setup, shown only while something is missing.
function todo() {
  const sender = snap.role === "sender";
  const steps = [];
  const isDefault = system.default_magnet && system.default_torrent;
  if (sender && !isDefault) {
    steps.push(el("div", { class: "row" },
      el("div", { class: "grow" }, el("h2", {}, "Send links when you click them"),
        el("div", { class: "soft" }, finishInSettings
          ? "In the settings window that opened, choose Torrent Link Relay for magnet and .torrent. Come back here when it's done."
          : "Make Torrent Link Relay the default app for magnet links and .torrent files on this computer.")),
      button("Make default", makeDefault, "main")));
  }
  if (!sender && !snap.open_with && (system.default_magnet || system.default_torrent)) {
    steps.push(el("div", { class: "row" },
      el("div", { class: "grow" }, el("h2", {}, "Choose your torrent app"),
        el("div", { class: "soft" }, "Torrent Link Relay is the default for these links here, so it needs to know where to pass them.")),
      button("Choose app", () => call("pick_app"), "main")));
  }
  if (!system.autostart) {
    steps.push(el("div", { class: "row" },
      el("div", { class: "grow" }, el("h2", {}, "Start when you log in"),
        el("div", { class: "soft" }, sender ? "Waiting links are sent without opening the app first." : "Links can only arrive while Torrent Link Relay is running.")),
      button("Turn on", () => setAutostart(true), "main")));
  }
  return steps.length ? el("section", {}, steps) : null;
}

function pairReceiver() {
  if (snap.pairing_code) {
    const c = snap.pairing_code;
    return el("section", {},
      el("h2", {}, "Type this code on the client"),
      el("div", { class: "code-shown" }, `${c.slice(0, 3)} ${c.slice(3)}`),
      el("p", { class: "soft" }, `This server is called ${snap.name}. The code works once and for 10 minutes.`),
      snap.addresses.length > 0 && el("div", { class: "address" },
        el("div", {}, "IP address: ", el("strong", {}, snap.addresses[0])),
        el("div", { class: "soft" }, "Type it on the client if this server isn't in its list."
          + (snap.addresses.length > 1 ? ` If it doesn't work, try ${snap.addresses.slice(1).join(" or ")}.` : ""))),
      button("Cancel", () => call("close_pairing")));
  }
  return el("section", {},
    el("h2", {}, "Connect the client"),
    el("p", { class: "soft" }, "Install Torrent Link Relay there too, choose Client, then type the code shown here. You only do this once."),
    button("Show code", () => call("open_pairing"), "main"));
}

function pairSender() {
  const pair = async (id, addrs) => {
    if (pairingNow) return;
    pairingNow = true;
    const target = addrs || [document.getElementById("address").value];
    const code = document.getElementById(id).value;
    render();
    if ((await call("pair", { addrs: target, code })) !== undefined) { pairingWith = null; refreshSystem(); }
    pairingNow = false;
    render();
  };
  // Pairs by itself once everything is filled in. While an address is still
  // being typed its start can look complete, so that waits until it's left.
  const pairIfReady = (id, addrs) => {
    const code = document.getElementById(id).value.replace(/\D/g, "");
    const ready = addrs || /^\s*\d{1,3}(\.\d{1,3}){3}(:\d+)?\s*$/.test(document.getElementById("address").value);
    if (code.length === 6 && ready) pair(id, addrs);
  };
  const codeForm = (id, addrs) => el("form", { class: "form", onsubmit: (e) => { e.preventDefault(); pair(id, addrs); } },
    !addrs && el("input", { id: "address", type: "text", onchange: () => pairIfReady(id, addrs), placeholder: "IP address", "aria-label": "IP address", autocomplete: "off" }),
    el("input", { id, class: "code", type: "text", oninput: () => pairIfReady(id, addrs), inputMode: "numeric", placeholder: "Code", "aria-label": "Pairing code", autocomplete: "off", maxLength: 7 }),
    el("button", { class: "main", type: "submit", disabled: pairingNow }, pairingNow ? "Pairing…" : "Pair"));

  return el("section", {},
    el("h2", {}, "Connect to the server"),
    el("p", { class: "soft" }, "Open Torrent Link Relay on it, choose Server, and press Show code."),
    el("div", { class: "rows" },
      snap.found.map((f) => el("div", {},
        el("div", { class: "row" }, el("div", { class: "grow name" }, f.name),
          pairingWith !== f.id && button("Pair", () => { pairingWith = f.id; render(); document.getElementById("code").focus(); }, "main")),
        pairingWith === f.id && codeForm("code", f.addrs))),
      !snap.found.length && el("div", { class: "soft" }, "Looking on your home network…"),
      pairingWith === "manual"
        ? el("div", {}, codeForm("manual-code", null))
        : el("div", {}, button("Enter an IP address instead", () => { pairingWith = "manual"; render(); document.getElementById("address").focus(); }, "link"))));
}

function settings() {
  const sender = snap.role === "sender";
  const setting = (title, text, ...actions) => el("div", { class: "row" },
    el("div", { class: "grow" }, el("h2", {}, title), el("div", { class: "soft path" }, text)), ...actions);
  const isDefault = system.default_magnet && system.default_torrent;
  return [
    header("Settings", button("Done", () => { view = "queue"; render(); })),
    about(),
    el("section", {},
      el("h2", {}, "This computer's name"),
      el("form", { class: "form", onsubmit: (e) => { e.preventDefault(); call("set_name", { name: document.getElementById("name").value }); } },
        el("input", { id: "name", type: "text", value: snap.name, maxLength: 60, "aria-label": "This computer's name" }),
        el("button", { type: "submit" }, "Save"))),
    el("section", {},
      sender && setting("Default app for magnet links and .torrent files", isDefault ? "Torrent Link Relay is the default here." : `Magnet links: ${system.default_magnet ? "yes" : "no"}. Torrent files: ${system.default_torrent ? "yes" : "no"}.`,
        !isDefault && button("Make default", makeDefault)),
      setting(sender ? "Open here with" : "Open links with", snap.open_with ? snap.open_with.path : sender && isDefault ? "Asks the first time you press Open here" : "This computer's default torrent app",
        snap.open_with && button(sender && isDefault ? "Clear" : "Use default", () => call("clear_app")), button("Choose app", () => call("pick_app"))),
      snap.open_with && system.os !== "macos" && appOptions(),
      !sender && setting("Save .torrent files to", snap.save_folder || "Not saved. Files are only passed to your torrent app.",
        snap.save_folder && button("Don't save", () => call("clear_folder")), button("Choose folder", () => call("pick_folder"))),
      setting("Start when you log in", system.autostart ? "On" : "Off", button(system.autostart ? "Turn off" : "Turn on", () => setAutostart(!system.autostart))),
      setting("Notifications", system.notifications ? "Shown when links are opened, waiting or failed, unless you're looking at this window." : "Off",
        button(system.notifications ? "Turn off" : "Turn on", async () => { await call("set_notifications", { on: !system.notifications }); refreshSystem(); })),
      setting("Clear opened links", clearText(), clearChoice()),
      system.own_size && setting("Window size", "You chose it. It can also follow what's on the page.",
        button("Fit to page", async () => { await call("follow_page"); refreshSystem(); }))),
    sender && watching(setting),
    el("section", {},
      el("h2", {}, sender ? "Server" : "Clients"),
      snap.peers.length === 0 && el("div", { class: "soft" }, "None paired yet."),
      snap.peers.map((p) => el("div", { class: "row" }, el("div", { class: "grow name" }, p.name), button("Forget", () => call("unpair", { key: p.key }), "link", { "aria-label": `Forget ${p.name}` }))),
      !sender && el("div", { class: "form" }, button("Pair another client", async () => { if (await call("open_pairing")) { view = "queue"; render(); } }))),
    el("section", {}, el("div", { class: "row" }, roleImage(snap.role),
      el("div", { class: "grow" }, el("h2", {}, sender ? "This computer is the client" : "This computer is the server"),
        el("div", { class: "soft" }, `${sender ? "It sends links to the server." : "It opens links from the client."} If you switch, it remembers the pairing and list for when you switch back.`)),
      button(sender ? "Switch to server" : "Switch to client", async () => {
        await call("set_role", { role: sender ? "receiver" : "sender" });
        view = "queue";
        refreshSystem();
      }))),
  ];
}

// How long opened links stay in the list, in seconds. The shortest leaves time
// to see them, and for the other computer and the notification to catch up.
const CLEAR = [[null, "Never"], [60, "Once opened"], [86400, "After a day"], [604800, "After a week"], [2592000, "After a month"]];

function clearText() {
  if (snap.clear_after === null) return "Links stay in the list until you remove them.";
  const files = snap.role === "sender" && snap.intake.on && snap.intake.delete_on_remove && !snap.intake.delete_on_add;
  return `${snap.clear_after === 60 ? "They go about a minute after opening." : "Counted from when each link was opened."} They're cleared from the client and the server. Your torrents stay.${files ? " The .torrent files are deleted too, as chosen below." : ""}`;
}

function clearChoice() {
  return el("select", { id: "clear", "aria-label": "Clear opened links", onchange: (e) => call("set_clear_after", { seconds: CLEAR[e.target.selectedIndex][0] }) },
    CLEAR.map(([seconds, label]) => el("option", { selected: seconds === snap.clear_after }, label)));
}

// Sending new .torrent files from a folder on the client.
function watching(setting) {
  const now = snap.intake;
  const change = async (part) => { await call("set_intake", { intake: { ...now, ...part } }); render(); };
  const tick = (key, label, disabled) => el("label", { class: "option" + (disabled ? " soft" : "") },
    el("input", { type: "checkbox", checked: now[key], disabled, onchange: (e) => change({ [key]: e.target.checked }) }), label);
  const toggle = button(now.on ? "Turn off" : "Turn on", () => change({ on: !now.on }), "", { "aria-label": `${now.on ? "Turn off" : "Turn on"} sending new .torrent files` });
  return el("section", {},
    setting("Send new .torrent files by itself", now.on
      ? "Files that were already in the folder are left alone."
      : "Watches a folder, such as Downloads, so you don't have to open each file.", toggle),
    now.on && setting("Folder to watch", now.folder, button("Choose folder", () => call("pick_intake_folder"))),
    now.on && el("div", { class: "row" }, el("div", { class: "grow" },
      el("h2", {}, "Clean up"),
      tick("delete_on_add", "Delete the file once it's in the list"),
      tick("delete_on_remove", "Delete the file when I remove it from the list", now.delete_on_add),
      el("div", { class: "soft path" }, `Deleted files go to the ${system.os === "windows" ? "Recycle Bin" : "Trash"}. Torrent Link Relay keeps its own copy until you remove it from the list.`))),
    snap.intake_problem && el("div", { class: "status failed" }, snap.intake_problem));
}

function about() {
  const auto = el("label", { class: "tick" },
    el("input", { type: "checkbox", checked: update.auto, onchange: (e) => call("set_auto_update", { on: e.target.checked }) }), "Auto update");
  const action = update.supported && el("div", { class: "stack" },
    update.available ? updateButton() : button("Check for updates", checkUpdate), auto);
  return el("section", { class: "about" },
    el("h2", {}, "About"),
    el("div", { class: "row" }, roleImage(snap.role),
      el("div", { class: "grow" },
        el("strong", {}, `Torrent Link Relay ${update.current}`),
        update.available && el("div", {}, `Version ${update.available} is available. ${updateText()}`),
        el("div", { class: "soft credit" }, "Created by Claude, prompted by Gergith. December 2026."),
        el("div", { class: "inline" }, button("What's new", showNews, "link"), button("GitHub page", () => call("open_project_page"), "link"))),
      action));
}

function appOptions() {
  const shown = snap.open_with.options.map((o) => (/\s/.test(o) ? `"${o}"` : o)).join(" ");
  return el("div", { class: "row" }, el("div", { class: "grow" },
    el("h2", {}, "Extra command line options"),
    el("div", { class: "soft" }, "Added before the link. For qBittorrent, --skip-dialog=true adds torrents without asking."),
    el("form", { class: "form", onsubmit: async (e) => {
      e.preventDefault();
      if ((await call("set_app_options", { options: document.getElementById("options").value })) !== undefined) notice("Options saved");
    } },
      el("input", { id: "options", type: "text", value: shown, "aria-label": "Extra command line options", autocomplete: "off", spellcheck: false }),
      el("button", { type: "submit" }, "Save"))));
}

async function makeDefault() {
  finishInSettings = (await call("make_default")) === true;
  refreshSystem();
}

async function setAutostart(on) {
  await call("set_autostart", { on });
  refreshSystem();
}

async function refreshSystem() {
  const now = await call("system_status");
  if (now) { system = now; render(); }
}

async function start() {
  await listen("changed", (e) => { snap = e.payload; render(); });
  await listen("update", (e) => { update = e.payload; render(); });
  await listen("notice", (e) => notice(e.payload));
  await listen("tauri://drag-enter", () => document.body.classList.add("dropping"));
  await listen("tauri://drag-leave", () => document.body.classList.remove("dropping"));
  await listen("tauri://drag-drop", (e) => {
    document.body.classList.remove("dropping");
    const paths = e.payload.paths.filter((p) => p.toLowerCase().endsWith(".torrent"));
    if (snap && snap.role === "sender" && paths.length) call("add_files", { paths });
  });
  // The tray menu can ask for a page, also before this window existed.
  const showWanted = async () => { if ((await invoke("wanted_page")) === "settings" && snap.role !== "unset") showSettings(); };
  snap = await invoke("snapshot");
  update = await invoke("update_status");
  render();
  refreshSystem();
  await listen("wanted", showWanted);
  await showWanted();
  // The window follows the height of the page until the user resizes it.
  new ResizeObserver(([page]) => {
    invoke("page_height", { height: Math.ceil(page.borderBoxSize[0].blockSize) });
  }).observe(document.getElementById("app"));
  // Defaults can change in the system settings while we're in the background.
  window.addEventListener("focus", refreshSystem);
}
start().catch(notice);
