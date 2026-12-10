//! `coven spell`: write, build, deploy and use spells from the terminal.
//!
//! ```text
//!   coven spell new NAME            a spell crate to start from (the tip jar)
//!   coven spell build [DIR]         compile it to Wasm, check it, show its ABI
//!   coven spell abi FILE.wasm       the ABI manifest inside a .wasm
//!   coven spell deploy FILE.wasm [ARGS..]   put it on the chain (ARGS: its #[init])
//!   coven spell info SPELL          what a spell is: code, coins, methods
//!   coven spell read SPELL METHOD [ARGS..]  run a method, keep nothing (free)
//!   coven spell call SPELL METHOD [ARGS..] [--pay SBBT] [--pay-esbat N]
//!   coven spell logs SPELL [EVENT]  its events, decoded with its ABI
//! ```
//!
//! Arguments are encoded from the spell's ABI manifest (the `#[spell]` macro
//! writes it; see `docs/devs/03-write-a-spell.md`): `METHOD` is a name or an
//! id, and each argument is written as text for its type (an address can be
//! a name the node knows; an amount can be `2.5sbbt`; bytes can be `0x..`).
//!
//! Dev notes:
//! - Signing happens here, with a wallet from `coven wallet`; the node only
//!   checks and runs. `call` asks the node for a quote first (which runs the
//!   call, so a call that would fail is never signed) and signs the same
//!   body itself, never bytes the node sent.
//! - This is the one place in the CLI that parses arbitrary JSON (ABI
//!   manifests), so it uses `serde_json`.

use crate::log::sabbat;
use crate::node::{parse_address, parse_coins, parse_sabbat, DEFAULT_PORT};
use crate::wallet::{account_at, ask_ok, field, load_wallet};
use crate::{hex, Result};
use coven_chain::{spell_address, wasm_code_hash, Body, Coin, Network, Tx};
use coven_spells::{Address, Reader, Writer};
use serde_json::Value as Json;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};

