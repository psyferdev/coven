//! `coven`: short, memorable names for the long commands.
//!
//! | You type          | It does                                | Under the hood                        |
//! |-------------------|----------------------------------------|---------------------------------------|
//! | `coven test`      | run every test                         | `cargo test --release --workspace`    |
//! | `coven scry`      | run the benchmarks                     | `cargo run --release -p pq-bench`     |
//! | `coven seal MSG`  | sign MSG with your vote key            | `VoteKey::sign` (see `seal.rs`)       |
//! | `coven burn`      | rotate: retire the old vote key, new   | `VoteKey::generate` (see `burn.rs`)   |
//! | `coven gather`    | start a devnet and watch it run        | `coven-chain` devnet (see `gather.rs`)|
//!
//! ## Dev notes
//! - One file per command (`cargo.rs` holds the two that wrap cargo). To add a
//!   command: write `src/yours.rs` with `pub fn run(args) -> Result<ExitCode>`,
//!   add `mod yours;`, add one line to the `match` in `main`, one to `HELP`.
//! - No argument-parsing dependency on purpose: four commands, a handful of
//!   flags. If this grows past that, switch to `clap`.
//! - Where keys live is decided in `home.rs` (`$COVEN_HOME`, default `~/.coven`).

mod burn;
mod cargo;
mod gather;
mod genesis;
mod hex;
mod home;
mod log;
mod node;
mod seal;
mod spell;
mod validator;
mod wallet;

use std::process::ExitCode;

/// Every command returns this; the message is printed as `coven: <message>`.
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const HELP: &str = "\
coven: short names for the long commands

  coven test [FILTER]          run every test (FILTER narrows by test name)
  coven scry [--blake3]        run the benchmarks (--blake3: use BLAKE3 for vote keys)
  coven seal MESSAGE [--hex] [--slot N]
                               sign MESSAGE with your vote key, burning one slot
  coven burn [--height N]      make a new vote key and retire the old one
                               (2^N slots; default 10)
  coven gather [--slots N] [--validators N] [--steady] [--serve]
                               start a devnet and watch it (try: coven gather)
                               more options: coven gather --help
  coven validator new|show     set up a validator: keys, and the announcement a
                               genesis file needs
  coven genesis check FILE     check a genesis file without starting a chain
  coven wallet new|balance|faucet|send
                               a wallet whose key stays on your machine
                               (talks to a running `coven gather --serve`;
                               more: coven wallet --help)
  coven spell new|build|abi|deploy|info|read|call|logs
                               write, deploy and use spells (smart contracts);
                               more: coven spell --help

Keys live in $COVEN_HOME (default ~/.coven).
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((command, rest)) = args.split_first() else {
        print!("{HELP}");
        return ExitCode::SUCCESS;
    };

    let outcome = match command.as_str() {
        "test" => cargo::test(rest),
        "scry" => cargo::scry(rest),
        "seal" => seal::run(rest),
        "burn" => burn::run(rest),
        "gather" => gather::run(rest),
        "wallet" => wallet::run(rest),
        "spell" => spell::run(rest),
        "validator" => validator::run(rest),
        "genesis" => genesis::run(rest),
        "help" | "--help" | "-h" => {
            print!("{HELP}");
            Ok(ExitCode::SUCCESS)
        }
        other => {
            eprintln!("coven: unknown command `{other}`\n\n{HELP}");
            return ExitCode::from(2);
        }
    };

    outcome.unwrap_or_else(|error| {
        eprintln!("coven: {error}");
        ExitCode::FAILURE
    })
}
