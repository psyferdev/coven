// Spells: the programs that live on the chain. A spell is code that keeps its
// own stored values and runs when a transaction calls it. This page lists
// every spell deployed on the chain, with the address it lives at and whether
// it runs as Wasm or is compiled into the node.
//
// Dev notes:
// - A fresh devnet has no spells. They arrive through a `Deploy` transaction
//   (`Body::Deploy` in the chain crate) carrying Wasm code. This page has no
//   upload button yet, so it only shows what is there.
// - The address of a spell is made from who deployed it and what the code is,
//   so the same deploy always lands at the same place.

import { h, fill } from "./dom.js";
import { group } from "./format.js";

export const title = "Spells";

export function lede(state) {
  const count = state.chain.spells.length;
  return count === 0
    ? "Spells are programs that live on the chain. None have been deployed here yet."
    : `${group(count)} ${count === 1 ? "spell lives" : "spells live"} on this chain, each at an address made from who deployed it and what it is.`;
}

let parts = null;

export function mount(root) {
  parts = {
    empty: h("p", { class: "muted" }),
    list: h("ul", { class: "roll" }),
  };
  root.append(h("section", { class: "sec" },
    h("header", {}, h("h2", {}, "Everything deployed")),
    parts.empty,
    parts.list));
}

export function update(state) {
  const spells = state.chain.spells;
  parts.empty.hidden = spells.length > 0;
  parts.empty.textContent = "Nothing is deployed. A spell arrives in a Deploy transaction that carries its Wasm code, and it is listed here as soon as the block lands.";
  fill(parts.list, spells.map((spell) =>
    h("li", { class: "row" },
      h("div", { class: "who" }, h("div", {}, h("div", { class: "nm" }, spell.name), h("span", { class: "chip" }, spell.runs === "wasm" ? "Wasm" : "native"))),
      h("div", { class: "mid" },
        h("div", { class: "addr" }, spell.address),
        h("div", { class: "figures" }, h("span", {}, "code ", h("b", {}, spell.code)), h("span", {}, h("b", {}, group(spell.entries)), " stored values"))),
      h("div"))));
}
