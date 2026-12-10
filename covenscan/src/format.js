// Turning the node's numbers into text. Amounts arrive as strings: they can be
// bigger than a JavaScript number holds.

export const SBBT_DECIMALS = 6;

export function group(value) {
  return BigInt(value ?? 0).toLocaleString("en-US");
}

/** Smallest units → "1,234.5" (Sabbat has 6 decimals; Esbat has none). */
export function coins(value, decimals = SBBT_DECIMALS, shown = decimals) {
  const amount = BigInt(value ?? 0);
  if (!decimals) return amount.toLocaleString("en-US");
  const unit = 10n ** BigInt(decimals);
  const whole = amount / unit;
  let fraction = (amount % unit).toString().padStart(decimals, "0").slice(0, shown).replace(/0+$/, "");
  if (amount > 0n && whole === 0n && !fraction) fraction = `${"0".repeat(shown - 1)}1`;
  return fraction ? `${whole.toLocaleString("en-US")}.${fraction}` : whole.toLocaleString("en-US");
}

export const sbbt = (v) => `${coins(v)} SBBT`;
export const esbt = (v) => `${group(v)} ESBT`;

export function short(text, head = 6, tail = 4) {
  const s = String(text ?? "");
  return s.length > head + tail + 2 ? `${s.slice(0, head)}…${s.slice(-tail)}` : s;
}

export function ago(ms) {
  if (!ms) return "";
  const s = Math.max(0, Math.round((Date.now() - ms) / 1000));
  if (s < 5) return "just now";
  if (s < 60) return `${s}s ago`;
  const m = Math.round(s / 60);
  if (m < 60) return `${m} min ago`;
  const h = Math.round(m / 60);
  if (h < 48) return `${h} h ago`;
  return `${Math.round(h / 24)} days ago`;
}

export const when = (ms) => (ms ? new Date(ms).toLocaleString() : "");

export function percent(permille) {
  const v = Number(permille) / 10;
  return `${v % 1 ? v.toFixed(1) : v}%`;
}

export const plural = (n, one, many = `${one}s`) => `${group(n)} ${BigInt(n) === 1n ? one : many}`;

/** "transfer" → "Transfer"; the node's kinds are plain words. */
export const KINDS = {
  transfer: "Transfer",
  call: "Spell call",
  deploy: "Deploy",
  announcement: "Vote key",
  leave: "Leave seat",
};
