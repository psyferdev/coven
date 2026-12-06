//! `coven gather --serve`, end to end: start the real binary, talk to it over
//! TCP like a browser would, and check what comes back. If one of these
//! fails, run `coven gather --serve` and open the printed address.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

/// A running node. Dropping it stops the process.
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

fn start(extra: &[&str]) -> Node {
    let mut child = Command::new(env!("CARGO_BIN_EXE_coven"))
        .args([
            "gather", "--serve", "--port", "0", "--steady", "--pace", "40",
        ])
        .args(extra)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("coven starts");
    let mut lines = BufReader::new(child.stdout.take().expect("stdout is piped")).lines();
    let port = loop {
        let line = lines
            .next()
            .expect("the node printed its address")
            .expect("readable line");
        if let Some(rest) = line.strip_prefix("coven gather: open http://127.0.0.1:") {
            break rest.trim().parse().expect("a port number");
        }
    };
    // Keep reading so the node never blocks on a full pipe.
    std::thread::spawn(move || for _ in lines {});
    Node { child, port }
}

/// One request, one response: `(status, body)`.
fn call(node: &Node, method: &str, target: &str, headers: &[(&str, &str)]) -> (u16, String) {
    let mut stream = TcpStream::connect(("127.0.0.1", node.port)).expect("connects");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("timeout");
    let mut request = format!("{method} {target} HTTP/1.1\r\n");
    if !headers.iter().any(|(name, _)| *name == "Host") {
        request.push_str(&format!("Host: 127.0.0.1:{}\r\n", node.port));
    }
    for (name, value) in headers {
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    request.push_str("\r\n");
    stream.write_all(request.as_bytes()).expect("writes");
    let mut text = String::new();
    stream.read_to_string(&mut text).expect("reads");
    let status = text
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .expect("a status code");
    let body = text
        .split_once("\r\n\r\n")
        .map_or("", |(_, b)| b)
        .to_string();
    (status, body)
}

fn get(node: &Node, target: &str) -> (u16, String) {
    call(node, "GET", target, &[])
}

fn post(node: &Node, target: &str) -> (u16, String) {
    call(node, "POST", target, &[])
}

/// Waits until `check` is true of the state, or fails after a few seconds.
fn wait_for(node: &Node, what: &str, check: impl Fn(&str) -> bool) -> String {
    for _ in 0..200 {
        let (_, state) = get(node, "/api/state");
        if check(&state) {
            return state;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("gave up waiting for {what}");
}

#[test]
fn the_page_and_the_state_are_served() {
    let node = start(&[]);
    let (status, page) = get(&node, "/");
    assert_eq!(status, 200);
    assert!(page.contains("<html"), "{page}");
    let (status, state) = get(&node, "/api/state");
    assert_eq!(status, 200);
    for needle in [
        "\"validators\":[",
        "\"alice\"",
        "\"moon\":{",
        "\"symbol\":\"ESBT\"",
        "\"symbol\":\"MTK\"",
        "\"symbol\":\"SBBT\"",
        "\"network\":\"testnet\"",
        "\"upcoming\":[",
    ] {
        assert!(state.contains(needle), "missing {needle}");
    }
}

#[test]
fn the_chain_keeps_playing_slots() {
    let node = start(&[]);
    wait_for(&node, "ten slots", |s| {
        s.contains("\"played\":1") && !s.contains("\"played\":1,")
    });
    let state = wait_for(&node, "finalized slots", |s| {
        s.contains("\"result\":\"final\"")
    });
    assert!(state.contains("\"issued\":\""), "{state}");
}

/// The value of `key` in the first object that follows `"name":"<name>"`.
fn field(state: &str, name: &str, key: &str) -> String {
    let at = state
        .find(&format!("\"name\":\"{name}\""))
        .unwrap_or_else(|| panic!("no account {name}"));
    let rest = &state[at..];
    let needle = format!("\"{key}\":\"");
    let from = rest.find(&needle).unwrap_or_else(|| panic!("no {key}")) + needle.len();
    rest[from..].split('"').next().unwrap_or("").to_string()
}

#[test]
fn a_wallet_can_be_made_funded_and_can_send() {
    let node = start(&[]);
    let (status, body) = post(&node, "/api/wallet?name=Mina");
    assert_eq!(status, 200, "{body}");
    // The testnet faucet has its own stock: it pays at once, no rewards needed.
    let (status, body) = post(&node, "/api/faucet?to=mina");
    assert_eq!(status, 200, "{body}");
    let state = wait_for(&node, "the faucet payment", |s| {
        s.contains("\"name\":\"mina\",\"kind\":\"wallet\"")
            && field(s, "mina", "tokens") == "100000000000"
    });
    assert_eq!(field(&state, "mina", "coins"), "250");
    assert_eq!(field(&state, "mina", "sabbat"), "100000000");

    // Tapping again straight away is refused and says when it will work.
    let (status, body) = post(&node, "/api/faucet?to=mina");
    assert_eq!(status, 400, "{body}");
    assert!(body.contains("can again at slot"), "{body}");

    let (status, body) = post(&node, "/api/send?from=mina&to=bob&amount=30");
    assert_eq!(status, 200, "{body}");
    let (status, body) = post(
        &node,
        "/api/token?from=mina&method=transfer&to=carol&amount=1.5",
    );
    assert_eq!(status, 200, "{body}");
    // Sabbat moves too, with up to six decimals.
    let (status, body) = post(&node, "/api/send?from=mina&to=bob&amount=0.25&coin=sabbat");
    assert_eq!(status, 200, "{body}");
    let state = wait_for(&node, "the transfers", |s| {
        field(s, "mina", "coins") == "220" && field(s, "mina", "tokens") == "98500000000"
    });
    // Each transaction paid a fee in Sabbat: 100 - 0.25 sent - fees.
    let sabbat: u128 = field(&state, "mina", "sabbat").parse().expect("a number");
    assert!(sabbat < 99_750_000, "no fees were charged: {sabbat}");
    assert!(sabbat > 99_000_000, "fees were far too large: {sabbat}");

    let (status, body) = get(&node, "/api/query?method=balance_of&who=mina");
    assert_eq!(status, 200);
    assert!(body.contains("\"value\":\"98500000000\""), "{body}");
}

#[test]
fn a_wallet_with_no_sabbat_cannot_send() {
    let node = start(&[]);
    post(&node, "/api/wallet?name=mina");
    let (status, body) = post(&node, "/api/send?from=mina&to=bob&amount=1");
    assert_eq!(status, 400, "{body}");
    assert!(body.contains("fee"), "{body}");
}

#[test]
fn the_mainnet_rehearsal_has_the_full_supply_and_no_faucet() {
    let node = start(&["--network", "mainnet"]);
    let (_, state) = get(&node, "/api/state");
    assert!(state.contains("\"network\":\"mainnet\""), "{state}");
    // Exactly 100,000,000 Sabbat (six decimals) exist.
    assert!(
        state.contains("\"sabbat_issued\":\"100000000000000\""),
        "{state}"
    );
    post(&node, "/api/wallet?name=mina");
    let (status, body) = post(&node, "/api/faucet?to=mina");
    assert_eq!(status, 400, "{body}");
    assert!(body.contains("no faucet"), "{body}");
    // The allocation wallets belong to the chain: nobody sends from them by hand.
    let (status, body) = post(&node, "/api/send?from=treasury&to=bob&amount=1&coin=sabbat");
    assert_eq!(status, 400, "{body}");
}

#[test]
fn mistakes_are_explained_not_crashed_on() {
    let node = start(&[]);
    for (target, fragment) in [
        ("/api/send?from=nobody&to=bob&amount=1", "not an account"),
        ("/api/send?from=alice&to=bob&amount=1.5", "whole number"),
        ("/api/send?from=alice&to=bob", "missing `amount`"),
        ("/api/send?from=alice&to=0x12&amount=1", "40 hex digits"),
        ("/api/token?from=alice&method=melt", "no `melt` call"),
        ("/api/wallet?name=has%20space", "not usable"),
        ("/api/rotate?validator=nobody", "validator"),
    ] {
        let (status, body) = post(&node, target);
        assert_eq!(status, 400, "{target}: {body}");
        assert!(body.contains(fragment), "{target}: {body}");
    }
    assert_eq!(post(&node, "/api/nothing").0, 404);
    assert_eq!(get(&node, "/nothing").0, 404);
}

#[test]
fn a_vote_key_can_be_rotated_on_demand() {
    let node = start(&[]);
    wait_for(&node, "a slot", |s| s.contains("\"result\":\"final\""));
    let (status, body) = post(&node, "/api/rotate?validator=alice");
    assert_eq!(status, 200, "{body}");
    let (status, body) = post(&node, "/api/rotate?validator=alice");
    assert_eq!(status, 400, "a second rotation should be refused: {body}");
    wait_for(&node, "the announcement", |s| {
        s.contains("announced a new vote key")
    });
}

#[test]
fn pausing_stops_the_clock_and_stepping_moves_it() {
    let node = start(&[]);
    assert_eq!(post(&node, "/api/control?action=pause").0, 200);
    let first = wait_for(&node, "pause", |s| s.contains("\"paused\":true"));
    std::thread::sleep(Duration::from_millis(300));
    let (_, later) = get(&node, "/api/state");
    let slot = |s: &str| {
        let rest = s.split("\"slot\":").nth(1).expect("a slot");
        rest.split(',').next().unwrap_or("").to_string()
    };
    assert_eq!(slot(&first), slot(&later), "the chain moved while paused");
    assert_eq!(post(&node, "/api/control?action=step").0, 200);
    let (_, after) = get(&node, "/api/state");
    assert_ne!(slot(&later), slot(&after), "stepping should play a slot");
}

#[test]
fn other_sites_and_other_hosts_are_refused() {
    let node = start(&[]);
    let (status, _) = call(&node, "GET", "/api/state", &[("Host", "evil.example")]);
    assert_eq!(status, 403);
    let (status, _) = call(
        &node,
        "POST",
        "/api/control?action=pause",
        &[("Origin", "http://evil.example")],
    );
    assert_eq!(status, 403);
    // The same call from the node's own page is fine.
    let own = format!("http://127.0.0.1:{}", node.port);
    let (status, _) = call(
        &node,
        "POST",
        "/api/control?action=resume",
        &[("Origin", own.as_str())],
    );
    assert_eq!(status, 200);
}

#[test]
fn the_event_stream_pings_when_slots_play() {
    let node = start(&[]);
    let mut stream = TcpStream::connect(("127.0.0.1", node.port)).expect("connects");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("timeout");
    write!(
        stream,
        "GET /api/events HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n\r\n",
        node.port
    )
    .expect("writes");
    let mut reader = BufReader::new(stream);
    let mut ticks = 0;
    let mut line = String::new();
    while ticks < 3 {
        line.clear();
        assert!(
            reader.read_line(&mut line).expect("reads") > 0,
            "stream ended"
        );
        if line.starts_with("event: tick") {
            ticks += 1;
        }
    }
}

#[test]
fn a_wallet_can_take_a_seat_and_give_it_up() {
    // The real unbonding is 3 days; `--unbond-moons 0` lets the test see it end.
    let node = start(&["--unbond-moons", "0"]);
    post(&node, "/api/wallet?name=mina");

    // A seat costs 200 ESBT (`SEAT_BOND`) and one faucet tap gives 250.
    let (status, body) = post(&node, "/api/faucet?to=mina");
    assert_eq!(status, 200, "{body}");
    wait_for(&node, "the faucet payment", |s| {
        field(s, "mina", "coins") == "250"
            && field(s, "mina", "tokens") == "100000000000"
            && field(s, "mina", "sabbat") == "100000000"
    });

    let (status, body) = post(&node, "/api/join?name=mina");
    assert_eq!(status, 200, "{body}");
    // Once the chain accepts it, the wallet is a validator holding the bond.
    let state = wait_for(&node, "the seat", |s| {
        s.contains("\"name\":\"mina\",\"kind\":\"validator\"")
    });
    assert!(state.contains("\"status\":\"seated\""), "{state}");
    assert!(state.contains("\"seats\":{\"bond\":\"200\""), "{state}");

    // Asking again, or asking for a seat nobody can hold, is explained.
    for (target, fragment) in [
        ("/api/join?name=mina", "already holds a seat"),
        ("/api/join?name=nobody", "account name"),
        ("/api/leave?name=nobody", "account name"),
    ] {
        let (status, body) = post(&node, target);
        assert_eq!(status, 400, "{target}: {body}");
        assert!(body.contains(fragment), "{target}: {body}");
    }

    let (status, body) = post(&node, "/api/leave?name=mina");
    assert_eq!(status, 200, "{body}");
    // At the next new moon the seat closes and the bond is back in the balance.
    // (The `leaving` state in between can be over in a blink, so it is not
    // waited for: the slot history keeps the leave and the release.)
    let state = wait_for(&node, "the seat to close", |s| {
        s.contains("\"status\":\"left\"")
    });
    assert!(
        state.contains("will leave the circle at the new moon"),
        "{state}"
    );
    assert!(
        state.contains("\"released\":[{\"who\":\"mina\",\"amount\":\"200\"}]"),
        "{state}"
    );
}

#[test]
fn the_token_can_run_as_wasm() {
    // Needs the compiled guest (see `guests/managed-token`). Without it this
    // SKIPS loudly; COVEN_REQUIRE_WASM=1 makes that a failure.
    let default = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(
        "../../guests/managed-token/target/wasm32-unknown-unknown/release/managed_token_guest.wasm",
    );
    let path = std::env::var("COVEN_GUEST_WASM")
        .map(std::path::PathBuf::from)
        .unwrap_or(default);
    if !path.exists() {
        let required = std::env::var("COVEN_REQUIRE_WASM").is_ok_and(|v| v == "1");
        assert!(
            !required,
            "COVEN_REQUIRE_WASM=1 but {} is missing",
            path.display()
        );
        let _ = writeln!(
            std::io::stderr(),
            "\n*** WASM SERVE TEST SKIPPED: no compiled guest at {} ***\n",
            path.display()
        );
        return;
    }
    let node = start(&["--wasm", path.to_str().expect("a utf-8 path")]);

    // The spell list says it runs as Wasm, and its calls really go through.
    let state = wait_for(&node, "the first token transfer", |s| s.contains("MTK to"));
    assert!(state.contains(r#""runs":"wasm""#), "{state}");
    assert!(!state.contains(r#""runs":"native""#), "{state}");
}

#[test]
fn a_missing_wasm_file_is_explained() {
    let output = Command::new(env!("CARGO_BIN_EXE_coven"))
        .args([
            "gather",
            "--slots",
            "1",
            "--wasm",
            "/nonexistent/spell.wasm",
        ])
        .output()
        .expect("coven runs");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("--wasm /nonexistent/spell.wasm"),
        "{stderr}"
    );
}
