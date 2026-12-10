# Visiting Spaces

*Small websites that live on the chain, and what they may do with you.*

A **space** is one web page, made of an HTML, a JavaScript and a CSS file,
stored on the chain. Anyone can make one; anyone can visit. Spaces can show
live chain data, keep small notes for their visitors, take payments, and run
their own programs (spells). That is enough for a tip jar, a guestbook, a
market or a game.

## A space is a stranger's code

A space runs in a sealed box, inside your browser:

- It **cannot** see your wallet, your keys, this site's storage or the page
  around it.
- It **cannot** send anything to the node except read-only questions about
  public chain data.
- It **cannot** reach other websites.

So a space can only *ask*. These are the only things it can ask for, and each
needs your yes:

| It asks to... | You see | Only if |
|---|---|---|
| know who you are | nothing to sign | you picked an account in **Visit as** (the default is *Nobody*) |
| save a small value on your shelf | the key, the value and the fee | you approve |
| take a payment | the amount, who gets it, its note and the fee | you approve in your wallet |
| run its spell as you | the spell, the input size, the fee, and a warning | you approve in your wallet |

When a space runs its own spell, Coven cannot read what that call means: it is
the space's own code. Only approve it on spaces you trust.

## Shelves

Each visitor has their own *shelf* in each space: small values (up to 64
bytes each) that only they can write. A space reads them to remember things:
a note you left, your score, your choice. Like everything on the chain,
shelves are public.

## Make your own

Choose **Make a space** on the Spaces page. Start from a template, watch the
live preview as you type, and pay the fee (it grows with size, up to 128 KB).
Builders: see [Build a space](../devs/02-build-a-space.md).
