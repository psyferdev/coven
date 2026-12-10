//! `coven spell` against a real node: read a spell's ABI, deploy it with its
//! setup call, call it (with coins), read it, and find its logs, every
//! argument encoded from the ABI manifest inside the Wasm.
//!
//! The spell is written by hand in WAT (this machine may have no Rust Wasm
//! target), with the same manifest `#[spell]` would write.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::Duration;

struct Node {
    child: Child,
    port: u16,
}

impl Drop for Node {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn start() -> Node {
    let mut child = Command::new(env!("CARGO_BIN_EXE_coven"))
        .args([
            "gather", "--serve", "--port", "0", "--steady", "--pace", "60",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("coven starts");
    let mut lines = BufReader::new(child.stdout.take().expect("piped")).lines();
    let port = loop {
        let line = lines.next().expect("an address").expect("a line");
        if let Some(rest) = line.strip_prefix("coven gather: open http://127.0.0.1:") {
            break rest.trim().parse().expect("a port");
        }
    };
    std::thread::spawn(move || for _ in lines {});
    Node { child, port }
}

fn home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("coven-spell-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn coven(home: &Path, node: &Node, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_coven"))
        .env("COVEN_HOME", home)
        .args(args)
        .args(["--node", &format!("http://127.0.0.1:{}", node.port)])
        .output()
        .expect("coven runs")
}

fn ok(output: Output) -> String {
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(output.status.success(), "failed:\n{stdout}\n{stderr}");
    stdout
}

/// A counter with a setup call (0), `add(u64 n)` (1, emits Added), a view
/// `total() -> u64` (2) and a payable `tip()` (3).
fn counter_wasm() -> Vec<u8> {
    let topic = "11".repeat(32);
    let abi = format!(
        r#"{{"coven_abi":1,"name":"Counter","methods":[{{"id":0,"name":"setup","kind":"init","payable":false,"args":[],"returns":[]}},{{"id":1,"name":"add","kind":"call","payable":false,"args":[{{"name":"n","type":"u64"}}],"returns":[]}},{{"id":2,"name":"total","kind":"view","payable":false,"args":[],"returns":["u64"]}},{{"id":3,"name":"tip","kind":"call","payable":true,"args":[],"returns":[]}}],"events":[{{"name":"Added","signature":"Added(u64)","topic":"{topic}","fields":[{{"name":"n","type":"u64"}}]}}]}}"#
    )
    .replace('"', "\\\"");
    let wat = format!(
        r#"(module
  (@custom "coven-abi" "{abi}")
  (import "coven" "input_len" (func $input_len (result i32)))
  (import "coven" "input_read" (func $input_read (param i32)))
  (import "coven" "output_write" (func $output_write (param i32 i32)))
  (import "coven" "storage_get" (func $get (param i32 i32 i32 i32) (result i32)))
  (import "coven" "storage_set" (func $set (param i32 i32 i32 i32)))
  (import "coven" "emit" (func $emit (param i32 i32)))
  (import "coven" "value_count" (func $value_count (result i32)))
  (memory (export "memory") 1)
  (data (i32.const 100) "t")
  ;; Event::Log: tag 11, one topic (u32 length 32, 32 bytes of 0x11), data (u32 length 8, then 8 bytes at 242)
  (data (i32.const 200) "\0b\01\00\00\00\20{topic_bytes}\00\00\00\08")
  (func $swap (param $x i64) (result i64)
    (local $r i64) (local $i i32)
    (loop $l
      (local.set $r (i64.or (i64.shl (local.get $r) (i64.const 8)) (i64.and (local.get $x) (i64.const 255))))
      (local.set $x (i64.shr_u (local.get $x) (i64.const 8)))
      (local.set $i (i32.add (local.get $i) (i32.const 1)))
      (br_if $l (i32.lt_u (local.get $i) (i32.const 8))))
    (local.get $r))
  (func $total (result i64)
    (if (i32.eq (call $get (i32.const 100) (i32.const 1) (i32.const 300) (i32.const 8)) (i32.const -1))
      (then (return (i64.const 0))))
    (call $swap (i64.load (i32.const 300))))
  (func (export "call") (result i32)
    (local $cmd i32) (local $n i64) (local $t i64)
    (call $input_read (i32.const 0))
    (local.set $cmd (i32.load8_u (i32.const 0)))
    (if (i32.eqz (call $input_len)) (then (return (i32.const 13))))
    (if (i32.eq (local.get $cmd) (i32.const 0)) (then (return (i32.const 0))))
    (if (i32.eq (local.get $cmd) (i32.const 1))
      (then
        (if (call $value_count) (then (return (i32.const 31))))
        (local.set $n (call $swap (i64.load (i32.const 1))))
        (local.set $t (i64.add (call $total) (local.get $n)))
        (i64.store (i32.const 300) (call $swap (local.get $t)))
        (call $set (i32.const 100) (i32.const 1) (i32.const 300) (i32.const 8))
        (i64.store (i32.const 242) (call $swap (local.get $n)))
        (call $emit (i32.const 200) (i32.const 50))
        (return (i32.const 0))))
    (if (i32.eq (local.get $cmd) (i32.const 2))
      (then
        (i64.store (i32.const 400) (call $swap (call $total)))
        (call $output_write (i32.const 400) (i32.const 8))
        (return (i32.const 0))))
    (if (i32.eq (local.get $cmd) (i32.const 3)) (then (return (i32.const 0))))
    (i32.const 13))
)"#,
        topic_bytes = "\\11".repeat(32)
    );
    wat::parse_str(&wat).expect("valid WAT")
}

