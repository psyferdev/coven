//! Setting up validators and checking a genesis file, the way an operator
//! would before launching a chain.

use std::path::PathBuf;
use std::process::{Command, Output};

fn home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("coven-validator-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn coven(home: &PathBuf, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_coven"))
        .env("COVEN_HOME", home)
        .args(args)
        .output()
        .expect("coven runs")
}

fn out(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn err(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Makes a validator in its own home. Returns `(address, announcement hex)`.
fn make(tag: &str) -> (String, String) {
    let home = home(tag);
    let made = coven(&home, &["validator", "new", "--height", "5"]);
    assert!(made.status.success(), "{}", err(&made));
    let text = out(&made);
    let field = |name: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(name))
            .unwrap_or_else(|| panic!("no `{name}` line in:\n{text}"))
            .trim()
            .to_string()
    };
    let result = (field("address:"), field("announcement:"));
    let _ = std::fs::remove_dir_all(&home);
    result
}

#[test]
fn a_validator_is_made_and_never_overwritten() {
    let home = home("new");
    let made = coven(&home, &["validator", "new", "--height", "5"]);
    assert!(made.status.success(), "{}", err(&made));
    let text = out(&made);
    assert!(text.contains("32 slots, from slot 0"), "{text}");
    assert!(text.contains("Genesis line: founder "), "{text}");
    // The identity seed is a private file.
    let seed = home.join("validator/identity.seed");
    assert_eq!(std::fs::metadata(&seed).unwrap().len(), 32);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&seed).unwrap().permissions().mode() & 0o077,
            0
        );
    }

    // Asking again refuses and leaves the keys alone.
    let before = std::fs::read(&seed).unwrap();
    let again = coven(&home, &["validator", "new"]);
    assert!(!again.status.success());
    assert!(
        err(&again).contains("already has a validator"),
        "{}",
        err(&again)
    );
    assert_eq!(std::fs::read(&seed).unwrap(), before);

    // `show` gives the same address and a fresh announcement for the same vote key.
    let shown = out(&coven(&home, &["validator", "show"]));
    let address = text
        .lines()
        .find_map(|l| l.strip_prefix("address:"))
        .unwrap()
        .trim();
    assert!(shown.contains(address), "{shown}");
    assert!(shown.contains("announcement: "), "{shown}");
    assert!(!coven(&home, &["validator", "new", "--height", "99"])
        .status
        .success());
    let _ = std::fs::remove_dir_all(&home);
}

fn genesis_file(name: &str, founders: &[(String, String)], total_sabbat: &str) -> PathBuf {
    let mut text = String::from("# a mainnet genesis for the test\nnetwork mainnet\n");
    for (_, announcement) in founders {
        text.push_str(&format!("founder {announcement}\n"));
    }
    let who = |i: usize| founders[i % founders.len()].0.clone();
    text.push_str(&format!("sabbat {} 45000000 community\n", who(0)));
    text.push_str(&format!("sabbat {} 25000000 treasury\n", who(1)));
    text.push_str(&format!("sabbat {} 15000000 ecosystem\n", who(2)));
    text.push_str(&format!("sabbat {} {total_sabbat} founders\n", who(3)));
    let path = std::env::temp_dir().join(format!("coven-{name}-{}.genesis", std::process::id()));
    std::fs::write(&path, text).unwrap();
    path
}

#[test]
fn a_mainnet_genesis_is_checked_for_the_exact_supply() {
    let founders: Vec<_> = (0..4).map(|i| make(&format!("founder{i}"))).collect();
    let any = home("genesis");

    // 45 + 25 + 15 + 15 = 100 million, exactly.
    let good = genesis_file("good", &founders, "15000000");
    let checked = coven(&any, &["genesis", "check", good.to_str().unwrap()]);
    assert!(checked.status.success(), "{}", err(&checked));
    let text = out(&checked);
    assert!(text.contains("genesis: mainnet"), "{text}");
    assert!(text.contains("founders: 4"), "{text}");
    assert!(text.contains("SBBT allocated: 100,000,000"), "{text}");
    assert!(text.contains("ok: this genesis is valid"), "{text}");
    for (address, _) in &founders {
        assert!(text.contains(address), "{text}");
    }
    // The id is stable for the same file.
    let again = out(&coven(&any, &["genesis", "check", good.to_str().unwrap()]));
    let id = |t: &str| t.lines().find(|l| l.starts_with("id:")).map(str::to_string);
    assert_eq!(id(&text), id(&again));

    // One coin too many (or too few) is refused, saying why.
    for bad in ["15000001", "14999999"] {
        let path = genesis_file("bad", &founders, bad);
        let checked = coven(&any, &["genesis", "check", path.to_str().unwrap()]);
        assert!(!checked.status.success(), "{bad} should fail");
        assert!(err(&checked).contains("exactly"), "{}", err(&checked));
    }

    // Too few founders is refused.
    let few = genesis_file("few", &founders[..3], "15000000");
    let checked = coven(&any, &["genesis", "check", few.to_str().unwrap()]);
    assert!(!checked.status.success());
    assert!(err(&checked).contains("founders"), "{}", err(&checked));

    // Nonsense and missing files are explained.
    let junk = std::env::temp_dir().join(format!("coven-junk-{}.genesis", std::process::id()));
    std::fs::write(&junk, "network mainnet\nfounder nothex\n").unwrap();
    assert!(!coven(&any, &["genesis", "check", junk.to_str().unwrap()])
        .status
        .success());
    assert!(err(&coven(&any, &["genesis", "check", "/no/such/file"])).contains("cannot read"));
    assert!(!coven(&any, &["genesis"]).status.success());
}
