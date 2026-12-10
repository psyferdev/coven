# Media and IPFS

*Pictures, video and sound: a hash on the chain, the file beside it, and the small ones on IPFS too.*

The chain never stores a picture. It stores the picture's **CID**, a name
made from its bytes, along with who paid, how big it is and what kind of
file it is. The bytes live in the node's media store. Because the name is the
hash, anyone can check that a file is the one the chain paid for, wherever
it came from.

## The life of a file

1. **Shrink it in the browser.** Pictures become WebP, at most 2048 pixels
   on the long side. Video becomes AV1 (or VP9 where AV1 is missing) with
   Opus sound in WebM, at most 1280 pixels on the long side, using WebCodecs.
   If the result is not smaller, the original is kept. GIF and SVG are kept
   as they are.
2. **Name it.** The CID is CIDv1, `raw` codec, sha2-256: the bytes
   `01 55 12 20` and the file's SHA-256, written as `b` + base32 (it starts
   `bafkrei`).
3. **Pay for it.** A call to the built-in **Media** spell, `ADD(cid, size,
   type)`, signed by the uploader. The same bytes always give the same CID,
   so a file someone already paid for is never paid for again: just use it.
4. **Upload it.** `POST /api/media/upload?cid=…` with the bytes. The node
   keeps only files the chain has paid for, and only bytes that hash to the
   CID.
5. **Show it.** `GET /media/<cid>` serves it with the type the chain
   recorded.

> **Paid for, not deleted.** The record of who added a file stays on the
> chain for good. Whether a node keeps the bytes is that node's choice.

## Costs and limits

| | |
|---|---|
| Size charge | 25 gas per KiB (0.00025 SBBT per KiB), plus the call itself |
| A 40 KB picture | about 0.04 SBBT in all |
| A 1.4 MB video | about 0.4 SBBT |
| Largest file | 32 MiB (819,200 gas, so it fits in one transaction) |
| Types | `image/…`, `video/…`, `audio/…`, `font/…`, `application/pdf` |

The size charge is gas, so like every fee it goes to the validators. Types
are checked by the spell: no HTML and no scripts, only what a browser shows
by itself.

## IPFS: offloading the small ones

A file of up to **1 MiB** is exactly one IPFS raw block, and its Coven CID is
the same CID IPFS gives it. Start the node with an IPFS daemon beside it:

```sh
ipfs daemon &
coven gather --serve --data ./coven-data --ipfs http://127.0.0.1:5001
```

- Every small upload is put on IPFS (`block/put`, pinned), and IPFS must
  agree on the CID.
- The node then **keeps no copy** of it: that is the offload. Add
  `--ipfs-keep` to keep one anyway.
- When someone asks for an offloaded file, the node fetches it from IPFS
  (`block/get`), checks the hash, and keeps it in a small cache.
- If IPFS is down during an upload, the node keeps the file itself and says
  so (`ipfs_error` in the reply). Nothing is lost.
- Files over 1 MiB always stay on the node.

Pages can also fall back to a public gateway for small files the node cannot
serve. Pass `--ipfs-gateway https://ipfs.io` to the node, or
`COVEN_IPFS_GATEWAY=https://ipfs.io` to the site build. It is added to the
pages' CSP, and `<img>` and `<video>` switch to `<gateway>/ipfs/<cid>` on
error.

> The IPFS client speaks Kubo's RPC (`/api/v0/block/put`,
> `/api/v0/block/get`). It is tested against a stand-in, not a real Kubo
> daemon yet.

## In Streams

The post box has **+ Media**: up to four pictures, videos or sounds per post.
Each is shrunk as soon as it is picked, and the box shows the before and
after sizes. Posting asks you to sign once per new file, then once for the
post. A post's `media` field holds the CIDs, separated by spaces. A profile
picture is a 400×400 WebP, and the profile's `avatar` is its CID.

## In a space

```js
const url = coven.media.url("bafkrei…");     // the file's address on this node
const meta = await coven.media.info("bafkrei…"); // { known, type, size, owner, slot }
document.body.append(coven.media.show("bafkrei…", { alt: "the moon garden" }));
```

A space's CSP allows pictures, video and fonts from the node's `/media/`
(and the gateway, if one is set).

## The API

| | |
|---|---|
| `POST /api/media/quote?from=` | body `cid`, `size`, `type`: gas, fee, the call bytes, or `exists: true` |
| `POST /api/media/send?from=` | **devnet**: the node signs the `ADD` |
| `GET /api/media/info?cid=` | `known`, `type`, `size`, `owner`, `slot`, `url`, `ipfs` (small enough for IPFS) |
| `GET /api/media/mine?who=&start=` | the files an account paid for, newest first |
| `POST /api/media/upload?cid=` | the bytes (up to 32 MiB). `409` until the payment lands |
| `GET /media/<cid>` | the file: `Range` for seeking, cached for a year, any site may read it |

Files are served with `X-Content-Type-Options: nosniff` and a sandbox CSP, so
an SVG opened on its own runs no script.

## Where it lives

| | |
|---|---|
| The spell | `crates/spells/src/media.rs` |
| The store, uploads, IPFS | `crates/coven/src/node/media.rs` |
| Shrinking, naming, keeping, showing | `crates/coven/web/media.js` |
| The video encoder | `crates/coven/web/vendor/mediabunny.js` ([Mediabunny](https://github.com/Vanilagy/mediabunny), MPL-2.0, built by `npm run build:media` in `snap/`) |
