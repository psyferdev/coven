//! What the front end can ask the node to do.
//!
//! Every action is a plain function from a request to either a JSON reply or
//! an error message the page can show as it is. Nothing here touches the
//! network; `mod.rs` does the locking and the writing.
//!
//!     POST /api/send      ?from=&to=&amount=&coin=      send ESBT (coin=esbat, the default) or SBBT (coin=sabbat)
//!     POST /api/token     ?from=&method=&…              call the demo token
//!     GET  /api/query     ?method=&…                    ask the token (changes nothing)
//!     POST /api/rotate    ?validator=                   start a vote-key rotation now
//!     POST /api/join      ?name=                        apply for a seat (locks the bond)
//!     POST /api/leave     ?name=                        give a seat up at the next new moon
//!     POST /api/wallet    ?name=                        make a wallet
//!     POST /api/faucet    ?to=                          a little ESBT, SBBT and MTK (testnet only)
//!     POST /api/control   ?action=pause|resume|step&pace=
//!     POST /api/submit    (body: a signed transaction as hex)   queue a transaction signed elsewhere
//!     GET  /api/account   ?address=0x…                  balances, next transaction number, network
//!
//! Dev notes:
//! - Accounts are named (`alice`, a wallet's name) or given as `0x` + 40 hex
//!   digits. Senders must be names: those are the accounts whose keys the
//!   devnet holds (see `wallet.rs` in the chain crate).
//! - **ESBT is a whole number; SBBT has 6 decimals; MTK has 9.** `parse_tokens`
//!   and `parse_sabbat` read `12.5` without ever using floating point.
//! - Sending costs a fee in SBBT (`fees.rs` in the chain crate), so a sender
//!   with no SBBT is told so before anything is queued.
//! - **Real wallets use `/api/submit`.** The wallet (the `coven wallet`
//!   command, or the MetaMask Snap) signs on its own device; the node only
//!   checks and queues (`Devnet::submit_raw`). `/api/account` tells it the
//!   network to sign for and the number to sign with.
//! - Actions only *queue* a transaction. It lands in the next block; the page
//!   sees it in the next snapshot, with its real result.

use super::http::Request;
use super::json::Obj;
use super::state::Node;
use coven_chain::{
    fee_cap, Body, Coin, Tx, FEE_BASE, FEE_PER_GAS, SBBT_DECIMALS, SBBT_UNIT, TOKEN_UNIT,
};
use coven_spells::{method, Address, Reader, Writer, DECIMALS, SYMBOL};

// ── Settings ────────────────────────────────────────────────────────────
/// Fastest and slowest pace the page may ask for (milliseconds per slot).
pub const MIN_PACE_MS: u64 = 40;
pub const MAX_PACE_MS: u64 = 5_000;

pub type Reply = Result<String, String>;

/// Runs the action for this request, or `None` if the route is unknown.
pub fn handle(node: &mut Node, request: &Request) -> Option<Reply> {
    let post = request.method == "POST";
    let reply = match (request.method.as_str(), request.path.as_str()) {
        ("POST", "/api/send") => send(node, request),
        ("POST", "/api/token") => token(node, request),
        ("GET", "/api/query") => query(node, request),
        ("POST", "/api/rotate") => rotate(node, request),
        ("POST", "/api/join") => join(node, request),
        ("POST", "/api/leave") => leave(node, request),
        ("POST", "/api/wallet") => wallet(node, request),
        ("POST", "/api/faucet") => faucet(node, request),
        ("POST", "/api/control") => control(node, request),
        ("POST", "/api/submit") => submit(node, request),
        ("GET", "/api/account") => account_info(node, request),
        _ => return None,
    };
    if post && reply.is_ok() {
        node.touch();
    }
    Some(reply)
}

fn done(message: &str) -> Reply {
    Ok(Obj::new().flag("ok", true).str("message", message).finish())
}

