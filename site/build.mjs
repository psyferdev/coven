// Builds Coven's website into site/dist:
//
//   dist/index.html            the landing page (src/index.html)
//   dist/grimoire/…            the docs, from ../docs/**/*.md
//   dist/app/…                 the app, from ../crates/coven/web, talking to COVEN_NODE_URL
//   dist/vercel.json           headers for Vercel (security policy, caching)
//
//   COVEN_NODE_URL=https://node.example.org npm run build
//   COVEN_IPFS_GATEWAY=https://ipfs.io   (optional: where small media falls back to)
//
// Dev notes:
// - The docs stay plain Markdown so GitHub shows them too. Links between
//   them (`../devs/02-build-a-space.md`) become links between pages here.
// - The app is copied as it is, plus one classic script (config.js) that
//   sets `window.COVEN_NODE` before app.js runs (see web/endpoint.js).
// - Without COVEN_NODE_URL the landing page and the Grimoire still build;
//   the app then says no node is set.
// - The security policy allows exactly the node: fetches and its spaces'
//   frames go there and nowhere else.

import { cpSync, mkdirSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { marked } from "marked";

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, "..");
const docs = join(root, "docs");
const web = join(root, "crates", "coven", "web");
const out = join(here, "dist");
const node = (process.env.COVEN_NODE_URL || "").replace(/\/+$/, "");
const gateway = (process.env.COVEN_IPFS_GATEWAY || "").replace(/\/+$/, "");
if (gateway && !/^https?:\/\/[^/\s'";]+$/.test(gateway)) {
  throw new Error(`COVEN_IPFS_GATEWAY must look like https://ipfs.io, not ${gateway}`);
}
if (node && !/^https?:\/\/[^/]+$/.test(node)) {
  throw new Error(`COVEN_NODE_URL must look like https://node.example.org, not ${node}`);
}

rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });

// ── The Grimoire ───────────────────────────────────────────────────────
function walk(dir) {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    return statSync(path).isDirectory() ? walk(path) : name.endsWith(".md") ? [path] : [];
  });
}

