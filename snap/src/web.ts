// The browser wallet's entry point: what crates/coven/web/wallet.js imports.
// `npm run build:web` bundles this (with the noble libraries) into
// crates/coven/web/vendor/coven-core.js. Edit coven.ts, not the bundle.

export {
  COINS,
  NETWORKS,
  SPACE_METHOD,
  SpellInput,
  addressOf,
  encodeCallBody,
  encodeDeployBody,
  encodeTransferBody,
  formatAmount,
  identityFromSeed,
  MEDIA_CID_PREFIX,
  MEDIA_METHOD,
  mediaAddInput,
  encodeCallWithBody,
  signSpellMessage,
  parseAmount,
  signBody,
  spaceCreateInput,
  spaceSetInput,
  spaceUpdateInput,
  STREAM_METHOD,
  streamLikeInput,
  streamNameInput,
  streamPostInput,
  streamProfileInput,
  txId,
} from './coven.ts';
export { bytesToHex, hexToBytes, utf8ToBytes } from '@noble/hashes/utils.js';