// ── Actions ─────────────────────────────────────────────────────────────
fn send(node: &mut Node, request: &Request) -> Reply {
    let from = sender(node, request)?;
    let to = account(node, need(request, "to")?)?;
    let coin = match request.param("coin").unwrap_or("esbat") {
        "esbat" | "coin" => Coin::Esbat,
        "sabbat" => Coin::Sabbat,
        other => return Err(format!("`{other}` is not a coin here; use esbat or sabbat")),
    };
    let amount = match coin {
        Coin::Esbat => parse_coins(need(request, "amount")?)?,
        Coin::Sabbat => parse_sabbat(need(request, "amount")?)?,
    };
    node.net
        .submit_as(&from, Body::Transfer { coin, to, amount })
        .map_err(|e| e.to_string())?;
    done(&format!(
        "{from} is sending {} {} to {}",
        need(request, "amount")?.trim(),
        coin.symbol(),
        request.param("to").unwrap_or("?")
    ))
}

fn token(node: &mut Node, request: &Request) -> Reply {
    let from = sender(node, request)?;
    let name = need(request, "method")?;
    let (input, what) = match name {
        "transfer" => {
            let (to, amount) = (account(node, need(request, "to")?)?, tokens(request)?);
            (
                Writer::new()
                    .byte(method::TRANSFER)
                    .address(to)
                    .amount(amount)
                    .finish(),
                format!(
                    "sending {} to {}",
                    show_tokens(amount),
                    need(request, "to")?
                ),
            )
        }
        "approve" => {
            let (spender, amount) = (account(node, need(request, "spender")?)?, tokens(request)?);
            (
                Writer::new()
                    .byte(method::APPROVE)
                    .address(spender)
                    .amount(amount)
                    .finish(),
                format!(
                    "letting {} spend {}",
                    need(request, "spender")?,
                    show_tokens(amount)
                ),
            )
        }
        "transfer_from" => {
            let owner = account(node, need(request, "owner")?)?;
            let (to, amount) = (account(node, need(request, "to")?)?, tokens(request)?);
            (
                Writer::new()
                    .byte(method::TRANSFER_FROM)
                    .address(owner)
                    .address(to)
                    .amount(amount)
                    .finish(),
                format!(
                    "moving {} from {} to {}",
                    show_tokens(amount),
                    need(request, "owner")?,
                    need(request, "to")?
                ),
            )
        }
        "mint" => {
            let (to, amount) = (account(node, need(request, "to")?)?, tokens(request)?);
            (
                Writer::new()
                    .byte(method::MINT)
                    .address(to)
                    .amount(amount)
                    .finish(),
                format!(
                    "minting {} for {}",
                    show_tokens(amount),
                    need(request, "to")?
                ),
            )
        }
        "burn" => {
            let amount = tokens(request)?;
            (
                Writer::new().byte(method::BURN).amount(amount).finish(),
                format!("burning {}", show_tokens(amount)),
            )
        }
        "pause" => (
            Writer::new().byte(method::PAUSE).finish(),
            "pausing the token".into(),
        ),
        "unpause" => (
            Writer::new().byte(method::UNPAUSE).finish(),
            "unpausing the token".into(),
        ),
        other => return Err(format!("the token has no `{other}` call")),
    };
    node.net
        .submit_as(
            &from,
            Body::Call {
                spell: node.net.token(),
                gas_limit: coven_chain::DEMO_GAS,
                input,
            },
        )
        .map_err(|e| e.to_string())?;
    done(&format!("{from} is {what}"))
}

fn query(node: &Node, request: &Request) -> Reply {
    let name = need(request, "method")?;
    let (input, is_flag) = match name {
        "total_supply" => (Writer::new().byte(method::TOTAL_SUPPLY).finish(), false),
        "balance_of" => (
            Writer::new()
                .byte(method::BALANCE_OF)
                .address(account(node, need(request, "who")?)?)
                .finish(),
            false,
        ),
        "allowance" => (
            Writer::new()
                .byte(method::ALLOWANCE)
                .address(account(node, need(request, "owner")?)?)
                .address(account(node, need(request, "spender")?)?)
                .finish(),
            false,
        ),
        "paused" => (Writer::new().byte(method::PAUSED).finish(), true),
        other => return Err(format!("the token has no `{other}` question")),
    };
    let chain = node.net.chain();
    let outcome = chain
        .spells
        .dry_run(
            node.net.token(),
            Address::ZERO,
            chain.next_slot(),
            coven_chain::DEMO_GAS,
            &input,
        )
        .map_err(|e| e.to_string())?;
    let bytes = outcome.result.map_err(|e| e.to_string())?;
    let value = if is_flag {
        (bytes.first().copied().unwrap_or(0) != 0).to_string()
    } else {
        Reader::new(&bytes)
            .amount()
            .map_err(|e| e.to_string())?
            .to_string()
    };
    Ok(Obj::new()
        .flag("ok", true)
        .str("value", &value)
        .num("gas", outcome.gas_used)
        .finish())
}

