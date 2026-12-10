// Builds Covenscan into dist/: the files in src/, plus config.js naming the
// node to read (COVEN_NODE_URL). Nothing is bundled; the browser loads the
// modules as they are.
//
//   COVEN_NODE_URL=https://coven.up.railway.app node build.mjs

import { cpSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const out = join(here, "dist");
const node = (process.env.COVEN_NODE_URL || "").trim().replace(/\/+$/, "");

if (node && !/^https?:\/\/[^\s"'`\\]+$/.test(node)) {
  console.error(`COVEN_NODE_URL is not a URL: ${node}`);
  process.exit(1);
}

rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });
cpSync(join(here, "src"), out, { recursive: true });
writeFileSync(
  join(out, "config.js"),
  `// Written by build.mjs. The node Covenscan reads unless a visitor picks another.\nexport const DEFAULT_NODE = ${JSON.stringify(node)};\n`,
);
console.log(`Built Covenscan into dist/, reading ${node || "no node (visitors choose one in Settings)"}.`);
