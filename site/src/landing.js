// The landing page's one moving part: the moon, drawn at the chain's current
// phase if a node is set (config.js), and every phase in the circle section.

const SLOTS_PER_PHASE = 333;
const SLOTS_PER_MOON = 8 * SLOTS_PER_PHASE;
const NAMES = ["New moon", "Waxing crescent", "First quarter", "Waxing gibbous", "Full moon", "Waning gibbous", "Last quarter", "Waning crescent"];

/** The lit part of a moon of radius r at (c, c), for a fraction 0..1 of the way round. */
function litPath(fraction, c = 100, r = 90) {
  const angle = fraction * 2 * Math.PI;
  const k = Math.cos(angle); // 1 new, -1 full
  const waxing = fraction <= 0.5;
  const outer = waxing ? 1 : 0; // which side the light is on
  const rx = Math.abs(k) * r;
  const sweepInner = (k > 0) === waxing ? 0 : 1;
  if (Math.abs(fraction - 0) < 0.003 || Math.abs(fraction - 1) < 0.003) return "";
  return `M ${c} ${c - r} A ${r} ${r} 0 0 ${outer} ${c} ${c + r} A ${rx} ${r} 0 0 ${sweepInner} ${c} ${c - r} Z`;
}

for (const span of document.querySelectorAll(".ph")) {
  const p = Number(span.dataset.p);
  span.innerHTML = `<svg viewBox="0 0 200 200" aria-hidden="true"><circle cx="100" cy="100" r="90" fill="#221b35" stroke="#3a3156" stroke-width="4"/><path fill="#cdd6ff" d="${litPath((p + 0.5) / 8)}"/></svg>`;
}

const lit = document.getElementById("moon-lit");
const caption = document.getElementById("moon-caption");
lit.setAttribute("d", litPath(0.3));

async function live() {
  const node = typeof window.COVEN_NODE === "string" ? window.COVEN_NODE : "";
  if (!node) return;
  try {
    const state = await (await fetch(`${node}/api/state`)).json();
    const into = state.slot % SLOTS_PER_MOON;
    const phase = Math.floor(into / SLOTS_PER_PHASE);
    lit.setAttribute("d", litPath(into / SLOTS_PER_MOON));
    caption.textContent = `${NAMES[phase]}, live: slot ${state.slot.toLocaleString("en")}, ${state.validators.length} seats voting.`;
  } catch {
    // The node is asleep: keep the drawing, say nothing alarming.
  }
}
live();
setInterval(live, 8000);
