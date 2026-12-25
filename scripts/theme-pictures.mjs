#!/usr/bin/env node
// The pictures of the themes that the phone app's picker shows (More ›
// Theme): the app's library in each, drawn by a browser with a pretend core,
// made-up titles and covers drawn here → mobile/public/themes/<key>.webp.
// Run it after changing a theme's colours (src/look.rs) or its styles
// (mobile/src/themes.css):
//
//   npm --prefix mobile ci
//   mkdir -p /tmp/looks
//   LIVE_TEST_DIR=/tmp/looks cargo test -p ichioshi phone_views -- --ignored
//   node scripts/theme-pictures.mjs /tmp/looks/looks.json [glass,neon,…]
//
// Needs Playwright with its Chromium (npm install -g playwright; npx
// playwright install chromium).
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { fileURLToPath, pathToFileURL } from "node:url";

const [file, only] = process.argv.slice(2);
if (!file) {
  console.error("usage: theme-pictures.mjs <looks.json> [themes]");
  process.exit(1);
}
const looks = JSON.parse(readFileSync(file)).filter((l) => !only || only.split(",").includes(l.key));
const mobile = fileURLToPath(new URL("../mobile/", import.meta.url));
const require = createRequire(import.meta.url);
let playwright;
try {
  playwright = require("playwright");
} catch {
  playwright = createRequire(process.execPath)(`${process.execPath}/../../lib/node_modules/playwright`);
}

// ── The covers: skies and what stands before them ─────────────────────

function chances(seed) {
  let s = seed;
  return () => ((s = (s * 16807) % 2147483647) / 2147483647);
}

const hills = (r, w, y, rise, color) => {
  let d = `M0 999V${y}`;
  for (let x = 0; x <= w; x += w / 7) d += `L${x} ${y - r() * rise}`;
  return `<path d="${d}V999z" fill="${color}"/>`;
};

const waves = (w, y, color) =>
  [0, 1, 2, 3].map((n) => {
    let d = `M0 999V${y + n * 26}`;
    for (let x = 0; x < w; x += 60) d += `q15 -${11 - n} 30 0t30 0`;
    return `<path d="${d}V999z" fill="${color}" opacity="${0.45 + n * 0.18}"/>`;
  }).join("");

const town = (r, w, y, color, lit) => {
  let out = "";
  for (let x = -10; x < w; ) {
    const wide = 26 + r() * 34, high = 60 + r() * 150;
    out += `<rect x="${x}" y="${y - high}" width="${wide}" height="999" fill="${color}"/>`;
    for (let a = x + 6; a < x + wide - 8; a += 11)
      for (let b = y - high + 10; b < y - 8; b += 15)
        if (r() < 0.42) out += `<rect x="${a}" y="${b}" width="5" height="7" fill="${lit}" opacity="${0.4 + r() * 0.6}"/>`;
    x += wide + 2;
  }
  return out;
};

const trees = (r, w, y, color) =>
  Array.from({ length: 13 }, (_, i) => {
    const x = (i * w) / 12 + r() * 16 - 8, h = 90 + r() * 120;
    return `<path d="M${x} ${y - h}l${h * 0.17} ${h * 0.42}h-${h * 0.07}l${h * 0.13} ${h * 0.4}H${x - h * 0.23}l${h * 0.13} -${h * 0.4}h-${h * 0.07}z" fill="${color}"/>`;
  }).join("") + `<rect y="${y - 22}" width="${w}" height="999" fill="${color}"/>`;

const lamp = (x, y, s, color, light) =>
  `<circle cx="${x}" cy="${y - 176 * s}" r="${92 * s}" fill="${light}" opacity=".2"/><circle cx="${x}" cy="${y - 176 * s}" r="${46 * s}" fill="${light}" opacity=".35"/>` +
  `<path d="M${x - 3 * s} ${y}V${y - 150 * s}h${6 * s}V${y}z" fill="${color}"/><path d="M${x - 13 * s} ${y - 150 * s}l-${5 * s} -${40 * s}h${36 * s}l-${5 * s} ${40 * s}z" fill="${light}"/><path d="M${x - 24 * s} ${y - 190 * s}L${x} ${y - 212 * s}l${24 * s} ${22 * s}z" fill="${color}"/>`;