#[test]
fn a_spell_is_deployed_called_read_and_logged_from_the_terminal() {
    let node = start();
    let home = home("flow");
    ok(coven(&home, &node, &["wallet", "new", "--name", "mina"]));
    ok(coven(&home, &node, &["wallet", "faucet", "--name", "mina"]));
    for _ in 0..200 {
        let balance = ok(coven(
            &home,
            &node,
            &["wallet", "balance", "--name", "mina"],
        ));
        if balance.contains("100 SBBT") || balance.contains("100.") {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }

    let file = home.join("counter.wasm");
    std::fs::write(&file, counter_wasm()).unwrap();
    let file = file.to_str().unwrap();

    // The manifest, as the CLI reads it.
    let abi = ok(coven(&home, &node, &["spell", "abi", file]));
    for part in [
        "spell Counter",
        "add(n: u64)  [call]",
        "total() -> u64  [view]",
        "tip()  [call, payable]",
        "event Added(u64)",
    ] {
        assert!(abi.contains(part), "missing `{part}` in:\n{abi}");
    }

    // Deploy (its setup call is method 0, encoded from the manifest).
    let deployed = ok(coven(
        &home,
        &node,
        &["spell", "deploy", file, "--name", "mina"],
    ));
    assert!(deployed.contains("landed in slot"), "{deployed}");
    let address = deployed
        .split_whitespace()
        .find(|w| w.starts_with("0x") && w.len() == 42)
        .expect("the address")
        .to_string();

    // Call it, twice; read the total.
    for n in ["5", "37"] {
        let called = ok(coven(
            &home,
            &node,
            &["spell", "call", &address, "add", n, "--name", "mina"],
        ));
        assert!(
            called.contains("called Counter.add") && called.contains("landed"),
            "{called}"
        );
    }
    let total = ok(coven(
        &home,
        &node,
        &["spell", "read", &address, "total", "--name", "mina"],
    ));
    assert_eq!(total.trim(), "42");

    // Coins: tip 0.5 SBBT; the spell holds them.
    ok(coven(
        &home,
        &node,
        &[
            "spell", "call", &address, "tip", "--pay", "0.5", "--name", "mina",
        ],
    ));
    let info = ok(coven(&home, &node, &["spell", "info", &address]));
    assert!(info.contains("holds 0.5 SBBT"), "{info}");
    assert!(info.contains("wasm"), "{info}");

    // Coins sent to a method that does not take them: refused at the quote.
    let refused = coven(
        &home,
        &node,
        &[
            "spell", "call", &address, "add", "1", "--pay", "1", "--name", "mina",
        ],
    );
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("not payable"));

    // Logs, decoded with the manifest.
    let logs = ok(coven(&home, &node, &["spell", "logs", &address, "Added"]));
    assert!(
        logs.contains("Added n=37") && logs.contains("Added n=5"),
        "{logs}"
    );

    // Wrong arguments are explained, not sent.
    let wrong = coven(
        &home,
        &node,
        &["spell", "call", &address, "add", "--name", "mina"],
    );
    assert!(String::from_utf8_lossy(&wrong.stderr).contains("add takes 1 argument(s): n: u64"));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn new_makes_a_spell_crate_to_start_from() {
    let dir = home("new").join("moon-market");
    let output = Command::new(env!("CARGO_BIN_EXE_coven"))
        .args([
            "spell",
            "new",
            "moon-market",
            "--dir",
            dir.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let cargo = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    assert!(cargo.contains("name = \"moon-market\"") && cargo.contains("coven-sdk"));
    let sdk_path = cargo
        .lines()
        .find_map(|l| l.split("path = \"").nth(1)?.split('"').next())
        .unwrap();
    assert!(
        Path::new(sdk_path).join("Cargo.toml").exists(),
        "the SDK path {sdk_path} is real"
    );
    assert!(std::fs::read_to_string(dir.join("src/lib.rs"))
        .unwrap()
        .contains("#[spell("));
    // Never over an existing folder.
    let again = Command::new(env!("CARGO_BIN_EXE_coven"))
        .args([
            "spell",
            "new",
            "moon-market",
            "--dir",
            dir.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!again.status.success());
}
