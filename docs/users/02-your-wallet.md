# Your wallet

*Install Coven Wallet, guard its backup key, fill it, and use it on any Coven site.*

## Your key stays with you

Your Coven account lives in **Coven Wallet**, a browser extension. Its key is
made inside the extension, from fresh randomness, kept encrypted under your
password, and never leaves it. Websites, including Coven's own app and
Covenscan, never see your key: they ask the wallet, the wallet shows you what
the request does, and it signs only if you approve. The node only ever
receives transactions that are already signed.

## Install it

Coven Wallet works in Chrome and Chromium-based browsers (Edge, Brave, Arc).
While it is in development, you load it yourself:

1. In the Coven repository, run `npm install && npm run build` in
   `wallet-extension/`.
2. Open `chrome://extensions`, turn on **Developer mode**, choose **Load
   unpacked**, and pick `wallet-extension/dist`.
3. Pin Coven Wallet to the toolbar.

## Make a wallet

1. Open Coven Wallet and choose **Make a new wallet**.
2. Choose a password of 10 characters or more, type it twice, and choose
   **Make the wallet**.
3. The wallet shows your **backup key**. Write it down, then choose **I wrote
   it down**.

You now have an address (`0x` and 40 hex digits). **Receive** shows it; share
it to get paid. You can add more accounts with **Add an account**.

## The backup key

Your account *is* its backup key. Coven Wallet shows it once when the account
is made, and again under **Back up this account** → **Show the backup key**
(after your password).

- Anyone who sees the backup key can take everything in the account.
- Without it, nobody can bring the account back: removing the extension,
  losing the device or forgetting the password all mean it is gone.
- To bring an account back in another browser, choose **I have a backup key**
  when you set the wallet up.

## Pick the network

Under **Settings**, *Coven node* is the node the wallet talks to: Coven's
public node, or `http://127.0.0.1:7878` for a devnet on your own computer.

## Get coins (testnet)

Choose **Faucet**. It sends 100 SBBT and 250 ESBT, landing in the next block.
Each address can ask once every 30 slots, and on a public node each visitor
once every 30 minutes.

## Send

Choose **Send**, pick SBBT or ESBT, enter a `0x` address and the amount, and
choose **Review**. You see exactly what will happen, including **the most it
can cost** in fees, before anything is signed.

A transfer lands in the next block, about 4 seconds later. Every transaction
has an id you can look up on Covenscan or in the app's Explorer.

## Using Coven sites

A site that wants to use your account first asks to **connect**. The wallet
opens a window naming the site; approving lets that site see your address,
nothing more. **Settings** → *Connected sites* lists them, with **Disconnect**.

When a connected site asks you to sign (a post on Streams, a change to a
space, a spell call), the wallet opens a window that shows:

- the site asking, and the account that will sign;
- the spell and the method, with each argument decoded from the spell's
  published interface — not the site's own description, which is shown
  separately as *the site says*;
- any coins the call sends, and the most it can cost in fees.

Nothing is signed until you choose **Approve and send**. Closing the window or
choosing **Reject** sends nothing.

In Coven's app, connect the wallet on the **Accounts** page.

## Locking

The wallet locks itself after 30 minutes without use, and when you choose
**Lock**. Unlock it with your password. While it is locked, sites cannot get a
signature; the wallet asks you to unlock first.

## MetaMask

You can also use a MetaMask account. MetaMask cannot sign Coven transactions
by itself (Coven's keys are post-quantum), so a small *Snap* does the
signing inside MetaMask, from your MetaMask recovery phrase. Connect it on the
Accounts page. While the Snap is in development it needs MetaMask Flask.

## Good habits

- Back up every backup key before you put anything in its account.
- Read the approval window, especially the decoded arguments and the fee.
- Connect only sites you mean to use, and disconnect the rest.
- Coven support, a space or a post will never need your backup key or your
  password. Anyone asking for them is trying to rob you.
