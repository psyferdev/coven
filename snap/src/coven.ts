// Everything the Snap knows about Coven: how an identity key is made, how an
// address is derived, and the exact bytes of a signed transfer.
//
// Dev notes:
// - **This file must match the Rust chain byte for byte.** Each constant and
//   each encoding below says which Rust file it mirrors. `test/coven.test.ts`
//   pins an address and a signed transaction made here and
//   `crates/chain/tests/snap.rs` checks them with the real chain code, so a
//   drift on either side fails a test.
// - No Snap or MetaMask code lives here, so it can be tested in plain Node.
// - A signature is checked against our own public key before it is returned
//   (the same habit as `coven seal`), so a bug here can never hand out a
//   transaction the chain would refuse.
// - Only transfers are built. A transfer is the one transaction whose
//   meaning can be shown in full on a confirmation screen; a spell call
//   carries opaque bytes, and signing something you cannot read is exactly
//   what a wallet must not do.

import { shake256 } from '@noble/hashes/sha3.js';
import { bytesToHex, concatBytes, hexToBytes, utf8ToBytes } from '@noble/hashes/utils.js';
import { ml_dsa44 } from '@noble/post-quantum/ml-dsa.js';

// ── Settings (each mirrors the Rust chain) ──────────────────────────────
/** `ids::ML_DSA` in crates/crypto/src/schemes/mod.rs */
const SCHEME_ID_ML_DSA = 2;
/** `CTX` in crates/crypto/src/lib.rs: the FIPS 204 context string. */
const SIGN_CONTEXT = utf8ToBytes('pqchain/tx/v0');
/** `ADDRESS_DOMAIN` in crates/chain/src/settings.rs */
const ADDRESS_DOMAIN = 'coven/address/v0';
/** `TX_DOMAIN` in crates/chain/src/settings.rs */
const TX_DOMAIN = utf8ToBytes('coven/tx/v0');
/** `ADDRESS_LEN` in crates/spells/src/types.rs */
const ADDRESS_LEN = 20;
/** `Network::id` in crates/chain/src/network.rs */
export const NETWORKS = { testnet: 1, mainnet: 2 } as const;
export type Network = keyof typeof NETWORKS;
/** `Coin::id`, symbol and decimals in crates/chain/src/ledger.rs and settings.rs */
export const COINS = {
  esbat: { id: 0, symbol: 'ESBT', decimals: 0 },
  sabbat: { id: 1, symbol: 'SBBT', decimals: 6 },
} as const;
export type Coin = keyof typeof COINS;
/** `FEE_BASE` in crates/chain/src/settings.rs: what a transfer costs, in Sabbat's smallest unit. */
export const TRANSFER_FEE = 1_000n;

const U64_MAX = (1n << 64n) - 1n;
const U128_MAX = (1n << 128n) - 1n;

// ── Identity ────────────────────────────────────────────────────────────
export type Identity = {
  publicKey: Uint8Array;
  secretKey: Uint8Array;
  /** `0x` and 40 hex digits. */
  address: string;
};

/** The same seed gives the same key as `Wallet::new` in Rust (FIPS 204 KeyGen). */
export function identityFromSeed(seed: Uint8Array): Identity {
  if (seed.length !== 32) {
    throw new Error('the seed must be 32 bytes');
  }
  const { publicKey, secretKey } = ml_dsa44.keygen(seed);
  return { publicKey, secretKey, address: addressOf(publicKey) };
}

/** `address_of` in crates/chain/src/address.rs, over `shake` in hash.rs. */
export function addressOf(publicKey: Uint8Array): string {
  const hasher = shake256.create({ dkLen: ADDRESS_LEN });
  const domain = utf8ToBytes(ADDRESS_DOMAIN);
  hasher.update(Uint8Array.of(domain.length));
  hasher.update(domain);
  for (const part of [Uint8Array.of(SCHEME_ID_ML_DSA), publicKey]) {
    hasher.update(u32(part.length));
    hasher.update(part);
  }
  return `0x${bytesToHex(hasher.digest())}`;
}

// ── Amounts ─────────────────────────────────────────────────────────────
/** Reads `12`, `0.25` or `.5` with at most `decimals` places. Never uses floats. */
export function parseAmount(text: string, decimals: number): bigint {
  const match = /^(\d*)(?:\.(\d*))?$/.exec(text);
  const whole = match?.[1] ?? '';
  const fraction = match?.[2] ?? '';
  if (!match || (whole === '' && fraction === '')) {
    throw new Error(`"${text}" is not an amount`);
  }
  if (fraction.length > decimals) {
    throw new Error(
      decimals === 0
        ? 'this coin has no decimal places'
        : `this coin has at most ${decimals} decimal places`,
    );
  }
  const amount = BigInt(`${whole || '0'}${fraction.padEnd(decimals, '0')}`);
  if (amount === 0n) {
    throw new Error('the amount must be more than zero');
  }
  if (amount > U128_MAX) {
    throw new Error('that amount is too large');
  }
  return amount;
}

