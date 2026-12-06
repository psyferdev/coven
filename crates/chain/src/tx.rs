//! Transactions: what a user can ask the chain to do.
//!
//! | Transaction        | Signed by                  | Does                              |
//! |--------------------|----------------------------|-----------------------------------|
//! | `Transfer`         | the sender's identity key  | moves Esbat or Sabbat             |
//! | `Call`             | the caller's identity key  | calls a spell                     |
//! | `Deploy`           | the deployer's identity key | puts a Wasm spell on the chain   |
//! | `Leave`            | the sender's identity key  | gives up a seat at the next new moon |
//! | `Announce`         | the account's identity key | rotates a vote key (`announce.rs`) |
//!
//! Dev notes:
//! - **Signed with a post-quantum scheme, always.** The signature travels as
//!   the wire format `[scheme id][public key][signature]`, so the address is
//!   recovered from the transaction itself. There is no separate "from" field
//!   that could disagree with the signature.
//! - **Replay protection is the `nonce`.** It must equal the sender's current
//!   transaction number (`Ledger::nonce`), and is used up when the
//!   transaction runs, even if the call itself then fails.
//! - **The signed bytes** are `"coven/tx/v0" || network id || nonce || body`.
//!   The network id (`Network::id`) is why a testnet transaction is not valid
//!   on mainnet: the signature simply does not check out there.
//! - **Transactions decode** (`Tx::decode`), so a wallet can build and sign
//!   one on its own device and hand the node plain bytes. Decoding only
//!   parses; nothing is trusted until `SignedTx::sender` has checked the
//!   signature for the right network.
//! - **Deploying is a transaction, for Wasm only.** `Deploy` carries the
//!   compiled spell and the setup call, and runs the setup call right away; if
//!   the VM refuses the bytes or the setup fails, nothing is registered (see
//!   `spells.rs`). Native spells are compiled into the node, so only the node
//!   can add them.
//! - **Fees** (`fees.rs`): every transaction except `Leave` pays in Sabbat. The
//!   most a transaction can cost is worked out from the transaction itself
//!   (`fees::cap`), and the sender must hold that much Sabbat or it is
//!   refused before it uses its transaction number.

use crate::address::address_of_wire;
use crate::codec::{Put, Reader};
use crate::error::{Error, Result};
use crate::ledger::Coin;
use crate::network::Network;
use crate::settings::TX_DOMAIN;
use coven_spells::{Address, Amount};
use pq_crypto::{wire, Scheme, Signer};

/// What a signed transaction does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Body {
    /// Moves `amount` of `coin` (in its smallest unit) to `to`.
    Transfer {
        coin: Coin,
        to: Address,
        amount: Amount,
    },
    Call {
        spell: Address,
        gas_limit: u64,
        input: Vec<u8>,
    },
    /// Gives up the sender's seat at the next new moon (see `seats.rs`).
    Leave,
    /// Puts a Wasm spell on the chain. It lands at an address decided by the
    /// sender, `salt` and the code (`spell_address`), and `init` is its setup
    /// call. Change `salt` to deploy the same code again.
    Deploy {
        salt: u64,
        gas_limit: u64,
        wasm: Vec<u8>,
        init: Vec<u8>,
    },
}

impl Body {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Self::Transfer { coin, to, amount } => Put::new()
                .byte(0)
                .byte(coin.id())
                .address(*to)
                .u128(*amount),
            Self::Call {
                spell,
                gas_limit,
                input,
            } => Put::new()
                .byte(1)
                .address(*spell)
                .u64(*gas_limit)
                .bytes(input),
            Self::Leave => Put::new().byte(2),
            Self::Deploy {
                salt,
                gas_limit,
                wasm,
                init,
            } => Put::new()
                .byte(3)
                .u64(*salt)
                .u64(*gas_limit)
                .bytes(wasm)
                .bytes(init),
        }
        .finish()
    }

    /// The inverse of `encode`. Unknown kinds and coins are errors, never guesses.
    fn decode(reader: &mut Reader) -> Result<Self> {
        Ok(match reader.byte("transaction kind")? {
            0 => Self::Transfer {
                coin: Coin::from_id(reader.byte("coin")?).ok_or(Error::Malformed("coin"))?,
                to: reader.address("recipient")?,
                amount: reader.u128("amount")?,
            },
            1 => Self::Call {
                spell: reader.address("spell address")?,
                gas_limit: reader.u64("gas limit")?,
                input: reader.bytes("call input")?,
            },
            2 => Self::Leave,
            3 => Self::Deploy {
                salt: reader.u64("salt")?,
                gas_limit: reader.u64("gas limit")?,
                wasm: reader.bytes("spell code")?,
                init: reader.bytes("setup call")?,
            },
            _ => return Err(Error::Malformed("transaction kind")),
        })
    }
}

/// A transaction signed by an account's identity key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedTx {
    pub nonce: u64,
    pub body: Body,
    /// `[scheme id][public key][signature]`.
    pub wire: Vec<u8>,
}

impl SignedTx {
    /// Signs `body` with `identity`.
    pub fn sign(
        network: Network,
        scheme: &dyn Scheme,
        identity: &mut dyn Signer,
        nonce: u64,
        body: Body,
    ) -> Result<Self> {
        let signature = identity.sign(&signed_bytes(network, nonce, &body))?;
        Ok(Self {
            nonce,
            body,
            wire: wire::encode(scheme, &identity.public_key(), &signature),
        })
    }

    /// Checks the signature, for `network`, and returns who sent it. A
    /// transaction signed for the other network fails here.
    pub fn sender(&self, network: Network) -> Result<Address> {
        let scheme = wire::verify(&signed_bytes(network, self.nonce, &self.body), &self.wire)?;
        if !scheme.quantum_safe() {
            return Err(Error::WeakScheme(scheme.name()));
        }
        address_of_wire(&self.wire)
    }

    fn encode(&self) -> Vec<u8> {
        Put::new()
            .u64(self.nonce)
            .raw(&self.body.encode())
            .bytes(&self.wire)
            .finish()
    }

    fn decode(reader: &mut Reader) -> Result<Self> {
        Ok(Self {
            nonce: reader.u64("transaction number")?,
            body: Body::decode(reader)?,
            wire: reader.bytes("signature")?,
        })
    }
}

/// Anything that can sit in a block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tx {
    Signed(SignedTx),
    /// A rotation announcement; it carries its own signature.
    Announce(Vec<u8>),
}

impl Tx {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Self::Signed(tx) => Put::new().byte(0).raw(&tx.encode()),
            Self::Announce(bytes) => Put::new().byte(1).bytes(bytes),
        }
        .finish()
    }

    /// Reads one transaction from exactly `bytes` (the same bytes `encode`
    /// gives, which are also what a block carries). This only parses; the
    /// signature is checked by `SignedTx::sender`.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let mut reader = Reader::new(bytes);
        let tx = match reader.byte("transaction tag")? {
            0 => Self::Signed(SignedTx::decode(&mut reader)?),
            1 => Self::Announce(reader.bytes("announcement")?),
            _ => return Err(Error::Malformed("transaction tag")),
        };
        reader.finish("transaction (extra bytes at the end)")?;
        Ok(tx)
    }
}

fn signed_bytes(network: Network, nonce: u64, body: &Body) -> Vec<u8> {
    [
        TX_DOMAIN,
        &[network.id()],
        &nonce.to_le_bytes(),
        &body.encode(),
    ]
    .concat()
}
