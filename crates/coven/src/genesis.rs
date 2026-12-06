//! `coven genesis check FILE`: read a genesis file and say whether it is a
//! valid start for a chain, without starting one.
//!
//!     coven genesis check mainnet.genesis
//!
//! File format (one item per line, `#` starts a comment):
//!
//! ```text
//! network mainnet
//! founder <hex announcement from `coven validator new`>
//! sabbat 0x<address> 45000000 community
//! sabbat 0x<address> 25000000 treasury
//! esbat  0x<address> 1000    anything after the amount is a label
//! ```
//!
//! Dev notes:
//! - This runs exactly the checks a node would run to start the chain
//!   (`Chain::from_genesis`), so a file that passes here starts there. On
//!   mainnet that means exactly 100,000,000 Sabbat, 4 to 100 founders, each
//!   founder's announcement correctly signed.
//! - The genesis id printed is what the first block builds on. Everyone who
//!   starts the chain must have the same one: compare it before launch.
//! - A passing file does not mean the numbers are wise. Allocations are
//!   liquid at genesis (vesting is not built), so check the addresses
//!   twice: nothing can be taken back.

use crate::log::{grouped, sabbat};
use crate::{hex, Result};
use coven_chain::{Chain, Coin, Genesis};
use std::fs;
use std::process::ExitCode;

pub const USAGE: &str = "usage: coven genesis check FILE\n";

pub fn run(args: &[String]) -> Result<ExitCode> {
    match args {
        [command, file] if command == "check" => check(file),
        [flag] if flag == "--help" || flag == "-h" => {
            print!("{USAGE}");
            Ok(ExitCode::SUCCESS)
        }
        _ => Err(format!("genesis needs `check FILE`\n\n{USAGE}").into()),
    }
}

fn check(file: &str) -> Result<ExitCode> {
    let text = fs::read_to_string(file).map_err(|e| format!("cannot read {file}: {e}"))?;
    let genesis = Genesis::parse(&text)?;
    let chain = Chain::from_genesis(&genesis)?;

    println!("genesis: {}", genesis.network.name());
    println!("id:      {}", hex::encode(&genesis.id()));
    let founders = genesis.founder_accounts()?;
    println!("founders: {}", founders.len());
    for founder in &founders {
        println!("  {founder}");
    }
    let params = chain.params();
    println!(
        "each founder's seat bond: {} ESBT (made at genesis)",
        grouped(params.seat_bond)
    );
    for coin in [Coin::Sabbat, Coin::Esbat] {
        let total = genesis.allocated(coin);
        if total == 0 {
            continue;
        }
        let shown = match coin {
            Coin::Sabbat => sabbat(total),
            Coin::Esbat => grouped(total),
        };
        println!("{} allocated: {shown}", coin.symbol());
        for a in genesis.allocations.iter().filter(|a| a.coin == coin) {
            let amount = match coin {
                Coin::Sabbat => sabbat(a.amount),
                Coin::Esbat => grouped(a.amount),
            };
            println!("  {amount:>16}  {}  {}", a.who, a.label);
        }
    }
    println!("ok: this genesis is valid");
    Ok(ExitCode::SUCCESS)
}