fn rotate(node: &mut Node, request: &Request) -> Reply {
    let name = need(request, "validator")?.to_ascii_lowercase();
    if node.net.rotate(&name).map_err(|e| e.to_string())? {
        done(&format!("{name} is announcing a new vote key"))
    } else {
        Err(format!("{name} already has a new vote key on its way"))
    }
}

fn join(node: &mut Node, request: &Request) -> Reply {
    let name = need(request, "name")?.to_ascii_lowercase();
    let first = node.net.join(&name).map_err(|e| e.to_string())?;
    done(&format!(
        "{name} applied for a seat: {} {} is locked once it lands, and it votes from slot {first} (a new moon)",
        node.net.chain().params().seat_bond,
        coven_chain::COIN_SYMBOL
    ))
}

fn leave(node: &mut Node, request: &Request) -> Reply {
    let name = need(request, "name")?.to_ascii_lowercase();
    node.net.leave(&name).map_err(|e| e.to_string())?;
    done(&format!(
        "{name} asked to leave: it stops voting at the next new moon, and the bond comes back then"
    ))
}

fn wallet(node: &mut Node, request: &Request) -> Reply {
    let name = need(request, "name")?;
    let address = node.net.create_wallet(name).map_err(|e| e.to_string())?;
    let name = name.to_ascii_lowercase();
    node.name(address, &name);
    done(&format!(
        "wallet {name} is ready; ask the faucet to fund it"
    ))
}

fn faucet(node: &mut Node, request: &Request) -> Reply {
    let to = account(node, need(request, "to")?)?;
    node.net.faucet(to).map_err(|e| e.to_string())?;
    done("the faucet is sending Esbat, Sabbat and tokens")
}

/// A transaction signed elsewhere, as hex in the body. Nothing is trusted
/// until the chain has checked it (`Devnet::submit_raw`).
fn submit(node: &mut Node, request: &Request) -> Reply {
    let text = std::str::from_utf8(&request.body)
        .map_err(|_| "the body must be the transaction as hex text".to_string())?;
    let bytes = unhex(text.trim().trim_start_matches("0x"))?;
    if bytes.is_empty() {
        return Err("the body is empty: send the signed transaction as hex".to_string());
    }
    let tx = Tx::decode(&bytes).map_err(|e| e.to_string())?;
    let sender = node.net.submit_raw(tx).map_err(|e| e.to_string())?;
    Ok(Obj::new()
        .flag("ok", true)
        .str("message", "queued: it lands in the next block")
        .str("sender", &sender.to_string())
        .num("next_nonce", node.net.next_nonce_of(sender))
        .finish())
}

/// What a wallet needs before it signs: the network, its balances, the number
/// the next transaction must carry (counting the ones still waiting), and what
/// a transfer would cost at most.
fn account_info(node: &Node, request: &Request) -> Reply {
    let address = account(node, need(request, "address")?)?;
    let ledger = &node.net.chain().ledger;
    let transfer = Body::Transfer {
        coin: Coin::Esbat,
        to: address,
        amount: 0,
    };
    Ok(Obj::new()
        .flag("ok", true)
        .str("network", node.net.network().name())
        .num("network_id", u64::from(node.net.network().id()))
        .num("slot", node.net.chain().next_slot())
        .str("address", &address.to_string())
        .big("esbat", ledger.balance_of(Coin::Esbat, address))
        .big("sabbat", ledger.balance_of(Coin::Sabbat, address))
        .num("nonce", node.net.next_nonce_of(address))
        .big("fee_base", FEE_BASE)
        .big("fee_per_gas", FEE_PER_GAS)
        .big("transfer_fee_cap", fee_cap(&transfer))
        .finish())
}

