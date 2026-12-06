// The two fixture files shared with the Rust chain tests
// (crates/chain/tests/snap.rs). Each side signs a transfer and the other
// side must accept it, byte for byte.
//
//   snap-vector.txt   made HERE, checked by Rust
//   rust-vector.txt   made by Rust (`cargo test -p coven-chain --test snap
//                     -- --ignored make_the_rust_vector`), checked HERE

import { bytesToHex, hexToBytes } from '@noble/hashes/utils.js';
import { readFileSync, writeFileSync } from 'node:fs';

import {
  COINS,
  encodeTransferBody,
  identityFromSeed,
  parseTransferParams,
  signTransfer,
  type TransferRequest,
} from '../src/coven.ts';

export const FIXTURES = new URL('../../crates/chain/tests/fixtures/', import.meta.url);

/** The seed every vector uses: bytes 0, 1, 2, ... 31. */
export const SEED = Uint8Array.from({ length: 32 }, (_, i) => i);

/** Plain `key=value` lines, in the order given. */
export function readVector(name: string): Record<string, string> {
  const out: Record<string, string> = {};
  for (const line of readFileSync(new URL(name, FIXTURES), 'utf8').split('\n')) {
    const at = line.indexOf('=');
    if (at > 0) {
      out[line.slice(0, at)] = line.slice(at + 1).trim();
    }
  }
  return out;
}

export function requestOf(vector: Record<string, string>): TransferRequest {
  return parseTransferParams({
    network: vector.network,
    nonce: vector.nonce,
    coin: vector.coin,
    to: vector.to,
    amount: vector.amount,
  });
}

/** What `snap-vector.txt` must contain: deterministic, so a change shows up in review. */
export function makeSnapVector(): string {
  const identity = identityFromSeed(SEED);
  const fields = {
    network: 'testnet',
    nonce: '3',
    coin: 'sabbat',
    to: `0x${'ab'.repeat(20)}`,
    amount: '0.25',
  };
  const request = requestOf(fields);
  const { tx } = signTransfer(identity, request, { deterministic: true });
  const mainnet = requestOf({ ...fields, network: 'mainnet', coin: 'esbat', amount: '40', nonce: '0' });
  const other = signTransfer(identity, mainnet, { deterministic: true });
  return [
    `seed=${bytesToHex(SEED)}`,
    `address=${identity.address}`,
    `network=${fields.network}`,
    `nonce=${fields.nonce}`,
    `coin=${fields.coin}`,
    `to=${fields.to}`,
    `amount_units=${request.amount}`,
    `tx=${tx}`,
    `mainnet_esbat_tx=${other.tx}`,
    `mainnet_esbat_units=${mainnet.amount}`,
    '',
  ].join('\n');
}

export function writeSnapVector(): void {
  writeFileSync(new URL('snap-vector.txt', FIXTURES), makeSnapVector());
}

export { COINS, encodeTransferBody, hexToBytes };
