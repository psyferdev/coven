// Vote keys: the one-time keys validators sign votes with.
//
// A vote key can sign once per slot and never twice, so it has a fixed
// number of slots in it. Before one runs out, its validator announces the
// next, signed by its long-term identity key, at least a few slots ahead.
// Each lane here is one validator: the solid bar is the key in use, the
// striped bar is the next key waiting to go live, and the white line is now.
//
// Dev notes:
// - Rotation happens on its own when a key is nearly spent. "Rotate now"
//   does the same thing early, which is handy for watching it work.
// - The little moons along the top are the chain's moon (see moon.js): the
//   same calendar the log uses, so "the key runs out at the full moon" is a
//   sentence you can read off this page.

import { h, fill } from "./dom.js";
import { inSlots } from "./format.js";
import { moonIcon } from "./moon-icon.js";

export const title = "Vote keys";

export function lede(state) {
  const soonest = [...state.validators].sort((a, b) => a.key.left - b.key.left)[0];
  if (!soonest) return "";
  return `${soonest.name}'s key runs out ${inSlots(soonest.key.left)}. Keys are swapped before they run dry, so nobody goes quiet.`;
}

// ── Settings ───────────────────────────────────────────────────────────
const LOOKBACK = 12;  // slots shown before now
const WINDOW = 76;    // slots shown in all

let parts = null;

export function mount(root) {
  parts = {
    ticks: h("div", { class: "ticks", "aria-hidden": "true" }),
    lanes: h("div", { class: "lanes" }),
    upcoming: h("ul", { class: "upcoming" }),
    note: h("p", { class: "muted", style: "margin-top:1rem;max-width:44rem" }),
  };
  root.append(
    h("section", { class: "sec" }, h("header", {}, h("h2", {}, "Key lanes"), h("p", {}, "solid: in use · striped: waiting · line: now")), parts.ticks, parts.lanes, parts.note),
    h("section", { class: "sec" }, h("header", {}, h("h2", {}, "What is coming")), parts.upcoming),
  );
}

export function update(state, ctx) {
  const start = Math.max(0, state.slot - LOOKBACK);
  const end = start + WINDOW;
  const at = (slot) => `${(Math.min(Math.max(slot, start), end) - start) / WINDOW * 100}%`;
  const wide = (from, to) => `${Math.max(0, (Math.min(to, end) - Math.max(from, start)) / WINDOW * 100)}%`;

  // The moon along the top: a small moon at each change of phase.
  const per = state.moon.per_phase;
  const marks = [];
  for (let slot = Math.ceil(start / per) * per; slot < end; slot += per) {
    const age = slot % state.moon.per_moon;
    marks.push(h("span", { style: `left:${at(slot)}` }, moonIcon(age / state.moon.per_moon, 16), age === 0 ? "new" : age === state.moon.per_moon / 2 ? "full" : ""));
  }
  fill(parts.ticks, marks);

  fill(parts.lanes, state.validators.map((v) => {
    const key = v.key;
    return h("div", { class: "lane", vars: { "--c": ctx.colorOf(v.name) } },
      h("div", { class: "nm" }, v.name),
      h("div", { class: "track", role: "img", "aria-label": `${v.name}'s vote key runs out ${inSlots(key.left)}` },
        h("div", { class: "seg-key", style: `left:${at(key.first_slot)};width:${wide(key.first_slot, key.ends)}` }),
        v.next_key_slot !== undefined
          ? h("div", { class: "seg-next", style: `left:${at(v.next_key_slot)};width:${wide(v.next_key_slot, v.next_key_slot + key.capacity)}` })
          : null,
        h("div", { class: "now", style: `left:${at(state.slot)}` })),
      h("button", { class: "btn small devnet-only", type: "button", disabled: v.rotating, on: { click: () => ctx.act("rotate", { validator: v.name }) } },
        v.rotating ? "On its way" : "Rotate now"));
  }));

  const p = state.params;
  parts.note.textContent = `A vote key can sign once per slot, so each holds ${state.validators[0] ? state.validators[0].key.capacity : "a fixed number of"} slots. The next one is announced at least ${p.min_activation_delay} slots before it is needed, signed by the validator's identity key.`;

  fill(parts.upcoming, state.upcoming.map((event) =>
    h("li", {}, moonIcon(event.phase / 8, 20),
      h("span", { class: "in" }, inSlots(event.in)),
      h("span", {}, event.what === "the moon turns" ? `The moon turns: ${event.who}` : `${cap(event.what)}: ${event.who}`, h("span", { class: "muted small" }, `  slot ${event.slot}`)))));
}

const cap = (text) => text[0].toUpperCase() + text.slice(1);
