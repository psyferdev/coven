//! Any spell, through the node: what it is, reading it, calling it, and
//! finding its logs. What `coven spell`, the explorer's spell page and
//! wallets use.
//!
//! ```text
//!   GET  /api/spell        ?address=          its code, kind, ABI manifest, coins, storage size
//!   POST /api/spell/read   ?address=&from=    body: call data as hex; runs it, keeps nothing
//!   POST /api/spell/quote  ?address=&from=    body: input=<hex>&value=sabbat:N,esbat:N
//!                                             the gas, the most it costs, the exact bytes to sign
//!   POST /api/spell/send   ?address=&from=NAME  the same, signed by the node (devnet only)
//!   GET  /api/logs         ?spell=&topic=&before=&limit=  logs, newest first
//! ```
//!
//! Dev notes:
//! - Amounts in `value` are in the coin's smallest unit (Sabbat has 6
//!   decimals). The CLI and the app convert for people.
//! - The ABI manifest is passed through as it was deployed (raw JSON). The
//!   node never interprets it; it is a description, not a rule.
//! - A quote runs the call first (with its coins, against real balances), so
//!   a call that would fail is refused before anyone signs it.

use super::actions::{account, need, Reply};
use super::http::Request;
use super::json::{array, Obj};
use super::spaces::{friendly, GAS_MARGIN_FLAT, GAS_MARGIN_PERCENT};
use super::state::Node;
use crate::hex;
use coven_chain::{fee_cap, Body, Coin, MAX_TX_GAS};
use coven_spells::{Address, Amount, Asset, MAX_VALUE_ITEMS};

pub fn handle(node: &mut Node, request: &Request) -> Option<Reply> {
    Some(match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/api/spell") => describe(node, request),
        ("POST", "/api/spell/read") => read(node, request),
        ("POST", "/api/spell/quote") => quote(node, request).map(|(json, _)| json),
        ("POST", "/api/spell/send") => send(node, request),
        ("GET", "/api/logs") => node.explorer_logs(request),
        _ => return None,
    })
}

fn spell_param(node: &Node, request: &Request) -> Result<Address, String> {
    let spell = account(node, need(request, "address")?)?;
    if !node.net.chain().spells.contains(spell) {
        return Err(format!("there is no spell at {spell}"));
    }
    Ok(spell)
}

fn describe(node: &Node, request: &Request) -> Reply {
    let spell = spell_param(node, request)?;
    let chain = node.net.chain();
    let code = chain.spells.code_of(spell).expect("checked above");
    let values = chain
        .spells
        .list()
        .into_iter()
        .find(|(a, _, _)| *a == spell)
        .map_or(0, |(_, _, n)| n);
    Ok(Obj::new()
        .flag("ok", true)
        .raw("spell", &node.party(spell))
        .str("code", &hex::encode(&code))
        .str(
            "kind",
            if chain.spells.is_wasm(spell) {
                "wasm"
            } else {
                "native"
            },
        )
        .raw("abi", chain.spells.abi_of(spell).unwrap_or("null"))
        .big("sabbat", chain.ledger.balance_of(Coin::Sabbat, spell))
        .big("esbat", chain.ledger.balance_of(Coin::Esbat, spell))
        .num("values", values as u64)
        .finish())
}

fn input_from(text: &str) -> Result<Vec<u8>, String> {
    let text = text.trim().trim_start_matches("0x");
    hex::decode(text).map_err(|_| "the call data must be hex".to_string())
}

