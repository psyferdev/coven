//! `coven gather`: start a devnet and watch it run.
//!
//!     coven gather                      # 4 validators, 40 slots
//!     coven gather --slots 0            # run until you press Ctrl-C
//!     coven gather --validators 7 --quiet
//!     coven gather --steady --pace 0    # nobody flaky, as fast as possible
//!
//! Everything runs in this one process: the validators, their one-time vote
//! keys, the chain, the demo token. No setup, no files. See `log.rs` for what
//! the output means.
//!
//! Dev notes:
//! - This file only reads the command line, drives the loop, and prints. The
//!   chain logic is in `coven-chain` (`devnet.rs`), the formatting in
//!   `log.rs`.
//! - `--pace` is a sleep between slots so you can watch. Tests use
//!   `--pace 0`.
//! - Output goes through `emit`, which stops quietly if the reader goes away
//!   (`coven gather | head` should not print a panic).

use crate::log::{Log, Row, Style};
use crate::node;
use crate::Result;
use coven_chain::{
    Config, Devnet, Network, SlotResult, MAX_KEY_HEIGHT, MIN_KEY_HEIGHT, UNBOND_MOONS,
};
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::thread::sleep;
use std::time::Duration;

// ── Settings ────────────────────────────────────────────────────────────
const DEFAULT_SLOTS: u64 = 40;
const DEFAULT_VALIDATORS: usize = 4;
/// Fewer than four validators cannot lose one and still finalize.
const MIN_VALIDATORS: usize = 4;
const MAX_VALIDATORS: usize = 10;
const DEFAULT_PACE_MS: u64 = 300;

pub const USAGE: &str = "\
coven gather [options]       start a devnet and watch it

  --slots N          how many slots to play (default 40; 0 = until Ctrl-C)
  --validators N     4 to 10 (default 4)
  --pace MS          wait this long between slots (default 300; 0 = fast)
  --key-height H     each vote key lasts 2^H slots, 5 to 10 (default 5)
  --steady           nobody is flaky (by default the last validator is)
  --unbond-moons N   moons a leaving seat's bond stays locked (default is 3 days;
                     try 0 or 1 to watch a leave finish)
  --network NAME     testnet (default) or mainnet. The testnet has a faucet and play
                     money. `mainnet` is a REHEARSAL of the real rules (exactly
                     100,000,000 Sabbat, no faucet) on this one machine, with public
                     keys: it shows how mainnet will work, it is not mainnet.
  --wasm FILE        run the demo token from this compiled Wasm spell (see
                     guests/managed-token) instead of the built-in native one
  --quiet            only slot lines, key changes and skips
  --serve            also open a web front end on this computer (see --port)
  --port N           port for --serve (default 7878; 0 picks a free one)
";

struct Options {
    slots: u64,
    validators: usize,
    pace: Duration,
    key_height: u8,
    unbond_moons: u64,
    /// The demo token as a compiled Wasm file (`--wasm`), if given.
    wasm: Option<PathBuf>,
    network: Network,
    steady: bool,
    quiet: bool,
    /// Run the web front end too (`--serve`), on `port`.
    serve: bool,
    port: u16,
    /// Whether `--slots` was given (serving defaults to "keep going").
    slots_given: bool,
}