// Someone in a long coat, their hair and scarf in the wind.
const someone = (x, y, s, color, scarf) =>
  `<g transform="translate(${x} ${y}) scale(${s})"><path d="M-13 0l3-44-13-6 6-58q3-16 17-18 16 2 19 18l9 58-15 6 4 44H4L0-40-4 0z" fill="${color}"/>` +
  `<circle cy="-140" r="15" fill="${color}"/><path d="M-15-140q-3-22 16-22 17 0 16 20 14 6 26 0-8 14-26 14l-12-14-14 2z" fill="${color}"/>` +
  `<path d="M-11-124q11 7 23 0l2 6q26 0 46-13-14 24-46 22-14 1-25-8z" fill="${scarf}"/></g>`;

const moon = (x, y, r, color) =>
  `<circle cx="${x}" cy="${y}" r="${r * 1.9}" fill="${color}" opacity=".12"/><circle cx="${x}" cy="${y}" r="${r}" fill="${color}"/>`;

const stars = (r, w, h) =>
  Array.from({ length: 60 }, () => `<circle cx="${r() * w}" cy="${r() * h}" r="${0.6 + r() * 1.5}" fill="#fff" opacity="${0.3 + r() * 0.7}"/>`).join("");

const lanterns = (r, w) =>
  Array.from({ length: 16 }, () => {
    const x = r() * w, y = 30 + r() * 330, s = 0.5 + r() * 1.1;
    return `<circle cx="${x}" cy="${y}" r="${34 * s}" fill="#ffb347" opacity=".18"/><path d="M${x - 11 * s} ${y - 15 * s}h${22 * s}l-${3 * s} ${30 * s}h-${16 * s}z" fill="#ffca70"/>`;
  }).join("");

const petals = (r, w, h, color) =>
  Array.from({ length: 34 }, () => `<ellipse cx="${r() * w}" cy="${r() * h}" rx="7" ry="3.6" fill="${color}" opacity="${0.5 + r() * 0.5}" transform="rotate(${r() * 180} ${r() * 6} 0)"/>`).join("");