pub const USAGE: &str = "\
usage: coven spell new NAME [--dir DIR]
       coven spell build [DIR]
       coven spell abi FILE.wasm
       coven spell deploy FILE.wasm [ARGS..] [--salt N] [--gas N]
       coven spell info SPELL
       coven spell read SPELL METHOD [ARGS..]
       coven spell call SPELL METHOD [ARGS..] [--pay SBBT] [--pay-esbat ESBT]
       coven spell logs SPELL [EVENT]

  --name NAME      the wallet that signs (default: default)
  --node URL       the node (default: http://127.0.0.1:7878)
  --network NAME   testnet (default) or mainnet
  --no-wait        do not wait for the transaction to land

SPELL is a 0x address. METHOD is a name or an id from the spell's ABI.
Arguments follow the method's types: u8, u64, bool (true/false), amount
(smallest units, or 2.5sbbt), address (0x.. or a name), string, bytes (0x..
or text), hash (0x + 64 hex digits).
";

/// How long `deploy` and `call` wait for the block.
const WAIT: Duration = Duration::from_secs(40);
/// Gas for a deploy's setup call when nobody says.
const DEPLOY_GAS: u64 = 1_000_000;

struct Options {
    command: String,
    positional: Vec<String>,
    name: String,
    node: String,
    network: Network,
    salt: u64,
    gas: Option<u64>,
    pay_sabbat: u128,
    pay_esbat: u128,
    dir: Option<PathBuf>,
    wait: bool,
}

pub fn run(args: &[String]) -> Result<ExitCode> {
    if args.is_empty() || args.iter().any(|a| a == "--help" || a == "-h") {
        print!("{USAGE}");
        return Ok(ExitCode::SUCCESS);
    }
    let options = parse(args)?;
    match options.command.as_str() {
        "new" => new(&options)?,
        "build" => build(&options)?,
        "abi" => show_abi(&options)?,
        "deploy" => deploy(&options)?,
        "info" => info(&options)?,
        "read" => read(&options)?,
        "call" => call(&options)?,
        "logs" => logs(&options)?,
        other => return Err(format!("unknown spell command `{other}`\n\n{USAGE}").into()),
    }
    Ok(ExitCode::SUCCESS)
}

fn parse(args: &[String]) -> Result<Options> {
    let mut options = Options {
        command: args[0].clone(),
        positional: Vec::new(),
        name: "default".to_string(),
        node: format!("http://127.0.0.1:{DEFAULT_PORT}"),
        network: Network::Testnet,
        salt: 0,
        gas: None,
        pay_sabbat: 0,
        pay_esbat: 0,
        dir: None,
        wait: true,
    };
    let mut rest = args[1..].iter();
    while let Some(arg) = rest.next() {
        let mut value = |flag: &str| -> Result<String> {
            rest.next()
                .cloned()
                .ok_or_else(|| format!("{flag} needs a value").into())
        };
        match arg.as_str() {
            "--name" => options.name = value("--name")?,
            "--node" => options.node = value("--node")?,
            "--network" => {
                let text = value("--network")?;
                options.network = Network::parse(&text)
                    .ok_or_else(|| format!("--network must be testnet or mainnet, not `{text}`"))?;
            }
            "--salt" => {
                options.salt = value("--salt")?
                    .parse()
                    .map_err(|_| "--salt is a whole number")?
            }
            "--gas" => {
                options.gas = Some(
                    value("--gas")?
                        .parse()
                        .map_err(|_| "--gas is a whole number")?,
                )
            }
            "--pay" => options.pay_sabbat = parse_sabbat(&value("--pay")?)?,
            "--pay-esbat" => options.pay_esbat = parse_coins(&value("--pay-esbat")?)?,
            "--dir" => options.dir = Some(PathBuf::from(value("--dir")?)),
            "--no-wait" => options.wait = false,
            flag if flag.starts_with("--") => return Err(format!("unknown option `{flag}`").into()),
            _ => options.positional.push(arg.clone()),
        }
    }
    Ok(options)
}

// ── new and build ───────────────────────────────────────────────────────

/// The tip jar is the template: a complete, small, working spell.
const TEMPLATE_LIB: &str = include_str!("../../../guests/tip-jar/src/lib.rs");

fn new(options: &Options) -> Result<()> {
    let [name] = options.positional.as_slice() else {
        return Err(format!("new needs a NAME\n\n{USAGE}").into());
    };
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        || name.starts_with('-')
    {
        return Err("a spell's name is lowercase letters, digits and -, like `moon-market`".into());
    }
    let dir = options.dir.clone().unwrap_or_else(|| PathBuf::from(name));
    if dir.exists() {
        return Err(format!("{} already exists; nothing was written", dir.display()).into());
    }
    let sdk = Path::new(env!("CARGO_MANIFEST_DIR")).join("../sdk");
    let sdk = sdk.canonicalize().unwrap_or(sdk);
    std::fs::create_dir_all(dir.join("src"))?;
    std::fs::write(
        dir.join("Cargo.toml"),
        format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\npublish = false\n\n\
             [lib]\ncrate-type = [\"cdylib\", \"rlib\"]\n\n\
             [dependencies]\ncoven-sdk = {{ path = \"{}\" }}\n\n\
             # Its own workspace: it builds for wasm32, not for this computer.\n[workspace]\n\n\
             [profile.release]\nopt-level = \"z\"\nlto = true\ncodegen-units = 1\npanic = \"abort\"\n\
             strip = \"debuginfo\" # keep the custom sections: the ABI lives in one\n",
            sdk.display()
        ),
    )?;
    std::fs::write(dir.join("src/lib.rs"), TEMPLATE_LIB)?;
    std::fs::write(dir.join(".gitignore"), "/target\n")?;
    println!("made {} (a tip jar to start from)", dir.display());
    println!("next: cd {} && coven spell build", dir.display());
    Ok(())
}

fn build(options: &Options) -> Result<()> {
    let dir = options
        .positional
        .first()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let manifest = dir.join("Cargo.toml");
    let text = std::fs::read_to_string(&manifest).map_err(|_| {
        format!(
            "no Cargo.toml in {}; run this in a spell's folder",
            dir.display()
        )
    })?;
    let crate_name = text
        .lines()
        .find_map(|l| {
            l.trim()
                .strip_prefix("name = \"")?
                .strip_suffix('"')
                .map(str::to_string)
        })
        .ok_or("Cargo.toml has no package name")?;
    let status = Command::new("cargo")
        .args(["build", "--release", "--target", "wasm32-unknown-unknown"])
        .current_dir(&dir)
        .status()
        .map_err(|e| format!("could not run cargo: {e}"))?;
    if !status.success() {
        return Err(
            "the build failed (if it says the target is missing: rustup target add wasm32-unknown-unknown)"
                .into(),
        );
    }
    let wasm_path = dir
        .join("target/wasm32-unknown-unknown/release")
        .join(format!("{}.wasm", crate_name.replace('-', "_")));
    let wasm = std::fs::read(&wasm_path)
        .map_err(|_| format!("cargo said yes, but {} is missing", wasm_path.display()))?;
    check_and_describe(&wasm_path, &wasm)
}

fn check_and_describe(path: &Path, wasm: &[u8]) -> Result<()> {
    coven_vm::Vm::new()
        .load(wasm)
        .map_err(|why| format!("the chain would refuse this spell: {why}"))?;
    println!("{}", path.display());
    println!(
        "  {} bytes, code {}",
        wasm.len(),
        hex::encode(&wasm_code_hash(wasm))
    );
    println!(
        "  deploying it costs about {} SBBT in fees, plus its setup gas",
        sabbat(coven_chain::FEE_BASE + wasm.len() as u128 * coven_chain::FEE_PER_DEPLOY_BYTE)
    );
    match coven_vm::abi_of(wasm) {
        Some(abi) => print_abi(&parse_abi(&abi)?),
        None => println!("  no ABI manifest inside (write it with #[spell] to get call forms)"),
    }
    Ok(())
}

fn show_abi(options: &Options) -> Result<()> {
    let [file] = options.positional.as_slice() else {
        return Err(format!("abi needs FILE.wasm\n\n{USAGE}").into());
    };
    let wasm = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
    check_and_describe(Path::new(file), &wasm)
}

// ── The ABI ─────────────────────────────────────────────────────────────

fn parse_abi(text: &str) -> Result<Json> {
    let abi: Json = serde_json::from_str(text)
        .map_err(|e| format!("the ABI manifest is not valid JSON: {e}"))?;
    if abi.get("coven_abi").and_then(Json::as_u64) != Some(1) {
        return Err("not a coven_abi 1 manifest".into());
    }
    Ok(abi)
}

fn print_abi(abi: &Json) {
    println!("  spell {}", abi["name"].as_str().unwrap_or("?"));
    for m in abi["methods"].as_array().into_iter().flatten() {
        let args: Vec<String> = m["args"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|a| {
                format!(
                    "{}: {}",
                    a["name"].as_str().unwrap_or("?"),
                    a["type"].as_str().unwrap_or("?")
                )
            })
            .collect();
        let returns: Vec<&str> = m["returns"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Json::as_str)
            .collect();
        let mut tags = vec![m["kind"].as_str().unwrap_or("call")];
        if m["payable"].as_bool() == Some(true) {
            tags.push("payable");
        }
        println!(
            "    {:>3}  {}({}){}  [{}]",
            m["id"],
            m["name"].as_str().unwrap_or("?"),
            args.join(", "),
            if returns.is_empty() {
                String::new()
            } else {
                format!(" -> {}", returns.join(", "))
            },
            tags.join(", ")
        );
    }
    for e in abi["events"].as_array().into_iter().flatten() {
        println!(
            "    event {}  topic {}",
            e["signature"].as_str().unwrap_or("?"),
            e["topic"].as_str().unwrap_or("?")
        );
    }
}

fn method<'a>(abi: &'a Json, wanted: &str) -> Result<&'a Json> {
    abi["methods"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|m| {
            m["name"].as_str() == Some(wanted) || wanted.parse::<u64>().ok() == m["id"].as_u64()
        })
        .ok_or_else(|| {
            format!("the spell has no method `{wanted}` (coven spell info shows them)").into()
        })
}

