// Draws the README pictures from the app's real window (ui/) with made-up links.
// Each one shows the version from Cargo.toml in its title bar, as the app does.
// scripts/set-version.sh runs this. By hand: node docs/screenshots/make.js
const { chromium } = require("playwright");
const fs = require("fs");
const path = require("path");

const root = path.resolve(__dirname, "../..");
const version = fs.readFileSync(`${root}/Cargo.toml`, "utf8").match(/^version = "(.+)"/m)[1];
const today = new Date();
const at = (hours, minutes) => new Date(today.getFullYear(), today.getMonth(), today.getDate(), hours, minutes).getTime();
const item = (kind, name, status, created_at) =>
  ({ id: name, kind, name, magnet: null, created_at, status, error: null, peer: "k", saved_to: null, reopen: false });
const base = {
  items: [], found: [], pairing_code: null, addresses: [], open_with: null, save_folder: null, port: 47126, problem: null,
  intake: { on: false, folder: null, delete_on_add: false, delete_on_remove: false }, intake_problem: null, clear_after: null,
};
const links = (last) => [
  item("magnet", "Blender Studio: Sprite Fright (4K)", last, at(9, 42)),
  item("torrent", "debian-13-amd64-netinst.iso", "opened", at(9, 38)),
  item("magnet", "ubuntu-26.04-desktop-amd64.iso", "opened", at(9, 15)),
];
const client = { ...base, role: "sender", name: "Office PC", peers: [{ key: "k", name: "Media server", online: true }] };
const server = { ...base, role: "receiver", name: "Media server", peers: [{ key: "k", name: "Office PC", online: true }] };

const pictures = {
  "client-and-server": [
    { title: "Client", snap: { ...client, items: links("received") } },
    { title: "Server", snap: { ...server, items: links("received") } },
  ],
  pairing: [
    { title: "Client", type: "482 913",
      snap: { ...client, peers: [], found: [{ id: "f", name: "Media server", addrs: ["192.168.1.20:47126"] }] } },
    { title: "Server", snap: { ...server, peers: [], pairing_code: "482913", addresses: ["192.168.1.20"] } },
  ],
};

async function windowShot(context, { snap, type }) {
  const page = await context.newPage();
  await page.addInitScript((snap) => {
    const answers = {
      snapshot: snap,
      update_status: { current: "", available: null, supported: false },
      system_status: { default_magnet: snap.role === "sender", default_torrent: snap.role === "sender", autostart: true, os: "" },
    };
    window.__TAURI__ = { core: { invoke: async (name) => answers[name] }, event: { listen: async () => {} } };
  }, snap);
  await page.goto(`file://${root}/ui/index.html`);
  await page.waitForSelector("header");
  await page.waitForFunction(() => [...document.images].every((i) => i.complete && i.naturalWidth));
  if (type) {
    await page.click("button.main");
    await page.fill("#code", type);
    await page.evaluate(() => document.activeElement.blur());
  }
  const height = await page.evaluate(() => Math.ceil(document.querySelector("main").getBoundingClientRect().height));
  const shot = await page.screenshot({ clip: { x: 0, y: 0, width: 480, height } });
  await page.close();
  return { height, url: `data:image/png;base64,${shot.toString("base64")}` };
}

(async () => {
  const browser = await chromium.launch();
  for (const colorScheme of ["light", "dark"]) {
    const dark = colorScheme === "dark";
    const context = await browser.newContext({ viewport: { width: 480, height: 1000 }, deviceScaleFactor: 2, colorScheme, locale: "en-US" });
    for (const [name, windows] of Object.entries(pictures)) {
      const shots = [];
      for (const w of windows) shots.push(await windowShot(context, w));
      const height = Math.max(...shots.map((s) => s.height));
      const page = await context.newPage();
      await page.setContent(`<style>
        body { margin: 0; font: 600 15px system-ui, sans-serif; color: ${dark ? "#e6eded" : "#17262b"}; background: transparent; }
        #all { display: inline-flex; gap: 28px; padding: 8px; }
        figure { margin: 0; } figcaption { text-align: center; margin-bottom: 10px; }
        .t { font-size: 13px; text-align: center; padding: 7px; background: ${dark ? "#24302f" : "#e3e8e9"}; }
        .b { height: ${height}px; }
        .w { width: 480px; overflow: hidden; border-radius: 10px; border: 1px solid ${dark ? "#3a4a4f" : "#c3cdd0"};
             background: ${dark ? "#12191b" : "#f6f7f7"}; } img { width: 480px; display: block; }
      </style><div id="all">${windows.map((w, i) => `<figure><figcaption>${w.title}</figcaption><div class="w"><div class="t">Torrent Link Relay ${version}</div><div class="b"><img src="${shots[i].url}"></div></div></figure>`).join("")}</div>`);
      await page.setViewportSize({ width: 1100, height: 900 });
      await page.locator("#all").screenshot({ path: `${root}/docs/images/${name}-${colorScheme}.png`, omitBackground: true });
      await page.close();
    }
    await context.close();
  }
  await browser.close();
})();
