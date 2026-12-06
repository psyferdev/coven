// Spells: the programs that live on the chain. This devnet has one, a token
// (MTK) built the way OpenZeppelin builds ERC-20s: balances, allowances,
// minting and burning with roles, and a pause switch.
//
// Dev notes:
// - "Cast" queues a transaction that calls the token. It runs in the next
//   block, so the result shows up in the book (and the balances change).
// - "Ask" is free and changes nothing: the node runs the call on a copy of
//   the state (a dry run) and tells you the answer and the gas it used.
// - Only the token's admin (the first validator) may mint, pause or unpause.
//   Try it as someone else to see how a refused call looks.

import { h, fill } from "./dom.js";
import { group, tokens, short } from "./format.js";

export const title = "Spells";

export function lede(state) {
  return `${state.token.name} (${state.token.symbol}) is the one spell on this devnet. ${state.chain.spells.length === 1 ? "It" : "They"} live${state.chain.spells.length === 1 ? "s" : ""} at an address made from who deployed it and what it is.`;
}

// What each call needs. `field` names are the node's query parameters.
const CASTS = {
  transfer: { label: "Send tokens", fields: ["to", "amount"], help: "Move tokens from the sender to someone." },
  approve: { label: "Allow someone to spend", fields: ["spender", "amount"], help: "Let another account spend up to this much of the sender's tokens." },
  transfer_from: { label: "Spend what you were allowed", fields: ["owner", "to", "amount"], help: "The sender spends tokens that the owner approved for them." },
  mint: { label: "Create tokens", fields: ["to", "amount"], help: "Only an account with the minter role may do this." },
  burn: { label: "Destroy tokens", fields: ["amount"], help: "Destroys some of the sender's own tokens." },
  pause: { label: "Pause the token", fields: [], help: "Stops all transfers until it is unpaused. Pauser role only." },
  unpause: { label: "Unpause the token", fields: [], help: "Lets transfers happen again. Pauser role only." },
};
const ASKS = {
  balance_of: { label: "Balance of", fields: ["who"] },
  allowance: { label: "Allowance", fields: ["owner", "spender"] },
  total_supply: { label: "Total supply", fields: [] },
  paused: { label: "Is it paused?", fields: [] },
};
const FIELD_LABELS = { to: "To", amount: "Amount", spender: "Spender", owner: "Owner", who: "Account" };

let parts = null;

export function mount(root, ctx) {
  parts = {
    facts: h("dl", { class: "facts" }),
    list: h("ul", { class: "roll" }),
    names: h("datalist", { id: "spell-names" }),
    cast: form("cast", CASTS, ctx),
    ask: form("ask", ASKS, ctx),
  };
  root.append(
    h("section", { class: "sec" }, h("header", {}, h("h2", {}, "The token")), parts.facts),
    h("section", { class: "sec" }, h("header", {}, h("h2", {}, "Cast a spell"), h("p", {}, "queues a call; it runs in the next block")), parts.cast.form),
    h("section", { class: "sec" }, h("header", {}, h("h2", {}, "Ask the token"), h("p", {}, "free; changes nothing")), parts.ask.form),
    h("section", { class: "sec" }, h("header", {}, h("h2", {}, "Everything deployed")), parts.list),
    parts.names,
  );
}

function form(kind, table, ctx) {
  const select = h("select", { id: `${kind}-method`, "aria-label": "Which call" },
    Object.entries(table).map(([key, spec]) => h("option", { value: key }, spec.label)));
  const fields = h("div", { class: "form wide" });
  const help = h("p", { class: "muted small wide" });
  const sender = kind === "cast"
    ? h("select", { id: "cast-from", "aria-label": "Send as" })
    : null;
  const result = h("div", { class: "result", "aria-live": "polite" });
  const inputs = {};

  const draw = () => {
    const spec = table[select.value];
    fill(fields, spec.fields.map((name) => {
      inputs[name] ||= h("input", { id: `${kind}-${name}`, list: name === "amount" ? null : "spell-names", spellcheck: "false", autocomplete: "off", inputmode: name === "amount" ? "decimal" : null });
      return h("div", { class: "field" }, h("label", { for: `${kind}-${name}` }, FIELD_LABELS[name]), inputs[name]);
    }));
    help.textContent = spec.help || "";
  };
  select.addEventListener("change", draw);
  draw();

  const submit = async (event) => {
    event.preventDefault();
    const spec = table[select.value];
    const params = { method: select.value };
    for (const name of spec.fields) params[name] = inputs[name].value.trim();
    if (kind === "cast") {
      params.from = sender.value;
      await ctx.act("token", params);
      fill(result);
    } else {
      try {
        const reply = await ctx.api("query", params, "GET");
        const value = select.value === "paused" ? (reply.value === "true" ? "Yes, it is paused." : "No, it is not paused.") : `${tokens(reply.value, ctx.state().token.decimals)} ${ctx.state().token.symbol}`;
        fill(result, h("span", { class: "serif", style: "font-size:var(--t-lg)" }, value), h("span", { class: "muted small" }, `  (${reply.gas} gas)`));
      } catch (error) {
        fill(result, h("span", { class: "error" }, error.message));
      }
    }
  };

  const node = h("form", { class: "form", on: { submit: submit } },
    sender ? h("div", { class: "field" }, h("label", { for: "cast-from" }, "Send as"), sender) : null,
    h("div", { class: "field" }, h("label", { for: `${kind}-method` }, "Call"), select),
    h("div", { class: "wide" }, fields),
    help,
    h("div", { class: "wide" }, h("button", { class: "btn primary", type: "submit" }, kind === "cast" ? "Cast" : "Ask"), result));
  return { form: node, sender, select };
}

export function update(state) {
  const token = state.token;
  fill(parts.facts,
    fact("Name", `${token.name} (${token.symbol})`),
    fact("Total supply", `${tokens(token.supply, token.decimals)} ${token.symbol}`),
    fact("Status", token.paused ? "Paused" : "Running"),
    fact("Address", short(token.address), "addr"),
    fact("Decimals", String(token.decimals)));
  const names = [...state.validators, ...state.wallets].map((a) => a.name);
  fill(parts.names, names.map((name) => h("option", { value: name })));
  const sender = parts.cast.sender;
  const keep = sender.value;
  if (sender.options.length !== names.length) {
    fill(sender, names.map((name) => h("option", { value: name }, name)));
    if (names.includes(keep)) sender.value = keep;
  }
  fill(parts.list, state.chain.spells.map((spell) =>
    h("li", { class: "row" },
      h("div", { class: "who" }, h("div", {}, h("div", { class: "nm" }, spell.name), h("span", { class: "chip" }, spell.runs === "wasm" ? "Wasm" : "native"))),
      h("div", { class: "mid" },
        h("div", { class: "addr" }, spell.address),
        h("div", { class: "figures" }, h("span", {}, "code ", h("b", {}, spell.code)), h("span", {}, h("b", {}, group(spell.entries)), " stored values"))),
      h("div"))));
}

function fact(label, value, className) {
  return h("div", {}, h("dt", {}, label), h("dd", { class: className }, value));
}