/// Encodes `texts` as the arguments `m` takes, after its id.
fn encode_call(options: &Options, m: &Json, texts: &[String]) -> Result<Vec<u8>> {
    let args = m["args"].as_array().cloned().unwrap_or_default();
    if args.len() != texts.len() {
        let names: Vec<String> = args
            .iter()
            .map(|a| {
                format!(
                    "{}: {}",
                    a["name"].as_str().unwrap_or("?"),
                    a["type"].as_str().unwrap_or("?")
                )
            })
            .collect();
        return Err(format!(
            "{} takes {} argument(s): {}",
            m["name"].as_str().unwrap_or("?"),
            args.len(),
            names.join(", ")
        )
        .into());
    }
    let id = u8::try_from(m["id"].as_u64().ok_or("a method has no id")?)?;
    let mut out = Writer::new().byte(id);
    for (arg, text) in args.iter().zip(texts) {
        out = encode_one(options, out, arg["type"].as_str().unwrap_or(""), text)
            .map_err(|e| format!("{}: {e}", arg["name"].as_str().unwrap_or("argument")))?;
    }
    Ok(out.finish())
}

fn encode_one(options: &Options, out: Writer, kind: &str, text: &str) -> Result<Writer> {
    Ok(match kind {
        "u8" => out.byte(text.parse().map_err(|_| "a number from 0 to 255")?),
        "u64" => out.number(text.parse().map_err(|_| "a whole number")?),
        "bool" => out.byte(match text {
            "true" | "1" | "yes" => 1,
            "false" | "0" | "no" => 0,
            _ => return Err("true or false".into()),
        }),
        "amount" => out.amount(amount(text)?),
        "address" => out.address(address(options, text)?),
        "string" => out.bytes(text.as_bytes()),
        "bytes" => out.bytes(&bytes_arg(text)?),
        "hash" => {
            let b = bytes_arg(text)?;
            if b.len() != 32 {
                return Err("a hash is 0x and 64 hex digits".into());
            }
            out.bytes(&b)
        }
        other => return Err(format!("unknown type `{other}` in the ABI").into()),
    })
}