fn unhex(text: &str) -> Result<Vec<u8>, String> {
    let bad = || "the body is not valid hex".to_string();
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return Err(bad());
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).map_err(|_| bad()))
        .collect()
}

fn control(node: &mut Node, request: &Request) -> Reply {
    if let Some(pace) = request.param("pace") {
        let pace: u64 = pace
            .parse()
            .map_err(|_| "pace must be a number".to_string())?;
        node.pace_ms = pace.clamp(MIN_PACE_MS, MAX_PACE_MS);
    }
    match request.param("action") {
        Some("pause") => node.paused = true,
        Some("resume") => node.paused = false,
        Some("step") => {
            node.step();
            return Ok(Obj::new()
                .flag("ok", true)
                .str("message", "played one slot")
                .finish());
        }
        Some(other) => return Err(format!("unknown action `{other}`")),
        None => {}
    }
    done("ok")
}

// ── Reading inputs ──────────────────────────────────────────────────────
fn need<'a>(request: &'a Request, key: &str) -> Result<&'a str, String> {
    request.param(key).ok_or_else(|| format!("missing `{key}`"))
}

/// The sending account: a name, lowercased, that the devnet holds a key for.
fn sender(node: &Node, request: &Request) -> Result<String, String> {
    let name = need(request, "from")?.to_ascii_lowercase();
    match node.net.address_of(&name) {
        Some(_) => Ok(name),
        None => Err(format!("`{name}` is not an account on this devnet")),
    }
}

/// An account by name or by `0x` address.
fn account(node: &Node, text: &str) -> Result<Address, String> {
    if let Some(hex) = text.strip_prefix("0x") {
        return parse_address(hex);
    }
    node.net
        .address_of(&text.to_ascii_lowercase())
        .ok_or_else(|| format!("no account called `{text}`; use a name or a 0x address"))
}

pub fn parse_address(hex: &str) -> Result<Address, String> {
    let bad = || "an address is 0x followed by 40 hex digits".to_string();
    if hex.len() != coven_spells::ADDRESS_LEN * 2 || !hex.is_ascii() {
        return Err(bad());
    }
    let bytes: Result<Vec<u8>, _> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16))
        .collect();
    Address::from_slice(&bytes.map_err(|_| bad())?).ok_or_else(bad)
}

fn tokens(request: &Request) -> Result<u128, String> {
    parse_tokens(need(request, "amount")?)
}

/// A whole number of coins, more than zero.
pub fn parse_coins(text: &str) -> Result<u128, String> {
    let amount: u128 = text
        .trim()
        .parse()
        .map_err(|_| "the amount must be a whole number".to_string())?;
    if amount == 0 {
        return Err("the amount must be more than zero".to_string());
    }
    Ok(amount)
}

/// Sabbat amounts like `12`, `0.5` or `0.000001`: up to 6 decimals.
pub fn parse_sabbat(text: &str) -> Result<u128, String> {
    let text = text.trim();
    let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
    let digits = |s: &str| s.chars().all(|c| c.is_ascii_digit());
    let symbol = coven_chain::MAIN_COIN_SYMBOL;
    if whole.is_empty() && fraction.is_empty() || !digits(whole) || !digits(fraction) {
        return Err(format!("`{text}` is not an amount of {symbol}"));
    }
    if fraction.len() > SBBT_DECIMALS as usize {
        return Err(format!(
            "{symbol} has at most {SBBT_DECIMALS} decimal places"
        ));
    }
    let padded = format!("{fraction:0<width$}", width = SBBT_DECIMALS as usize);
    let too_big = || "that amount is too large".to_string();
    let whole: u128 = if whole.is_empty() {
        0
    } else {
        whole.parse().map_err(|_| too_big())?
    };
    let fraction: u128 = padded.parse().map_err(|_| too_big())?;
    let amount = whole
        .checked_mul(SBBT_UNIT)
        .and_then(|w| w.checked_add(fraction))
        .ok_or_else(too_big)?;
    if amount == 0 {
        return Err("the amount must be more than zero".to_string());
    }
    Ok(amount)
}

