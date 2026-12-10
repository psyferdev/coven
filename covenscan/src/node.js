// Which Coven node Covenscan reads, and how it asks.
//
// The node is set at build time (COVEN_NODE_URL → config.js). A visitor can
// point the site at another node with `?node=https://…`; that choice is kept in
// this browser until they reset it in Settings.

import { DEFAULT_NODE } from "./config.js";

const KEY = "covenscan.node";

function stored() {
  try {
    return localStorage.getItem(KEY) || "";
  } catch {
    return "";
  }
}

function clean(url) {
  return String(url || "").trim().replace(/\/+$/, "");
}

let current = clean(stored() || DEFAULT_NODE);

/** Takes `?node=` from the address bar, once, and keeps it. */
export function adoptFromLocation() {
  const asked = new URLSearchParams(location.search).get("node");
  if (!asked) return;
  setNode(asked);
  const url = new URL(location.href);
  url.searchParams.delete("node");
  history.replaceState(null, "", url);
}

export const node = () => current;
export const isDefault = () => current === clean(DEFAULT_NODE);
export const defaultNode = () => clean(DEFAULT_NODE);

export function setNode(url) {
  current = clean(url) || clean(DEFAULT_NODE);
  try {
    if (current === clean(DEFAULT_NODE)) localStorage.removeItem(KEY);
    else localStorage.setItem(KEY, current);
  } catch {
    // Private windows may refuse storage; the choice lasts this visit.
  }
}

/** The node's answer, or an Error whose message a person can read. */
export async function get(path) {
  if (!current) throw new NodeError("No node is set. Choose one in Settings.", "unset");
  let response;
  try {
    response = await fetch(current + path, { cache: "no-store" });
  } catch {
    throw new NodeError(`The node at ${current} isn't answering.`, "down");
  }
  return answer(response);
}

/** A POST with a hex body (the node's spell read API takes call data as text). */
export async function post(path, body) {
  let response;
  try {
    response = await fetch(current + path, {
      method: "POST",
      headers: { "content-type": "text/plain" },
      body,
    });
  } catch {
    throw new NodeError(`The node at ${current} isn't answering.`, "down");
  }
  return answer(response);
}

async function answer(response) {
  let data = null;
  try {
    data = await response.json();
  } catch {
    // An error page from a proxy, not the node.
  }
  if (response.status === 403) {
    throw new NodeError(
      "The node refused this site. Its operator needs to start it with --allow-origin " + location.origin + ".",
      "refused",
    );
  }
  if (!response.ok || !data || data.ok === false) {
    throw new NodeError(data?.error || `The node answered ${response.status}.`, "error");
  }
  return data;
}

export class NodeError extends Error {
  constructor(message, kind) {
    super(message);
    this.kind = kind;
  }
}