/// `1500000` (smallest units) or `1.5sbbt` / `3esbt`.
fn amount(text: &str) -> Result<u128> {
    let lower = text.to_ascii_lowercase();
    if let Some(n) = lower
        .strip_suffix("sbbt")
        .or_else(|| lower.strip_suffix("sabbat"))
    {
        return Ok(parse_sabbat(n.trim())?);
    }
    if let Some(n) = lower
        .strip_suffix("esbt")
        .or_else(|| lower.strip_suffix("esbat"))
    {
        return Ok(parse_coins(n.trim())?);
    }
    text.parse()
        .map_err(|_| "an amount: smallest units, or like 2.5sbbt".into())
}

fn address(options: &Options, text: &str) -> Result<Address> {
    match text.strip_prefix("0x") {
        Some(digits) => Ok(parse_address(digits)?),
        None => {
            let found = account_at(&options.node, text)?;
            Ok(parse_address(found.address.trim_start_matches("0x"))?)
        }
    }
}

fn bytes_arg(text: &str) -> Result<Vec<u8>> {
    match text.strip_prefix("0x") {
        Some(digits) => Ok(hex::decode(digits).map_err(|_| "bad hex")?),
        None => Ok(text.as_bytes().to_vec()),
    }
}

/// Values of `kinds` read from `bytes`, as text a person reads.
fn decode_values(kinds: &[&str], bytes: &[u8]) -> Result<Vec<String>> {
    let mut r = Reader::new(bytes);
    let mut out = Vec::new();
    for kind in kinds {
        let bad = |_| format!("the answer does not match the ABI ({kind})");
        out.push(match *kind {
            "u8" => r.byte().map_err(bad)?.to_string(),
            "u64" => r.number().map_err(bad)?.to_string(),
            "bool" => (r.byte().map_err(bad)? != 0).to_string(),
            "amount" => {
                let a = r.amount().map_err(bad)?;
                format!("{a} ({} SBBT)", sabbat(a))
            }
            "address" => r.address().map_err(bad)?.to_string(),
            "string" => format!("{:?}", String::from_utf8_lossy(r.bytes().map_err(bad)?)),
            _ => format!("0x{}", hex::encode(r.bytes().map_err(bad)?)),
        });
    }
    Ok(out)
}

