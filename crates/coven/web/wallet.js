// The app's wallet: Coven Wallet, the browser extension.
//
// This page holds no keys. Everything that needs a signature goes to the
// extension through `window.coven` (wallet-extension/src/inpage.ts), which
// builds the transaction itself, shows the person what it does, and signs only
// if they approve. Without the extension, the app still reads the chain, and on
// a local devnet the node can sign for its own demo accounts.
//
// The surface the rest of the app uses (accounts, send, call, deploy,
// onChange) is the same as the old in-page wallet's, so callers did not change.

import * as core from "./vendor/coven-core.js";

const listeners = new Set();
let connected = [];

const provider = () => (typeof window !== "undefined" && window.coven?.isCoven ? window.coven : null);

function notify() {
  for (const fn of listeners) fn();
}

/** Whether Coven Wallet is installed in this browser. */
export const installed = () => Boolean(provider());
export const hasVault = installed;
/** "Locked" here means: not connected to this site yet. */
export const isLocked = () => connected.length === 0;
export const accounts = () => connected.map((address) => ({ label: "Coven Wallet", address }));
export const owns = (address) => connected.includes(address);
export const label = (address) => (owns(address) ? "Coven Wallet" : address);

export function onChange(fn) {
  listeners.add(fn);
  return () => listeners.delete(fn);
}

async function request(method, params) {
  const coven = provider();
  if (!coven) throw new Error("Install Coven Wallet to sign: the app keeps no keys.");
  try {
    return await coven.request({ method, params });
  } catch (error) {
    if (error?.code === 4001) throw new Error("You did not approve it.");
    throw error;
  }
}

/** Asks the extension to connect this site; returns the account. */
export async function connect() {
  connected = await request("coven_requestAccounts");
  notify();
  return connected[0];
}

function start() {
  const coven = provider();
  if (!coven) return;
  coven.request({ method: "coven_accounts" }).then((list) => {
    connected = list;
    notify();
  }, () => {});
  coven.on("accountsChanged", (list) => {
    connected = Array.isArray(list) ? list : [];
    notify();
  });
}
if (typeof window !== "undefined") {
  if (provider()) start();
  else window.addEventListener("coven#initialized", start, { once: true });
}

const hex = (bytes) => Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");

function mine(from) {
  if (!owns(from)) throw new Error("Connect Coven Wallet first (Accounts page).");
}

/** A transfer. `amount` is text in whole coins ("0.25"); `coin` is "sabbat" or "esbat". */
export async function send({ from, to, coin, amount }) {
  mine(from);
  const units = core.parseAmount(amount, core.COINS[coin].decimals);
  if (units <= 0n) throw new Error("Send more than nothing.");
  return request("coven_sendTransaction", { kind: "transfer", to: String(to).trim().toLowerCase(), coin, amount: units.toString() });
}

/**
 * A spell call, built here from what the person typed. The extension quotes
 * it again, decodes it with the spell's ABI, and asks the person.
 */
export async function call({ from, spell, input, what, value }) {
  mine(from);
  return request("coven_sendTransaction", {
    kind: "call",
    spell,
    input: hex(input),
    what,
    value: (value || []).map((v) => ({ coin: v.coin, amount: String(v.amount) })),
  });
}

/** Puts a Wasm spell on the chain. */
export async function deploy({ from, wasm, salt, gasLimit }) {
  mine(from);
  return request("coven_sendTransaction", { kind: "deploy", wasm: hex(wasm), salt: String(salt), gas: String(gasLimit) });
}

/** Signs a message for a spell to check (`ctx.verify`). */
export async function signMessage(message) {
  return request("coven_signMessage", { message });
}

export { core };