pub fn run(args: &[String]) -> Result<ExitCode> {
    let Some(options) = parse(args)? else {
        print!("{USAGE}");
        return Ok(ExitCode::SUCCESS);
    };

    let token_wasm = match &options.wasm {
        Some(path) => {
            Some(std::fs::read(path).map_err(|e| format!("--wasm {}: {e}", path.display()))?)
        }
        None => None,
    };
    let config = Config {
        validators: options.validators,
        key_height: options.key_height,
        flaky: !options.steady,
        traffic: true,
        unbond_moons: options.unbond_moons,
        token_wasm,
        network: options.network,
        ..Config::default()
    };
    if options.serve {
        return node::serve(
            &config,
            node::Options {
                port: options.port,
                pace_ms: u64::try_from(options.pace.as_millis()).unwrap_or(u64::MAX),
                limit: (options.slots_given && options.slots > 0).then_some(options.slots),
                quiet: options.quiet,
            },
        );
    }
    let mut net = Devnet::new(&config)?;
    let accounts = net.accounts();

    let mut log = Log::new(Style::detect(), options.quiet).for_network(options.network);
    for (name, address) in &accounts {
        log.name(*address, name);
    }
    log.name(net.token(), "token");

    if !emit(&log.banner(&config, &accounts, net.token())) {
        return Ok(ExitCode::SUCCESS);
    }

    let (mut played, mut finalized) = (0u64, 0u64);
    // Esbat the slots created, counted as they are paid (the founders' bonds
    // and the testnet faucet's stock are made at genesis, not by slots).
    let mut created = 0u128;
    while options.slots == 0 || played < options.slots {
        let report = net.step();
        played += 1;
        if let SlotResult::Finalized(done) = &report.result {
            finalized += 1;
            created += done.rewards.iter().map(|r| r.amount).sum::<u128>();
        }
        if !emit(&log.slot(&report)) {
            return Ok(ExitCode::SUCCESS);
        }
        if options.slots == 0 || played < options.slots {
            sleep(options.pace);
        }
    }

    let bonded = net.chain().seats.bonded();
    let rows: Vec<Row> = accounts
        .iter()
        .map(|(name, address)| {
            let utility = net
                .chain()
                .utility()
                .get(address)
                .cloned()
                .unwrap_or_default();
            Row {
                name: name.clone(),
                votes: utility.votes,
                proposals: utility.proposals,
                missed: utility.missed_votes + utility.missed_turns,
                points: utility.points,
                earned: utility.earned,
                tokens: net.token_balance(*address),
                fees: utility.earned_fees,
            }
        })
        .collect();
    emit(&log.summary(played, finalized, created, bonded, &rows));
    Ok(ExitCode::SUCCESS)
}

/// Prints a block of text. `false` means stdout is gone (a closed pipe).
pub(crate) fn emit(text: &str) -> bool {
    let mut out = std::io::stdout().lock();
    writeln!(out, "{text}").and_then(|()| out.flush()).is_ok()
}

/// `None` means "show the usage text".
fn parse(args: &[String]) -> Result<Option<Options>> {
    let mut options = Options {
        slots: DEFAULT_SLOTS,
        validators: DEFAULT_VALIDATORS,
        pace: Duration::from_millis(DEFAULT_PACE_MS),
        key_height: 5,
        unbond_moons: UNBOND_MOONS,
        wasm: None,
        network: Network::Testnet,
        steady: false,
        quiet: false,
        serve: false,
        port: node::DEFAULT_PORT,
        slots_given: false,
    };

    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = |what: &str| -> Result<String> {
            Ok(args
                .next()
                .ok_or_else(|| format!("{arg} needs a number ({what})"))?
                .clone())
        };
        match arg.as_str() {
            "--slots" => {
                options.slots = value("slots to play")?.parse()?;
                options.slots_given = true;
            }
            "--serve" => options.serve = true,
            "--port" => options.port = value("0 picks a free port")?.parse()?,
            "--validators" => options.validators = value("4 to 10")?.parse()?,
            "--pace" => options.pace = Duration::from_millis(value("milliseconds")?.parse()?),
            "--key-height" => options.key_height = value("5 to 10")?.parse()?,
            "--unbond-moons" => options.unbond_moons = value("moons, 0 for instant")?.parse()?,
            "--wasm" => {
                let file = args.next().ok_or("--wasm needs a file")?;
                options.wasm = Some(PathBuf::from(file));
            }
            "--network" => {
                let name = args.next().ok_or("--network needs testnet or mainnet")?;
                options.network = Network::parse(name)
                    .ok_or_else(|| format!("--network must be testnet or mainnet, not `{name}`"))?;
            }
            "--steady" => options.steady = true,
            "--quiet" => options.quiet = true,
            "--help" | "-h" => return Ok(None),
            other => return Err(format!("gather: unknown option `{other}`\n\n{USAGE}").into()),
        }
    }

    if !(MIN_VALIDATORS..=MAX_VALIDATORS).contains(&options.validators) {
        return Err(
            format!("--validators must be between {MIN_VALIDATORS} and {MAX_VALIDATORS}").into(),
        );
    }
    if !(MIN_KEY_HEIGHT..=MAX_KEY_HEIGHT).contains(&options.key_height) {
        return Err(
            format!("--key-height must be between {MIN_KEY_HEIGHT} and {MAX_KEY_HEIGHT}").into(),
        );
    }
    Ok(Some(options))
}
