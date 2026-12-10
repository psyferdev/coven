// Coven Wallet, the browser extension, as Covenscan uses it: to know who is
// looking (for "your account" links) and to send spell calls from the Write tab.
// Covenscan never holds a key; the extension decodes, shows and signs.

const listeners = new Set();
let accounts = [];

const provider = () => (window.coven?.isCoven ? window.coven : null);

export const installed = () => Boolean(provider());
export const account = () => accounts[0] || null;

export function onChange(fn) {
  listeners.add(fn);
}

function set(list) {
  accounts = Array.isArray(list) ? list : [];
  for (const fn of listeners) fn();
}

function start() {
  const coven = provider();
  if (!coven) return;
  coven.request({ method: "coven_accounts" }).then(set, () => {});
  coven.on("accountsChanged", set);
  for (const fn of listeners) fn();
}

if (provider()) start();
else window.addEventListener("coven#initialized", start, { once: true });

async function request(method, params) {
  const coven = provider();
  if (!coven) throw new Error("Install Coven Wallet to send from Covenscan.");
  try {
    return await coven.request({ method, params });
  } catch (error) {
    if (error?.code === 4001) throw new Error("You didn't approve it in the wallet.");
    throw error;
  }
}

export async function connect() {
  set(await request("coven_requestAccounts"));
  return account();
}

/** Sends a spell call; the wallet quotes it, shows it decoded and asks. Returns `{ id }`. */
export function call({ spell, input, value, what }) {
  return request("coven_sendTransaction", { kind: "call", spell, input, value, what });
}
