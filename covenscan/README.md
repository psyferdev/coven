# Covenscan

The Coven explorer: blocks, transactions, accounts, holders and spells, read
live from a Coven node. Spell pages list the methods from the spell's ABI:
**Read** runs views through the node for free, **Write** sends calls through
Coven Wallet, and **Events** shows the spell's logs decoded. Transaction pages
decode the call and its events the same way.

Covenscan keeps no keys and has no server of its own: it is static files that
talk to the node from the visitor's browser.

## Build

```sh
COVEN_NODE_URL=https://your-node.example.org node build.mjs   # → dist/
```

`COVEN_NODE_URL` is the node the site reads by default. Visitors can pick
another under **Settings** or with `?node=https://…`.

The node must allow the site's origin:

```sh
coven gather --serve --public … --allow-origin https://covenscan.example.org
```

(On Railway, set the node service's `ALLOW_ORIGIN` variable.)

## Deploy on Vercel

Import the repository, set **Root Directory** to `covenscan`, and add the
environment variable `COVEN_NODE_URL`. `vercel.json` builds with
`node build.mjs`, serves `dist/`, and sends every path to `index.html` so links
like `/tx/0x…` work.

## Work on it

```sh
cd covenscan && node build.mjs && npx serve -s dist
```

The source runs as plain ES modules with no bundler: `src/app.js` (shell and
router), `src/pages.js`, `src/spell.js` (ABI forms and decoding),
`src/abi.js` (the encoding, same as `crates/spells/src/abi.rs`),
`src/node.js` and `src/wallet.js`.