const SHOWS = [
  ["Lamp Street", ["#132a4d", "#c86b5a", "#ffc58a"], (r, w) => stars(r, w, 200) + town(r, w, 420, "#0f1a33", "#ffd98a") + lamp(w * 0.72, 480, 1.35, "#080f1f", "#ffe3a0") + `<rect y="476" width="${w}" height="99" fill="#0a1226"/>` + someone(w * 0.45, 482, 1.15, "#060b17", "#e8574a")],
  ["Night Tide", ["#070d2a", "#1c3f79", "#5bb5c9"], (r, w) => stars(r, w, 300) + moon(w * 0.68, 150, 62, "#f4f1dc") + hills(r, w, 330, 70, "#0d2148") + waves(w, 350, "#0a1b3c") + someone(w * 0.33, 505, 1, "#04091a", "#7fe0ea")],
  ["The Paper Garden", ["#f3a7b4", "#f8d2b8", "#fff0d3"], (r, w) => moon(w * 0.3, 170, 80, "#fffaf0") + hills(r, w, 360, 90, "#d98a9c") + trees(r, w, 470, "#7f4a68") + petals(r, w, 560, "#fff5f2") + someone(w * 0.62, 520, 1.1, "#3b2039", "#f2607d")],
  ["Copper Sky", ["#4a1630", "#d2572f", "#ffc163"], (r, w) => moon(w * 0.5, 270, 96, "#ffe7ae") + hills(r, w, 350, 130, "#8a2d2f") + hills(r, w, 430, 100, "#4b1528") + someone(w * 0.5, 440, 0.95, "#1d0713", "#ffd27a")],
  ["Seven Lanterns", ["#120b2e", "#40206a", "#b7509a"], (r, w) => stars(r, w, 260) + lanterns(r, w) + hills(r, w, 440, 80, "#1a0d38") + someone(w * 0.36, 512, 0.95, "#090417", "#ffb347") + someone(w * 0.6, 516, 0.82, "#090417", "#7fd6ff")],
  ["Hollow Harbor", ["#0b2a2d", "#2b7a72", "#c5e6bd"], (r, w) => hills(r, w, 300, 120, "#1a5652") + town(r, w, 390, "#0c2f31", "#d9ffb8") + waves(w, 392, "#082326") + lamp(w * 0.2, 440, 1.1, "#041517", "#eaffbd")],
  ["Salt & Signal", ["#1a1c4f", "#5a5bd0", "#ffb0c6"], (r, w) => stars(r, w, 220) + moon(w * 0.24, 130, 44, "#ffe9f0") + waves(w, 380, "#20225f") + `<path d="M${w * 0.62} 395l12-250h34l12 250z" fill="#f2f0ff"/><path d="M${w * 0.62 + 6} 270h46l3 40h-52z" fill="#e9506d"/><path d="M${w * 0.62 + 24} 130L-60 60v90z" fill="#ffeec0" opacity=".45"/><rect x="${w * 0.62 + 8}" y="112" width="42" height="34" rx="4" fill="#ffd76a"/><path d="M${w * 0.62 + 2} 112l27-24 27 24z" fill="#e9506d"/>`],
  ["Moss & Iron", ["#0f2417", "#3f7a3d", "#dff0a0"], (r, w) => trees(r, w, 350, "#2a5a34") + trees(r, w, 440, "#143420") + someone(w * 0.52, 520, 1.25, "#07140c", "#e6b34a") + petals(r, w, 480, "#e9ffb0")],
  ["Winter Signal", ["#23345c", "#8fa9cf", "#eef3fb"], (r, w) => hills(r, w, 330, 150, "#c4d3ea") + trees(r, w, 440, "#40557f") + `<rect y="430" width="${w}" height="200" fill="#e7eef9"/>` + someone(w * 0.4, 512, 1.1, "#1c2748", "#e2494f") + petals(r, w, 560, "#ffffff")],
];

function drawing(i, w, h, lettered) {
  const [title, [a, b, c], scene] = SHOWS[i];
  const words = title.toUpperCase().split(" ");
  const lines = words.length > 2 ? [words.slice(0, -1).join(" "), words.at(-1)] : words;
  const name = lines
    .map((l, n) => `<text x="${w / 2}" y="${h - 78 - (lines.length - 1 - n) * 41}" font-size="${Math.min(42, (w * 1.42) / l.length)}">${l.replace("&", "&amp;")}</text>`)
    .join("");
  return (
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${w} ${h}" width="${w}" height="${h}"><defs>` +
    `<linearGradient id="s" x2="0" y2="1"><stop stop-color="${a}"/><stop offset=".6" stop-color="${b}"/><stop offset="1" stop-color="${c}"/></linearGradient>` +
    `<linearGradient id="d" x2="0" y2="1"><stop offset=".5" stop-opacity="0"/><stop offset="1" stop-opacity=".72"/></linearGradient></defs>` +
    `<rect width="${w}" height="${h}" fill="url(#s)"/>${scene(chances(i * 977 + 41), w)}` +
    (lettered ? `<rect width="${w}" height="${h}" fill="url(#d)"/><g fill="#fff" text-anchor="middle" font-family="Archivo Narrow, Arial Narrow, sans-serif" font-weight="700" letter-spacing="1">${name}</g>` : "") +
    `</svg>`
  );
}

// ── The library they're in ────────────────────────────────────────────

const status = (key, name) => ({ key, name });
const STATUSES = [status("watching", "Watching"), status("completed", "Completed"), status("planning", "Plan to watch"), status("watching", "Watching"), status("paused", "Paused"), status("completed", "Completed")];
const NATIVE = ["ランプどおり", "よるのしお", "かみのにわ", "あかがねのそら", "ななつのあかり", "うつろなみなと", "しおとしんごう", "こけとてつ", "ふゆのあいず"];
const EPISODES = [[7, 12], [12, 12], [0, 24], [4, 13], [9, 26], [24, 24]];