fn kinds(list: &Json) -> Vec<&str> {
    list.as_array()
        .into_iter()
        .flatten()
        .map(|v| v.as_str().or_else(|| v["type"].as_str()).unwrap_or(""))
        .collect()
}

// ── Using the node ──────────────────────────────────────────────────────

fn spell_param(options: &Options) -> Result<Address> {
    let text = options
        .positional
        .first()
        .ok_or("say which spell: a 0x address")?;
    address(options, text)
}

/// The spell's description from the node, and its ABI if it has one.
fn describe(options: &Options, spell: Address) -> Result<(Json, Option<Json>)> {
    let text = ask_ok(
        &options.node,
        "GET",
        &format!("/api/spell?address={spell}"),
        &[],
    )?;
    let info: Json = serde_json::from_str(&text).map_err(|e| format!("the node's answer: {e}"))?;
    let abi = match &info["abi"] {
        Json::Null => None,
        abi => Some(abi.clone()),
    };
    Ok((info, abi))
}

fn need_abi(abi: Option<Json>) -> Result<Json> {
    abi.ok_or_else(|| {
        "this spell has no ABI manifest; send raw call data with coven wallet tools instead".into()
    })
}

fn info(options: &Options) -> Result<()> {
    let spell = spell_param(options)?;
    let (info, abi) = describe(options, spell)?;
    println!(
        "spell {spell}  ({} code {})",
        info["kind"].as_str().unwrap_or("?"),
        info["code"].as_str().unwrap_or("?")
    );
    let coin = |k: &str| {
        info[k]
            .as_str()
            .and_then(|s| s.parse::<u128>().ok())
            .unwrap_or(0)
    };
    println!(
        "  holds {} SBBT and {} ESBT; {} stored values",
        sabbat(coin("sabbat")),
        coin("esbat"),
        info["values"]
    );
    match abi {
        Some(abi) => print_abi(&abi),
        None => println!("  no ABI manifest"),
    }
    Ok(())
}

fn read(options: &Options) -> Result<()> {
    let spell = spell_param(options)?;
    let wanted = options.positional.get(1).ok_or("say which method")?;
    let abi = need_abi(describe(options, spell)?.1)?;
    let m = method(&abi, wanted)?;
    let input = encode_call(options, m, &options.positional[2..])?;
    let from = load_wallet(&options.name)
        .map(|w| w.address.to_string())
        .unwrap_or_default();
    let text = ask_ok(
        &options.node,
        "POST",
        &format!("/api/spell/read?address={spell}&from={from}"),
        hex::encode(&input).as_bytes(),
    )?;
    let reply: Json = serde_json::from_str(&text)?;
    if reply["ok"].as_bool() != Some(true) {
        return Err(format!("it fails: {}", reply["error"].as_str().unwrap_or("?")).into());
    }
    let output = hex::decode(reply["output"].as_str().unwrap_or(""))?;
    for value in decode_values(&kinds(&m["returns"]), &output)? {
        println!("{value}");
    }
    eprintln!("({} gas, nothing kept)", reply["gas"]);
    Ok(())
}

