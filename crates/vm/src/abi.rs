//! Reading a spell's ABI manifest out of its Wasm bytes.
//!
//! A spell can describe itself: its methods (names, argument and result
//! types, whether they take coins or only read) and its events, as JSON in a
//! Wasm **custom section** named `coven-abi`. The `#[spell]` macro writes it;
//! anyone can, by hand. Explorers, wallets and the CLI read it to build call
//! forms, encode arguments and decode logs.
//!
//! Dev notes:
//! - The manifest is a description, not a rule: the chain never reads it to
//!   decide anything, and a spell without one works the same. The node only
//!   checks it is UTF-8 and at most `MAX_ABI_LEN` bytes, and keeps it with
//!   the code.
//! - Custom sections are skipped by Wasm engines, so the manifest costs
//!   only its bytes (paid for like any deployed byte).
//! - This is a minimal reader of the Wasm section layout (id byte, LEB128
//!   size), not a validator: `Vm::load` validates.

/// The custom section a spell's ABI lives in.
pub const ABI_SECTION: &str = "coven-abi";
/// The largest manifest the node keeps.
pub const MAX_ABI_LEN: usize = 16 * 1024;

/// The bytes of the first custom section called `name`, if any.
pub fn custom_section<'w>(wasm: &'w [u8], name: &str) -> Option<&'w [u8]> {
    let mut at = 8; // magic and version
    if wasm.len() < at || &wasm[..4] != b"\0asm" {
        return None;
    }
    while at < wasm.len() {
        let id = wasm[at];
        at += 1;
        let (size, used) = leb128(&wasm[at..])?;
        at += used;
        let end = at.checked_add(size)?;
        let body = wasm.get(at..end)?;
        if id == 0 {
            let (name_len, used) = leb128(body)?;
            let section_name = body.get(used..used + name_len)?;
            if section_name == name.as_bytes() {
                return body.get(used + name_len..);
            }
        }
        at = end;
    }
    None
}

/// A spell's ABI manifest, if it has a usable one.
pub fn abi_of(wasm: &[u8]) -> Option<String> {
    let bytes = custom_section(wasm, ABI_SECTION)?;
    if bytes.len() > MAX_ABI_LEN {
        return None;
    }
    String::from_utf8(bytes.to_vec()).ok()
}

/// An unsigned LEB128 number (at most 5 bytes, as Wasm sizes are u32), and
/// how many bytes it took.
fn leb128(bytes: &[u8]) -> Option<(usize, usize)> {
    let mut value: u64 = 0;
    for (i, byte) in bytes.iter().take(5).enumerate() {
        value |= u64::from(byte & 0x7f) << (7 * i);
        if byte & 0x80 == 0 {
            return usize::try_from(value).ok().map(|v| (v, i + 1));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_manifest_among_other_sections() {
        let wasm = wat::parse_str(
            r#"(module
                 (@custom "other" "x")
                 (@custom "coven-abi" "{\"name\":\"Vault\"}")
                 (memory (export "memory") 1)
                 (func (export "call") (result i32) i32.const 0))"#,
        )
        .unwrap();
        assert_eq!(abi_of(&wasm).as_deref(), Some(r#"{"name":"Vault"}"#));
        assert_eq!(custom_section(&wasm, "other"), Some(&b"x"[..]));
        assert_eq!(custom_section(&wasm, "missing"), None);
        assert_eq!(abi_of(b"not wasm"), None);
        assert_eq!(
            abi_of(&wasm[..12]),
            None,
            "a cut-off module is not read past its end"
        );
    }
}
