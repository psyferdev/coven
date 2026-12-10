// The Accounts page's wallet panel: Coven Wallet, the browser extension.
//
// `mountWalletPanel(parent, ctx)` builds it and returns `update(state)`.
// This page keeps no keys; it shows whether the extension is installed and
// connected, and the connected account's balances.

import { h } from "./dom.js";
import { group, tokens } from "./format.js";
import * as wallet from "./wallet.js";
import { url } from "./endpoint.js";

let body = null;
let lastState = null;
let fetchedSlot = -1;

export function mountWalletPanel(parent) {
  body = h("div", { class: "wallet-body" });
  parent.append(
    h("section", { class: "sec wallet-panel" },
      h("header", {}, h("h2", {}, "Coven Wallet"), h("p", {}, "the browser extension; your keys never touch this page")),
      body));
  wallet.onChange(() => {
    fetchedSlot = -1;
    if (lastState) update(lastState);
  });
  return update;
}

function update(state) {
  lastState = state;
  if (!wallet.installed()) {
    if (body.dataset.mode !== "missing") {
      body.dataset.mode = "missing";
      body.replaceChildren(
        h("p", {}, "Install Coven Wallet to make an account, sign transactions and use Streams and Spaces. The extension keeps your keys encrypted in your browser and asks you before it signs anything."),
        h("p", { class: "muted small" }, "Build it from wallet-extension/ in the Coven repository (npm run build), then load dist/ at chrome://extensions with Developer mode on."));
    }
    return;
  }
  if (wallet.isLocked()) {
    if (body.dataset.mode !== "connect") {
      body.dataset.mode = "connect";
      const note = h("p", { class: "muted small", role: "status" });
      const go = h("button", { class: "btn primary", type: "button" }, "Connect Coven Wallet");
      go.addEventListener("click", async () => {
        go.disabled = true;
        note.textContent = "Approve in the wallet's window…";
        try {
          await wallet.connect();
        } catch (error) {
          note.textContent = error.message;
        } finally {
          go.disabled = false;
        }
      });
      body.replaceChildren(h("p", {}, "Coven Wallet is installed. Connect it to use your account here."), go, note);
    }
    return;
  }
  const [account] = wallet.accounts();
  if (body.dataset.mode !== account.address) {
    body.dataset.mode = account.address;
    body.replaceChildren(
      h("p", {}, "Connected: ", h("code", {}, account.address)),
      h("div", { class: "wallet-figures figures" }, "Reading the node…"),
      h("p", { class: "muted small" }, "Change accounts in the extension; this page follows."));
    fetchedSlot = -1;
  }
  if (state.slot === fetchedSlot) return;
  fetchedSlot = state.slot;
  fetch(url(`/api/account?address=${account.address}`))
    .then((r) => r.json())
    .then((info) => {
      const figures = body.querySelector(".wallet-figures");
      if (!figures || !info.ok) return;
      figures.replaceChildren(
        h("span", {}, `${tokens(info.sabbat, state.main_coin.decimals, state.main_coin.decimals)} ${state.main_coin.symbol}`),
        h("span", { class: "muted" }, ` · ${group(info.esbat)} ${state.coin?.symbol ?? "ESBT"}`));
    })
    .catch(() => {});
}
