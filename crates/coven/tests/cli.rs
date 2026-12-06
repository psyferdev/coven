//! Runs the real `coven` binary against a throwaway key folder.

use pq_votes::{PublicKey, Signature};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

/// Small keys: 16 slots, so the tests stay fast.
const HEIGHT: &str = "4";

/// A private `COVEN_HOME` that is removed when the test ends.
struct Sandbox(PathBuf);

impl Sandbox {
    fn new(name: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        Self(std::env::temp_dir().join(format!("coven-{name}-{}-{nanos}", std::process::id())))
    }

    fn coven(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_coven"))
            .args(args)
            .env("COVEN_HOME", &self.0)
            .output()
            .expect("run coven")
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Finds the line starting with `label` (like `sig:`) and returns its value.
fn field(text: &str, label: &str) -> String {
    text.lines()
        .find_map(|line| line.strip_prefix(label))
        .unwrap_or_else(|| panic!("no `{label}` line in:\n{text}"))
        .trim()
        .to_string()
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).expect("hex"))
        .collect()
}

/// Reads the `key:` and `sig:` lines of `coven seal` back into real objects.
fn parse_seal(text: &str) -> (PublicKey, Signature) {
    let public = PublicKey::from_bytes(&unhex(&field(text, "key:"))).expect("public key");
    // 2^height slots, so the height is the number of trailing zero bits.
    let height = u8::try_from(public.capacity().trailing_zeros()).expect("height");
    let signature = Signature::from_bytes(&unhex(&field(text, "sig:")), height).expect("signature");
    (public, signature)
}

#[test]
fn help_lists_every_command() {
    let sandbox = Sandbox::new("help");
    let output = sandbox.coven(&[]);
    assert!(output.status.success());
    for command in [
        "coven test",
        "coven scry",
        "coven seal",
        "coven burn",
        "coven gather",
    ] {
        assert!(stdout(&output).contains(command), "missing {command}");
    }
}

#[test]
fn unknown_command_fails_and_shows_usage() {
    let sandbox = Sandbox::new("unknown");
    let output = sandbox.coven(&["conjure"]);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("unknown command `conjure`"));
}

#[test]
fn seal_without_a_key_says_how_to_make_one() {
    let sandbox = Sandbox::new("nokey");
    let output = sandbox.coven(&["seal", "hello"]);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("coven burn"));
}

#[test]
fn burn_then_seal_gives_a_signature_that_verifies() {
    let sandbox = Sandbox::new("seal");
    assert!(sandbox
        .coven(&["burn", "--height", HEIGHT])
        .status
        .success());

    let first = sandbox.coven(&["seal", "hello"]);
    assert!(first.status.success(), "{}", stderr(&first));
    let text = stdout(&first);
    assert!(text.starts_with("slot: 0 (15 left)"));

    let (public, signature) = parse_seal(&text);
    assert!(public.verify(0, b"hello", &signature).is_ok());
    assert!(public.verify(0, b"HELLO", &signature).is_err());

    // The next seal moves on to slot 1.
    let second = sandbox.coven(&["seal", "again"]);
    assert!(stdout(&second).starts_with("slot: 1 (14 left)"));
}

#[test]
fn a_burned_slot_cannot_be_sealed_twice() {
    let sandbox = Sandbox::new("reuse");
    sandbox.coven(&["burn", "--height", HEIGHT]);
    assert!(sandbox
        .coven(&["seal", "one", "--slot", "3"])
        .status
        .success());

    let replay = sandbox.coven(&["seal", "two", "--slot", "3"]);
    assert!(!replay.status.success());
    assert!(stderr(&replay).contains("slot"));
}

#[test]
fn hex_messages_are_signed_as_bytes() {
    let sandbox = Sandbox::new("hex");
    sandbox.coven(&["burn", "--height", HEIGHT]);

    let output = sandbox.coven(&["seal", "00ff10", "--hex"]);
    let text = stdout(&output);
    let (public, signature) = parse_seal(&text);
    assert!(public.verify(0, &[0x00, 0xff, 0x10], &signature).is_ok());
}

#[test]
fn burn_retires_the_old_key_and_starts_a_fresh_one() {
    let sandbox = Sandbox::new("rotate");
    let first = sandbox.coven(&["burn", "--height", HEIGHT]);
    let first_key = field(&stdout(&first), "key:");
    sandbox.coven(&["seal", "uses slot 0"]);

    let second = sandbox.coven(&["burn", "--height", HEIGHT]);
    assert!(second.status.success(), "{}", stderr(&second));
    let second_key = field(&stdout(&second), "key:");
    assert_ne!(first_key, second_key);

    // The old key is archived with its public half only.
    let retired: Vec<_> = std::fs::read_dir(sandbox.path().join("retired"))
        .expect("retired folder")
        .map(|entry| entry.expect("entry").path())
        .collect();
    assert_eq!(retired.len(), 1);
    assert!(retired[0].join("public.bin").exists());
    assert!(
        !retired[0].join("secret.bin").exists(),
        "secret must be gone"
    );

    // The new key starts over at slot 0.
    let sealed = sandbox.coven(&["seal", "fresh"]);
    assert!(stdout(&sealed).starts_with("slot: 0 (15 left)"));
    assert_eq!(field(&stdout(&sealed), "key:"), second_key);
}

#[test]
fn invalid_heights_are_rejected() {
    let sandbox = Sandbox::new("height");
    for bad in ["0", "21", "many"] {
        let output = sandbox.coven(&["burn", "--height", bad]);
        assert!(!output.status.success(), "height {bad} was accepted");
    }
}