/// `sabbat:1500000,esbat:2` (smallest units), in coin order, one per coin.
pub fn parse_value(text: &str) -> Result<Vec<(Coin, Amount)>, String> {
    let mut value: Vec<(Coin, Amount)> = Vec::new();
    for part in text.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let (coin, amount) = part
            .split_once(':')
            .ok_or_else(|| format!("`{part}`: write coins as sabbat:AMOUNT,esbat:AMOUNT"))?;
        let coin = match coin.trim().to_ascii_lowercase().as_str() {
            "sabbat" | "sbbt" => Coin::Sabbat,
            "esbat" | "esbt" => Coin::Esbat,
            other => return Err(format!("`{other}` is not a coin: sabbat or esbat")),
        };
        let amount: Amount = amount
            .trim()
            .parse()
            .map_err(|_| format!("`{amount}`: amounts are whole numbers of the smallest unit"))?;
        if amount == 0 {
            continue;
        }
        if value.iter().any(|(c, _)| *c == coin) {
            return Err(format!("{} is named twice", coin.symbol()));
        }
        value.push((coin, amount));
    }
    value.sort_by_key(|(coin, _)| coin.id());
    if value.len() > MAX_VALUE_ITEMS {
        return Err("too many coins".to_string());
    }
    Ok(value)
}

fn assets(value: &[(Coin, Amount)]) -> Vec<(Asset, Amount)> {
    value.iter().map(|(c, a)| (c.asset(), *a)).collect()
}

fn read(node: &Node, request: &Request) -> Reply {
    let spell = spell_param(node, request)?;
    let from = match request.param("from") {
        Some(who) if !who.is_empty() => account(node, who)?,
        _ => Address::ZERO,
    };
    let text = std::str::from_utf8(&request.body).map_err(|_| "the body must be hex")?;
    let input = input_from(text)?;
    let chain = node.net.chain();
    let outcome = chain
        .spells
        .dry_run_with(
            Some(&chain.ledger),
            spell,
            from,
            &[],
            chain.next_slot(),
            MAX_TX_GAS,
            &input,
        )
        .map_err(|e| e.to_string())?;
    let mut obj = Obj::new()
        .num("gas", outcome.gas_used)
        .num("events", outcome.events.len() as u64);
    obj = match outcome.result {
        Ok(output) => obj.flag("ok", true).str("output", &hex::encode(&output)),
        Err(error) => obj
            .flag("ok", false)
            .str("error", &friendly(&error.to_string()))
            .num("code", u64::from(error.code())),
    };
    Ok(obj.finish())
}

/// Runs the call as `from` would send it, and says what to sign.
fn quote(node: &Node, request: &Request) -> Result<(String, Body), String> {
    let spell = spell_param(node, request)?;
    let from = account(node, need(request, "from")?)?;
    let input = input_from(&request.field("input").unwrap_or_default())?;
    let value = parse_value(&request.field("value").unwrap_or_default())?;
    let chain = node.net.chain();
    let outcome = chain
        .spells
        .dry_run_with(
            Some(&chain.ledger),
            spell,
            from,
            &assets(&value),
            chain.next_slot(),
            MAX_TX_GAS,
            &input,
        )
        .map_err(|e| e.to_string())?;
    if let Err(error) = outcome.result {
        return Err(format!(
            "the call would fail: {}",
            friendly(&error.to_string())
        ));
    }
    let gas_used = outcome.gas_used;
    let gas_limit =
        (gas_used + gas_used * GAS_MARGIN_PERCENT / 100 + GAS_MARGIN_FLAT).min(MAX_TX_GAS);
    let body = if value.is_empty() {
        Body::Call {
            spell,
            gas_limit,
            input: input.clone(),
        }
    } else {
        Body::CallWith {
            spell,
            gas_limit,
            value: value.clone(),
            input: input.clone(),
        }
    };
    let coins: Vec<String> = value
        .iter()
        .map(|(coin, amount)| {
            Obj::new()
                .str("coin", coin.symbol())
                .big("amount", *amount)
                .finish()
        })
        .collect();
    let json = Obj::new()
        .flag("ok", true)
        .raw("spell", &node.party(spell))
        .num("gas_used", gas_used)
        .num("gas_limit", gas_limit)
        .big("fee_cap", fee_cap(&body))
        .str("input", &hex::encode(&input))
        .raw("value", &array(coins))
        .str("body", &hex::encode(&body.encode()))
        .finish();
    Ok((json, body))
}

fn send(node: &mut Node, request: &Request) -> Reply {
    let from = need(request, "from")?.to_string();
    let (json, body) = quote(node, request)?;
    node.net.submit_as(&from, body).map_err(|e| e.to_string())?;
    Ok(json)
}