/// Token amounts like `12`, `12.5` or `0.000000001`: up to 9 decimals.
pub fn parse_tokens(text: &str) -> Result<u128, String> {
    let text = text.trim();
    let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
    let digits = |s: &str| s.chars().all(|c| c.is_ascii_digit());
    if whole.is_empty() && fraction.is_empty() || !digits(whole) || !digits(fraction) {
        return Err(format!("`{text}` is not an amount of {SYMBOL}"));
    }
    if fraction.len() > usize::from(DECIMALS) {
        return Err(format!("{SYMBOL} has at most {DECIMALS} decimal places"));
    }
    let padded = format!("{fraction:0<width$}", width = usize::from(DECIMALS));
    let too_big = || "that amount is too large".to_string();
    let whole: u128 = if whole.is_empty() {
        0
    } else {
        whole.parse().map_err(|_| too_big())?
    };
    let fraction: u128 = padded.parse().map_err(|_| too_big())?;
    let amount = whole
        .checked_mul(TOKEN_UNIT)
        .and_then(|w| w.checked_add(fraction))
        .ok_or_else(too_big)?;
    if amount == 0 {
        return Err("the amount must be more than zero".to_string());
    }
    Ok(amount)
}

/// `12.5 MTK`, for messages.
fn show_tokens(amount: u128) -> String {
    let (whole, fraction) = (amount / TOKEN_UNIT, amount % TOKEN_UNIT);
    if fraction == 0 {
        format!("{whole} {SYMBOL}")
    } else {
        let fraction = format!("{fraction:09}");
        format!("{whole}.{} {SYMBOL}", fraction.trim_end_matches('0'))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coins_are_whole_numbers() {
        assert_eq!(parse_coins("25"), Ok(25));
        assert!(parse_coins("0").is_err());
        assert!(parse_coins("2.5").is_err());
        assert!(parse_coins("-3").is_err());
        assert!(parse_coins("").is_err());
    }

    #[test]
    fn sabbat_takes_up_to_six_decimals() {
        assert_eq!(parse_sabbat("12"), Ok(12 * SBBT_UNIT));
        assert_eq!(parse_sabbat("0.001"), Ok(1_000));
        assert_eq!(parse_sabbat(".5"), Ok(500_000));
        assert_eq!(parse_sabbat("0.000001"), Ok(1));
        assert!(parse_sabbat("0.0000001").is_err());
        assert!(parse_sabbat("0").is_err());
        assert!(parse_sabbat("1e3").is_err());
        assert!(parse_sabbat("").is_err());
        assert!(parse_sabbat("-1").is_err());
        assert!(parse_sabbat("99999999999999999999999999999999999999999").is_err());
    }

    #[test]
    fn tokens_take_up_to_nine_decimals() {
        assert_eq!(parse_tokens("12"), Ok(12 * TOKEN_UNIT));
        assert_eq!(parse_tokens("12.5"), Ok(12_500_000_000));
        assert_eq!(parse_tokens(".5"), Ok(500_000_000));
        assert_eq!(parse_tokens("0.000000001"), Ok(1));
        assert!(parse_tokens("0.0000000001").is_err());
        assert!(parse_tokens("0").is_err());
        assert!(parse_tokens("1e3").is_err());
        assert!(parse_tokens("").is_err());
        assert!(parse_tokens(".").is_err());
        assert!(parse_tokens("99999999999999999999999999999999999999999").is_err());
    }

    #[test]
    fn token_amounts_read_back() {
        assert_eq!(show_tokens(12_500_000_000), "12.5 MTK");
        assert_eq!(show_tokens(3 * TOKEN_UNIT), "3 MTK");
        assert_eq!(show_tokens(1), "0.000000001 MTK");
    }

    #[test]
    fn addresses_need_forty_hex_digits() {
        let ok = "ab".repeat(20);
        assert!(parse_address(&ok).is_ok());
        assert!(parse_address("abcd").is_err());
        assert!(parse_address(&"zz".repeat(20)).is_err());
    }
}