const pages = walk(docs).map((path) => {
  const rel = relative(docs, path).replaceAll("\\", "/");
  const md = readFileSync(path, "utf8");
  const title = (md.match(/^# (.+)$/m) || [, "Coven"])[1];
  const lede = (md.match(/^\*([^*].+)\*$/m) || [, ""])[1];
  const target = rel === "README.md" ? "index.html" : rel.replace(/\.md$/, ".html");
  return { rel, md, title, lede, target };
});

const section = (rel) => (rel.startsWith("users/") ? "users" : rel.startsWith("devs/") ? "devs" : "home");
const order = (a, b) => a.rel.localeCompare(b.rel);

/** Relative link from one page to another. */
function linkFrom(from, to) {
  const depth = from.split("/").length - 1;
  return `${"../".repeat(depth)}${to}`;
}

function slug(text) {
  return text.toLowerCase().replace(/<[^>]+>/g, "").replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");
}

function nav(current) {
  const group = (name, label) => {
    const items = pages.filter((p) => section(p.rel) === name).sort(order);
    return `<div class="nav-group"><p class="nav-label">${label}</p><ol>${items
      .map((p) => `<li><a href="${linkFrom(current.target, p.target)}"${p === current ? ' aria-current="page"' : ""}>${p.title}</a></li>`)
      .join("")}</ol></div>`;
  };
  return `${group("users", "For everyone")}${group("devs", "For builders")}`;
}

const escapeHtml = (s) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

function renderDoc(page) {
  const renderer = new marked.Renderer();
  renderer.heading = ({ tokens, depth }) => {
    const text = marked.Parser.parseInline(tokens);
    if (depth === 1) return ""; // the page header shows it
    const id = slug(text);
    return `<h${depth} id="${id}"><a class="anchor" href="#${id}" aria-hidden="true">☽</a>${text}</h${depth}>`;
  };
  renderer.link = ({ href, tokens }) => {
    const text = marked.Parser.parseInline(tokens);
    let target = href;
    if (/^[^:]+\.md(#.*)?$/.test(href)) {
      target = href.replace(/README\.md/, "index.md").replace(/\.md(#|$)/, ".html$1");
    }
    const external = /^https?:/.test(target);
    return `<a href="${target}"${external ? ' rel="noopener"' : ""}>${text}</a>`;
  };
  // The lede line (*…*) right under the title is shown in the header.
  const body = page.md.replace(/^# .+\n+(\*[^*].+\*\n)?/m, "");
  const html = marked.parse(body, { renderer, gfm: true });
  const home = linkFrom(page.target, "../index.html");
  const css = linkFrom(page.target, "../site.css");
  const js = linkFrom(page.target, "../grimoire.js");
  const index = linkFrom(page.target, "index.html");
  const app = linkFrom(page.target, "../app/");
  return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>${escapeHtml(page.title)} · The Coven Grimoire</title>
<meta name="description" content="${escapeHtml(page.lede || "The Coven Grimoire")}">
<link rel="icon" href="${linkFrom(page.target, "../app/favicon.svg")}" type="image/svg+xml">
<link rel="stylesheet" href="${css}">
</head>
<body class="grimoire">
<a class="skip" href="#text">Skip to the text</a>
<header class="bar">
  <a class="mark" href="${home}"><span class="mark-moon" aria-hidden="true"></span>Coven</a>
  <nav class="bar-links" aria-label="Site"><a href="${index}">Grimoire</a><a href="${app}">Open the app</a></nav>
</header>
<div class="book">
  <details class="chapters" open>
    <summary>Chapters</summary>
    <nav aria-label="Chapters">${nav(page)}</nav>
  </details>
  <script src="${js}"></script>
  <main id="text" class="page">
    <header class="page-head">
      <p class="page-kicker">${section(page.rel) === "users" ? "For everyone" : section(page.rel) === "devs" ? "For builders" : "The Coven Grimoire"}</p>
      <h1>${page.title}</h1>
      ${page.lede ? `<p class="page-lede">${marked.parseInline(page.lede)}</p>` : ""}
    </header>
    <article class="prose">${html}</article>
    ${pager(page)}
  </main>
</div>
</body>
</html>
`;
}

function pager(page) {
  const list = pages.filter((p) => section(p.rel) === section(page.rel) && section(page.rel) !== "home").sort(order);
  const at = list.indexOf(page);
  if (at < 0) return "";
  const prev = list[at - 1];
  const next = list[at + 1];
  return `<nav class="pager" aria-label="Next and previous">${prev ? `<a href="${linkFrom(page.target, prev.target)}"><span>Before</span>${prev.title}</a>` : "<span></span>"}${
    next ? `<a class="next" href="${linkFrom(page.target, next.target)}"><span>Next</span>${next.title}</a>` : ""}</nav>`;
}

for (const page of pages) {
  const file = join(out, "grimoire", page.target);
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, renderDoc(page));
}

// ── The landing page and the site's style ──────────────────────────────
cpSync(join(here, "src"), out, { recursive: true });
cpSync(join(web, "fonts"), join(out, "fonts"), { recursive: true });
writeFileSync(join(out, "config.js"), `window.COVEN_NODE = ${JSON.stringify(node)};\n`);

// ── The app ────────────────────────────────────────────────────────────
const app = join(out, "app");
cpSync(web, app, { recursive: true });
writeFileSync(join(app, "config.js"), `// Written by site/build.mjs: the node this copy of the app talks to.\nwindow.COVEN_NODE = ${JSON.stringify(node)};\nwindow.COVEN_IPFS_GATEWAY = ${JSON.stringify(gateway)};\n`);
const appIndex = join(app, "index.html");
writeFileSync(
  appIndex,
  readFileSync(appIndex, "utf8").replace('<script type="module" src="app.js"></script>', '<script src="config.js"></script>\n  <script type="module" src="app.js"></script>'),
);

// ── Vercel ─────────────────────────────────────────────────────────────
const connect = node ? `'self' ${node}` : "'self'";
const policy = [
  "default-src 'self'",
  `connect-src ${connect}`,
  `frame-src ${node || "'none'"}`,
  `img-src 'self' data: blob:${node ? ` ${node}/media/` : ""}${gateway ? ` ${gateway}` : ""}`,
  `media-src 'self' blob:${node ? ` ${node}/media/` : ""}${gateway ? ` ${gateway}` : ""}`,
  "style-src 'self' 'unsafe-inline'",
  "font-src 'self'",
  "object-src 'none'",
  "base-uri 'none'",
  "frame-ancestors 'none'",
].join("; ");
writeFileSync(join(out, "vercel.json"), JSON.stringify({
  cleanUrls: false,
  headers: [
    {
      source: "/(.*)",
      headers: [
        { key: "Content-Security-Policy", value: policy },
        { key: "X-Content-Type-Options", value: "nosniff" },
        { key: "Referrer-Policy", value: "no-referrer" },
      ],
    },
    { source: "/fonts/(.*)", headers: [{ key: "Cache-Control", value: "public, max-age=31536000, immutable" }] },
  ],
}, null, 2));

console.log(`built ${pages.length} Grimoire pages, the landing page and the app into ${relative(root, out)}${node ? ` (node: ${node})` : " (no node set: the app will say so)"}`);