function view(theme) {
  const id = "x";
  return {
    dialog: null, discussion: null, downloading: 0, note: null, novel: null, reader: null, search: id, servers: false, tab: "library", theme,
    kind: { key: "anime", name: "Anime", choices: [{ id, key: "anime", name: "Anime", on: true }] },
    page: {
      kind: "library", adult_tab: false, empty: false, lists: true, listsLoading: false, to_calendar: id, summary: "9 series · 128 episodes · 61.2 GiB",
      about: { languages: "Japanese audio · English subtitles", change: { id, label: "Change" } },
      continue: [0, 1, 4].map((n) => ({ id: n, title: SHOWS[n][0], line: ["Resume episode 8 from 10:10", "Up next · Episode 3", "Up next · Episode 10"][n % 3], art: `http://art/wide/${n}`, progress: n ? 0 : 0.43, open: id, play: id })),
      series: SHOWS.map(([title], n) => {
        const [seen, all] = EPISODES[n % 6];
        return { id: n, title, native: NATIVE[n], cover: `http://art/${n}`, adult: false, airing: null, downloading: null, meta: `${all} episodes`, open: id, status: STATUSES[n % 6], type: "TV", watched: seen / all };
      }),
    },
  };
}

// ── Drawing ───────────────────────────────────────────────────────────

const { createServer } = await import(pathToFileURL(`${mobile}node_modules/vite/dist/node/index.js`));
const server = await createServer({ root: mobile, configFile: `${mobile}vite.config.ts`, logLevel: "error", server: { port: 5199, strictPort: false, hmr: false } });
await server.listen();
const url = server.resolvedUrls.local[0];
const browser = await playwright.chromium.launch();
const out = `${mobile}public/themes`;
mkdirSync(out, { recursive: true });

async function picture(theme) {
  const page = await browser.newPage({ viewport: { width: 360, height: 640 }, deviceScaleFactor: 2, reducedMotion: "reduce" });
  page.on("pageerror", (e) => console.error(theme.key, String(e)));
  await page.route("http://art/**", (route) => {
    const [, wide, n] = route.request().url().match(/art\/(wide\/)?(\d+)/);
    route.fulfill({ contentType: "image/svg+xml", body: wide ? drawing(+n, 960, 540, false) : drawing(+n, 380, 540, true) });
  });
  await page.addInitScript((v) => {
    let n = 0;
    window.__TAURI_INTERNALS__ = {
      transformCallback: () => ++n,
      invoke: async (c) => (c === "view" ? v : null),
      metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main" } },
    };
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  }, view(theme));
  await page.goto(url);
  await page.waitForSelector("main .grid .card");
  // (Its top's the same in every theme: the switch, the continue cards and
  // some posters say the most.)
  await page.addStyleTag({ content: "main .page > p, main .page > .search { display: none !important; }" });
  await page.evaluate(() => Promise.all([document.fonts.ready, ...[...document.images].map((i) => i.decode().catch(() => {}))]));
  await page.waitForTimeout(400);
  const png = (await page.screenshot({ type: "png" })).toString("base64");
  const webp = await page.evaluate(async (png) => {
    const image = new Image();
    image.src = `data:image/png;base64,${png}`;
    await image.decode();
    const canvas = Object.assign(document.createElement("canvas"), { width: 450, height: 800 });
    const c = canvas.getContext("2d");
    c.imageSmoothingQuality = "high";
    c.drawImage(image, 0, 0, 450, 800);
    return canvas.toDataURL("image/webp", 0.82).split(",")[1];
  }, png);
  writeFileSync(`${out}/${theme.key}.webp`, Buffer.from(webp, "base64"));
  await page.close();
}

const left = [...looks];
await Promise.all([1, 2, 3, 4].map(async () => { for (let l; (l = left.shift()); ) await picture(l); }));
await browser.close();
await server.close();
console.log(`${looks.length} pictures in ${out}`);
