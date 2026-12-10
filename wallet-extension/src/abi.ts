// Saying what a spell call does, from the spell's ABI manifest (the JSON
// `#[spell]` writes and the node serves at /api/spell). The same encoding as
// crates/spells/src/abi.rs: big-endian numbers, u32-length bytes.

import { nodeGet, short } from './shared.ts';

type Method = { id: number; name: string; kind: string; payable: boolean; args: { name: string; type: string }[] };

export type Described = {
  /** The spell, as a person would name it. */
  spell: string;
  /** `Streams · post`, or `Call a spell`. */
  title: string;
  args: [string, string][];
  /** Whether the manifest explained the call. */
  known: boolean;
};

class Reader {
  at = 0;
  constructor(private bytes: Uint8Array) {}
  take(n: number): Uint8Array {
    if (this.at + n > this.bytes.length) throw new Error('short');
    const out = this.bytes.subarray(this.at, this.at + n);
    this.at += n;
    return out;
  }
  big(n: number): bigint {
    return this.take(n).reduce((acc, b) => (acc << 8n) | BigInt(b), 0n);
  }
  done(): boolean {
    return this.at === this.bytes.length;
  }
}

const hex = (b: Uint8Array) => Array.from(b, (x) => x.toString(16).padStart(2, '0')).join('');

/** One value of an ABI type, as text a person reads. */
function read(r: Reader, type: string): string {
  switch (type) {
    case 'u8':
      return String(r.big(1));
    case 'bool':
      return r.big(1) === 0n ? 'false' : 'true';
    case 'u64':
      return r.big(8).toString();
    case 'amount': {
      const v = r.big(16);
      const whole = v / 1_000_000n;
      const frac = (v % 1_000_000n).toString().padStart(6, '0').replace(/0+$/, '');
      return `${v} (${whole}${frac ? `.${frac}` : ''} SBBT)`;
    }
    case 'address':
      return `0x${hex(r.take(20))}`;
    case 'string': {
      const len = Number(r.big(4));
      const text = new TextDecoder().decode(r.take(len));
      return JSON.stringify(text.length > 300 ? `${text.slice(0, 300)}…` : text);
    }
    default: {
      const len = Number(r.big(4));
      const bytes = r.take(len);
      return bytes.length > 64 ? `0x${hex(bytes.subarray(0, 64))}… (${len} bytes)` : `0x${hex(bytes)}`;
    }
  }
}

function label(party: any): string {
  if (!party) return '';
  if (party.handle) return `@${party.handle} (${short(party.address)})`;
  if (party.name) return `${party.name} (${short(party.address)})`;
  return party.address;
}

export async function describeCall(node: string, spell: string, input: Uint8Array): Promise<Described> {
  let info: any = null;
  try {
    info = await nodeGet(node, `/api/spell?address=${spell}`);
  } catch {
    // An unknown spell: the quote already refused calls that would fail.
  }
  const spellLabel = info ? label(info.spell) : spell;
  const fallback: Described = {
    spell: spellLabel,
    title: 'Call a spell',
    args: [['call data', input.length > 64 ? `0x${hex(input.subarray(0, 64))}… (${input.length} bytes)` : `0x${hex(input)}`]],
    known: false,
  };
  const abi = info?.abi;
  if (!abi || abi.coven_abi !== 1 || !Array.isArray(abi.methods) || input.length === 0) return fallback;
  const method = (abi.methods as Method[]).find((m) => m.id === input[0]);
  if (!method) return fallback;
  try {
    const r = new Reader(input.subarray(1));
    const args = method.args.map((a): [string, string] => [a.name, read(r, a.type)]);
    if (!r.done()) return fallback;
    return { spell: spellLabel, title: `${abi.name} · ${method.name}`, args, known: true };
  } catch {
    return fallback;
  }
}