/** `1500000` with 6 decimals becomes `1.5`; the inverse of `parseAmount`. */
export function formatAmount(amount: bigint, decimals: number): string {
  const unit = 10n ** BigInt(decimals);
  const whole = (amount / unit).toString().replace(/\B(?=(\d{3})+(?!\d))/gu, ',');
  const fraction = (amount % unit).toString().padStart(decimals, '0').replace(/0+$/u, '');
  return fraction ? `${whole}.${fraction}` : whole;
}

// ── A transfer ──────────────────────────────────────────────────────────
export type TransferRequest = {
  network: Network;
  /** The sender's next transaction number (`/api/account` says which). */
  nonce: bigint;
  coin: Coin;
  /** `0x` and 40 hex digits. */
  to: string;
  /** In the coin's smallest unit. */
  amount: bigint;
};

const FIELDS = ['network', 'nonce', 'coin', 'to', 'amount'];

/**
 * Turns what a website sent into a checked request. The website sends the
 * amount the way a person writes it (`0.25`), and what is shown on the
 * confirmation screen is exactly what is parsed here, so the screen and the
 * signature cannot disagree.
 */
export function parseTransferParams(params: unknown): TransferRequest {
  if (typeof params !== 'object' || params === null || Array.isArray(params)) {
    throw new Error('expected an object with network, nonce, coin, to and amount');
  }
  const given = params as Record<string, unknown>;
  const extra = Object.keys(given).filter((key) => !FIELDS.includes(key));
  if (extra.length > 0) {
    throw new Error(`unexpected field: ${extra.join(', ')}`);
  }

  const { network, coin, to } = given;
  if (network !== 'testnet' && network !== 'mainnet') {
    throw new Error('network must be "testnet" or "mainnet"');
  }
  if (coin !== 'sabbat' && coin !== 'esbat') {
    throw new Error('coin must be "sabbat" or "esbat"');
  }
  if (typeof to !== 'string' || !/^0x[0-9a-fA-F]{40}$/u.test(to)) {
    throw new Error('to must be 0x followed by 40 hex digits');
  }
  const nonce = given.nonce;
  const nonceText =
    typeof nonce === 'number' && Number.isSafeInteger(nonce) && nonce >= 0
      ? nonce.toString()
      : nonce;
  if (typeof nonceText !== 'string' || !/^\d{1,20}$/u.test(nonceText)) {
    throw new Error('nonce must be a whole number');
  }
  const nonceValue = BigInt(nonceText);
  if (nonceValue > U64_MAX) {
    throw new Error('nonce is too large');
  }
  if (typeof given.amount !== 'string') {
    throw new Error('amount must be text such as "0.25"');
  }
  return {
    network,
    nonce: nonceValue,
    coin,
    to: to.toLowerCase(),
    amount: parseAmount(given.amount, COINS[coin].decimals),
  };
}

/** `Body::Transfer` in crates/chain/src/tx.rs: kind 0, coin, recipient, u128 amount. */
export function encodeTransferBody(request: TransferRequest): Uint8Array {
  return concatBytes(
    Uint8Array.of(0, COINS[request.coin].id),
    hexToBytes(request.to.slice(2)),
    u128(request.amount),
  );
}

/** `signed_bytes` in crates/chain/src/tx.rs: domain, network, nonce, body. */
export function signedBytes(request: TransferRequest): Uint8Array {
  return concatBytes(
    TX_DOMAIN,
    Uint8Array.of(NETWORKS[request.network]),
    u64(request.nonce),
    encodeTransferBody(request),
  );
}

export type SignedTransfer = {
  /** The whole transaction as hex: what `POST /api/submit` takes. */
  tx: string;
  sender: string;
};

/**
 * Signs a transfer and returns it as `Tx::Signed(..).encode()` would:
 * tag 0, nonce, body, then the signature in wire form
 * `[scheme id][public key][signature]` with a length in front.
 *
 * `deterministic` is for test vectors only; real signatures are hedged with
 * fresh randomness, as the Rust side does.
 */
export function signTransfer(
  identity: Identity,
  request: TransferRequest,
  options: { deterministic?: boolean } = {},
): SignedTransfer {
  const message = signedBytes(request);
  const signature = ml_dsa44.sign(message, identity.secretKey, {
    context: SIGN_CONTEXT,
    ...(options.deterministic ? { extraEntropy: false as const } : {}),
  });
  if (!ml_dsa44.verify(signature, message, identity.publicKey, { context: SIGN_CONTEXT })) {
    throw new Error('internal error: the signature did not verify');
  }
  const wire = concatBytes(Uint8Array.of(SCHEME_ID_ML_DSA), identity.publicKey, signature);
  const tx = concatBytes(
    Uint8Array.of(0),
    u64(request.nonce),
    encodeTransferBody(request),
    u32(wire.length),
    wire,
  );
  return { tx: bytesToHex(tx), sender: identity.address };
}

// ── Little-endian integers (`Put` in crates/chain/src/codec.rs) ─────────
function le(value: bigint, bytes: number): Uint8Array {
  const out = new Uint8Array(bytes);
  let rest = value;
  for (let i = 0; i < bytes; i += 1) {
    out[i] = Number(rest & 0xffn);
    rest >>= 8n;
  }
  return out;
}
const u32 = (value: number): Uint8Array => le(BigInt(value), 4);
const u64 = (value: bigint): Uint8Array => le(value, 8);
const u128 = (value: bigint): Uint8Array => le(value, 16);