fn call(options: &Options) -> Result<()> {
    let spell = spell_param(options)?;
    let wanted = options.positional.get(1).ok_or("say which method")?;
    let abi = need_abi(describe(options, spell)?.1)?;
    let m = method(&abi, wanted)?;
    if m["kind"].as_str() == Some("view") {
        eprintln!("(that is a view: `coven spell read` runs it for free)");
    }
    let input = encode_call(options, m, &options.positional[2..])?;
    let mut value = Vec::new();
    if options.pay_esbat > 0 {
        value.push((Coin::Esbat, options.pay_esbat));
    }
    if options.pay_sabbat > 0 {
        value.push((Coin::Sabbat, options.pay_sabbat));
    }
    let mut wallet = load_wallet(&options.name)?;
    let me = account_at(&options.node, &wallet.address.to_string())?;
    same_network(options, &me.network)?;
    let value_field: Vec<String> = value
        .iter()
        .map(|(c, a)| {
            format!(
                "{}:{a}",
                if *c == Coin::Sabbat {
                    "sabbat"
                } else {
                    "esbat"
                }
            )
        })
        .collect();
    let quote = ask_ok(
        &options.node,
        "POST",
        &format!("/api/spell/quote?address={spell}&from={}", wallet.address),
        format!(
            "input={}&value={}",
            hex::encode(&input),
            value_field.join(",")
        )
        .as_bytes(),
    )?;
    let gas_limit: u64 = field(&quote, "gas_limit")
        .and_then(|g| g.parse().ok())
        .ok_or("the node's quote had no gas limit")?;
    let gas_limit = options.gas.unwrap_or(gas_limit);
    let body = if value.is_empty() {
        Body::Call {
            spell,
            gas_limit,
            input,
        }
    } else {
        Body::CallWith {
            spell,
            gas_limit,
            value,
            input,
        }
    };
    let fee = coven_chain::fee_cap(&body);
    let signed = wallet.sign_tx(options.network, me.nonce, body)?;
    let tx = Tx::Signed(signed);
    ask_ok(
        &options.node,
        "POST",
        "/api/submit",
        hex::encode(&tx.encode()).as_bytes(),
    )?;
    println!(
        "called {}.{} (at most {} SBBT in fees)",
        abi["name"].as_str().unwrap_or("spell"),
        m["name"].as_str().unwrap_or("?"),
        sabbat(fee)
    );
    if options.wait {
        wait_for(options, &tx)?;
    }
    Ok(())
}

fn deploy(options: &Options) -> Result<()> {
    let file = options.positional.first().ok_or("deploy needs FILE.wasm")?;
    let wasm = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
    coven_vm::Vm::new()
        .load(&wasm)
        .map_err(|why| format!("the chain would refuse this spell: {why}"))?;
    let init = match coven_vm::abi_of(&wasm) {
        Some(text) => {
            let abi = parse_abi(&text)?;
            match abi["methods"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|m| m["kind"] == "init")
            {
                Some(m) => encode_call(options, m, &options.positional[1..])?,
                None => Vec::new(),
            }
        }
        None if options.positional.len() > 1 => {
            return Err(
                "this spell has no ABI manifest, so its setup arguments cannot be encoded".into(),
            )
        }
        None => Vec::new(),
    };
    let mut wallet = load_wallet(&options.name)?;
    let me = account_at(&options.node, &wallet.address.to_string())?;
    same_network(options, &me.network)?;
    let address = spell_address(wallet.address, options.salt, &wasm_code_hash(&wasm));
    let body = Body::Deploy {
        salt: options.salt,
        gas_limit: options.gas.unwrap_or(DEPLOY_GAS),
        wasm,
        init,
    };
    let fee = coven_chain::fee_cap(&body);
    let signed = wallet.sign_tx(options.network, me.nonce, body)?;
    let tx = Tx::Signed(signed);
    ask_ok(
        &options.node,
        "POST",
        "/api/submit",
        hex::encode(&tx.encode()).as_bytes(),
    )?;
    println!(
        "deploying to {address} (at most {} SBBT in fees)",
        sabbat(fee)
    );
    if options.wait {
        wait_for(options, &tx)?;
    }
    Ok(())
}

