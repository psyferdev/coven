// The moon page: a 3D moon showing the chain's moon, or tonight's real one.
//
// The chain's moon is chain *time* told in phases: one moon is 32 slots,
// eight phases of four slots each. It is plain arithmetic on the slot number,
// so every node agrees on it without talking. The real moon is only here for
// company: nothing on the chain depends on it.
//
// Dev notes:
// - The page owns one `createMoon` (see moon-gl.js) and just tells it the
//   fraction of the cycle: 0 new, 0.5 full, back to 0.
// - The real moon uses the average length of a lunar month (29.53 days) from
//   a known new moon (6 Jan 2000, 18:14 UTC). That is accurate to within a
//   few hours, plenty for a picture.

import { h, fill } from "./dom.js";
import { inSlots } from "./format.js";
import { moonIcon } from "./moon-icon.js";
import { createMoon } from "./moon-gl.js";

export const title = "The moon";

export function lede(state) {
  return mode === "chain"
    ? `Moon ${state.moon.number} of this chain: ${state.moon.name}, slot ${state.moon.age + 1} of ${state.moon.per_moon}.`
    : "Tonight's real moon, for company. The chain does not use it.";
}

// ── Settings ───────────────────────────────────────────────────────────
const SYNODIC_DAYS = 29.530588853;
const KNOWN_NEW_MOON = Date.UTC(2000, 0, 6, 18, 14);
const DAY_MS = 86_400_000;
const PHASE_NAMES = ["new moon", "waxing crescent", "first quarter", "waxing gibbous", "full moon", "waning gibbous", "last quarter", "waning crescent"];

let mode = "chain";
let parts = null;
let moon = null;

/** How far through the real moon's cycle we are right now (0..1). */
function skyFraction(now = Date.now()) {
  const days = (now - KNOWN_NEW_MOON) / DAY_MS;
  return (((days % SYNODIC_DAYS) + SYNODIC_DAYS) % SYNODIC_DAYS) / SYNODIC_DAYS;
}

export function mount(root) {
  const canvas = h("canvas", { "aria-label": "The moon in its current phase. Drag to turn it.", role: "img" });
  parts = {
    canvas,
    readout: h("div", { class: "moon-readout" }),
    wheel: h("div", { class: "phase-wheel" }),
    upcoming: h("ul", { class: "upcoming" }),
    note: h("p", { class: "muted", style: "max-width:40rem" }),
    toggle: h("div", { class: "seg", role: "radiogroup", "aria-label": "Which moon" },
      radio("chain", "Chain moon", true), radio("sky", "Sky moon", false)),
  };
  parts.toggle.addEventListener("change", (event) => {
    mode = event.target.value;
    document.querySelector("#lede").textContent = lede(latest);
    refresh();
  });
  root.append(
    h("div", { class: "cols two" },
      h("div", {}, h("div", { class: "moon-stage" }, canvas), parts.readout),
      h("div", {},
        h("section", { class: "sec" }, h("header", {}, h("h2", {}, "Phases"), parts.toggle), parts.wheel),
        h("section", { class: "sec" }, h("header", {}, h("h2", {}, "On the chain's calendar")), parts.upcoming, parts.note))));
  moon = createMoon(canvas);
}

function radio(value, label, checked) {
  return h("label", {}, h("input", { type: "radio", name: "moonmode", value, checked }), h("span", {}, label));
}

let latest = null;
export function update(state) {
  latest = state;
  refresh();
}

function refresh() {
  const state = latest;
  if (!state || !moon) return;
  const chain = mode === "chain";
  const fraction = chain ? state.moon.age / state.moon.per_moon : skyFraction();
  moon.setPhase(fraction);
  const phase = Math.floor(fraction * 8) % 8;
  const lit = Math.round(((1 - Math.cos(2 * Math.PI * fraction)) / 2) * 100);

  fill(parts.readout,
    h("div", { class: "big" }, PHASE_NAMES[phase]),
    h("p", { class: "muted" }, chain
      ? `Next full moon ${inSlots(state.moon.until_full)}. Next new moon ${inSlots(state.moon.until_new)}.`
      : `About ${lit}% lit. Full moon in about ${Math.round(((0.5 - fraction + 1) % 1) * SYNODIC_DAYS)} days.`));

  fill(parts.wheel, PHASE_NAMES.map((name, i) =>
    h("div", { class: i === phase ? "now" : "", title: name, "aria-current": i === phase ? "true" : null },
      moonIcon(i / 8, 26), h("span", {}, name.replace(" moon", "")))));

  fill(parts.upcoming, state.upcoming.map((event) =>
    h("li", {}, moonIcon(event.phase / 8, 20),
      h("span", { class: "in" }, inSlots(event.in)),
      h("span", {}, event.what === "the moon turns" ? `The moon turns: ${event.who}` : `${event.what[0].toUpperCase()}${event.what.slice(1)}: ${event.who}`))));

  parts.note.textContent = `One moon is ${state.moon.per_moon} slots, eight phases of ${state.moon.per_phase} slots each. The log marks each phase, and by default a vote key lasts exactly one moon. The moon names time, and has one job in the rules: the circle of validators changes only at a new moon.`;
}
