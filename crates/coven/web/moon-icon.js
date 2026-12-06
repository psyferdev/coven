// A small drawing of the moon at any point in its cycle.
//
// `fraction` is how far through the moon we are: 0 = new, 0.5 = full, and back
// to new at 1. The lit part is a half disc plus (or minus) half an ellipse:
// the ellipse is the line between day and night, seen from the side.

import { svg } from "./dom.js";

const BASE = "#2a2342";

/** The path for the lit part, in a disc of radius `r` centred at (cx, cy). */
export function litPath(fraction, cx, cy, r) {
  // Waxing (first half) is lit on the right; waning is the mirror image.
  const waxing = fraction <= 0.5;
  const angle = 2 * Math.PI * (waxing ? fraction : 1 - fraction); // 0 new .. PI full
  const rx = Math.abs(Math.cos(angle)) * r;
  const sweep = Math.cos(angle) > 0 ? 0 : 1; // crescent bulges right, gibbous left
  const top = `${cx} ${cy - r}`;
  const bottom = `${cx} ${cy + r}`;
  const side = waxing ? 1 : 0; // which way round the outer edge
  const edge = `M ${top} A ${r} ${r} 0 0 ${side} ${bottom}`;
  // Going back up along the terminator: flip its sweep when mirrored.
  const back = `A ${rx.toFixed(3)} ${r} 0 0 ${waxing ? sweep : 1 - sweep} ${top} Z`;
  return `${edge} ${back}`;
}

export function moonIcon(fraction, size = 20, label = "") {
  const r = 10;
  const icon = svg(
    "svg",
    { viewBox: "0 0 24 24", width: size, height: size, class: "moon-icon", role: label ? "img" : null, "aria-label": label || null, "aria-hidden": label ? null : "true" },
    svg("circle", { cx: 12, cy: 12, r, fill: BASE }),
    svg("path", { d: litPath(fraction, 12, 12, r), fill: "currentColor" }),
    svg("circle", { cx: 12, cy: 12, r, fill: "none", stroke: "currentColor", "stroke-opacity": 0.35, "stroke-width": 0.8 }),
  );
  icon.style.color = "var(--moonlight)";
  return icon;
}

/** Fraction of the cycle from a slot record's phase number (0..7): start of that phase. */
export const phaseFraction = (phase) => phase / 8;