fn same_network(options: &Options, network: &str) -> Result<()> {
    if network == options.network.name() {
        return Ok(());
    }
    Err(format!(
        "the node is on the {network}, but you asked for the {} (--network). Nothing was signed.",
        options.network.name()
    )
    .into())
}

/// Waits for `tx` to land and says how it went.
fn wait_for(options: &Options, tx: &Tx) -> Result<()> {
    let id = hex::encode(&tx.id());
    let start = Instant::now();
    while start.elapsed() < WAIT {
        std::thread::sleep(Duration::from_millis(500));
        let Ok(text) = ask_ok(
            &options.node,
            "GET",
            &format!("/api/explorer/tx?id={id}"),
            &[],
        ) else {
            continue;
        };
        let status = field(&text, "status").unwrap_or_default();
        let slot = field(&text, "slot").unwrap_or_default();
        match field(&text, "reason") {
            Some(reason) => {
                return Err(format!("it landed in slot {slot} but failed: {reason}").into())
            }
            None => {
                println!("landed in slot {slot}: {status} (tx {id})");
                return Ok(());
            }
        }
    }
    Err(format!(
        "not in a block after {}s; it may still land (tx {id})",
        WAIT.as_secs()
    )
    .into())
}

fn logs(options: &Options) -> Result<()> {
    let spell = spell_param(options)?;
    let (_, abi) = describe(options, spell)?;
    let events: Vec<Json> = abi
        .as_ref()
        .and_then(|a| a["events"].as_array().cloned())
        .unwrap_or_default();
    let topic = match options.positional.get(1) {
        Some(wanted) => Some(
            events
                .iter()
                .find(|e| e["name"].as_str() == Some(wanted.as_str()))
                .and_then(|e| e["topic"].as_str())
                .ok_or_else(|| format!("the spell's ABI has no event `{wanted}`"))?
                .to_string(),
        ),
        None => None,
    };
    let text = ask_ok(
        &options.node,
        "GET",
        &format!(
            "/api/logs?spell={spell}&topic={}",
            topic.unwrap_or_default()
        ),
        &[],
    )?;
    let reply: Json = serde_json::from_str(&text)?;
    let found = reply["logs"].as_array().cloned().unwrap_or_default();
    if found.is_empty() {
        println!("no logs (the node remembers recent blocks only)");
    }
    for log in found {
        let first = log["topics"][0]
            .as_str()
            .unwrap_or("")
            .trim_start_matches("0x");
        let data = hex::decode(log["data"].as_str().unwrap_or(""))?;
        let line = match events.iter().find(|e| e["topic"].as_str() == Some(first)) {
            Some(event) => {
                let fields: Vec<&str> = event["fields"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|f| f["name"].as_str())
                    .collect();
                let values = decode_values(&kinds(&event["fields"]), &data).unwrap_or_default();
                let pairs: Vec<String> = fields
                    .iter()
                    .zip(values)
                    .map(|(n, v)| format!("{n}={v}"))
                    .collect();
                format!(
                    "{} {}",
                    event["name"].as_str().unwrap_or("?"),
                    pairs.join(" ")
                )
            }
            None => format!("topic 0x{first} data 0x{}", hex::encode(&data)),
        };
        println!("slot {:>6}  {line}", log["slot"]);
    }
    Ok(())
}
