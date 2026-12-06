//! A very small HTTP/1.1 server, built on `std::net` only.
//!
//! Dev notes:
//! - **Why not a framework?** The node needs a handful of routes on
//!   localhost. A framework would be a large dependency to audit for that.
//!   This file is the whole protocol surface: read one request, write one
//!   response, close the connection (`Connection: close`), so there is no
//!   keep-alive or chunking to get wrong. Server-sent events (`events.rs`
//!   style streaming) simply keep the socket open and keep writing.
//! - **Inputs come from the path and query string** (`?from=alice&amount=5`),
//!   for GET and POST alike. The one exception is a POST body, read only when
//!   the client sends a `Content-Length` (never chunked), at most `MAX_BODY`
//!   bytes. It exists for signed transactions, which are too big for a URL
//!   (a Wasm deploy can be hundreds of kilobytes of hex).
//! - **Safe by default for a local tool:** the node binds `127.0.0.1` only,
//!   rejects any `Host` that is not localhost (so a hostile web page cannot
//!   reach it through DNS rebinding), and rejects a cross-site `Origin`
//!   (so another page cannot make your browser send a transaction).
//! - Everything is bounded: header bytes, number of headers, and a read
//!   timeout, so a stuck client cannot hold a thread forever.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

// ── Settings ────────────────────────────────────────────────────────────
/// Longest request line or header line we accept.
const MAX_LINE: usize = 8 * 1024;
/// Most header lines we accept.
const MAX_HEADERS: usize = 64;
/// Largest POST body we read: a signed transaction as hex (1 MiB of hex is a
/// 512 KiB transaction, far more than a transfer or a call needs).
pub const MAX_BODY: usize = 1024 * 1024;
/// How long a client may take to send its request.
pub const READ_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub query: Vec<(String, String)>,
    /// The POST body (empty for GET).
    pub body: Vec<u8>,
}

impl Request {
    /// The value of a query parameter, if present and not empty.
    pub fn param(&self, key: &str) -> Option<&str> {
        self.query
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
            .filter(|v| !v.is_empty())
    }
}

/// Why a request was refused before routing.
pub enum Refused {
    /// Could not be read or understood.
    Bad(&'static str),
    /// Understood, but not allowed from here.
    Forbidden(&'static str),
}

/// Reads and checks one request. `port` is the port we listen on.
pub fn read_request(stream: &TcpStream, port: u16) -> Result<Request, Refused> {
    stream
        .set_read_timeout(Some(READ_TIMEOUT))
        .map_err(|_| Refused::Bad("socket"))?;
    let mut reader = BufReader::new(stream);

    let line = read_line(&mut reader)?;
    let mut parts = line.split_whitespace();
    let (Some(method), Some(target), Some(version)) = (parts.next(), parts.next(), parts.next())
    else {
        return Err(Refused::Bad("malformed request line"));
    };
    if !version.starts_with("HTTP/1.") {
        return Err(Refused::Bad("unsupported HTTP version"));
    }

    let (mut host, mut origin) = (String::new(), None);
    let mut length: Option<usize> = None;
    for _ in 0..MAX_HEADERS {
        let header = read_line(&mut reader)?;
        if header.is_empty() {
            let mut request = finish(method, target, host, origin, port)?;
            // Only now, after Host and Origin passed, is the body read.
            if let Some(length) = length.filter(|length| *length > 0) {
                if request.method != "POST" {
                    return Err(Refused::Bad("only a POST may have a body"));
                }
                let mut body = vec![0u8; length];
                reader
                    .read_exact(&mut body)
                    .map_err(|_| Refused::Bad("the body was shorter than Content-Length"))?;
                request.body = body;
            }
            return Ok(request);
        }
        if let Some((name, value)) = header.split_once(':') {
            match name.trim().to_ascii_lowercase().as_str() {
                "host" => host = value.trim().to_string(),
                "origin" => origin = Some(value.trim().to_string()),
                "content-length" => {
                    let parsed: usize = value
                        .trim()
                        .parse()
                        .map_err(|_| Refused::Bad("Content-Length is not a number"))?;
                    if parsed > MAX_BODY {
                        return Err(Refused::Bad("the body is too large"));
                    }
                    length = Some(parsed);
                }
                "transfer-encoding" => {
                    return Err(Refused::Bad("chunked bodies are not supported"));
                }
                _ => {}
            }
        }
    }
    Err(Refused::Bad("too many headers"))
}

fn finish(
    method: &str,
    target: &str,
    host: String,
    origin: Option<String>,
    port: u16,
) -> Result<Request, Refused> {
    if !is_local(&host, port) {
        return Err(Refused::Forbidden("this node only answers on localhost"));
    }
    if let Some(origin) = &origin {
        let theirs = origin.strip_prefix("http://").unwrap_or("");
        if !is_local(theirs, port) {
            return Err(Refused::Forbidden("requests from other sites are refused"));
        }
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    Ok(Request {
        method: method.to_ascii_uppercase(),
        path: percent_decode(path),
        query: parse_query(query),
        body: Vec::new(),
    })
}

/// `localhost:PORT` or `127.0.0.1:PORT` (also `[::1]`). With port 0 ("pick
/// one for me") the real port is only known after binding, and `port` here
/// is always the real one.
fn is_local(host: &str, port: u16) -> bool {
    ["localhost", "127.0.0.1", "[::1]"]
        .iter()
        .any(|name| host == format!("{name}:{port}"))
}

fn read_line(reader: &mut BufReader<&TcpStream>) -> Result<String, Refused> {
    let mut line = String::new();
    // `take` bounds how much one line may read.
    let mut limited = reader.by_ref().take(MAX_LINE as u64);
    match limited.read_line(&mut line) {
        Ok(0) => Err(Refused::Bad("connection closed")),
        Ok(_) if line.ends_with('\n') => Ok(line.trim_end().to_string()),
        Ok(_) => Err(Refused::Bad("line too long")),
        Err(_) => Err(Refused::Bad("could not read the request")),
    }
}

fn parse_query(query: &str) -> Vec<(String, String)> {
    query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            (percent_decode(key), percent_decode(value))
        })
        .collect()
}

/// `%41` becomes `A` and `+` becomes a space. Bad escapes are kept as typed.
pub fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => match (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                (Some(high), Some(low)) => {
                    out.push(high * 16 + low);
                    i += 2;
                }
                _ => out.push(b'%'),
            },
            byte => out.push(byte),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(byte: u8) -> Option<u8> {
    (byte as char).to_digit(16).map(|d| d as u8)
}

// ── Responses ───────────────────────────────────────────────────────────
/// Writes a complete response and flushes it.
pub fn respond(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        500 => "Internal Server Error",
        _ => "Error",
    };
    write!(
        stream,
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {}\r\n\
         Cache-Control: no-store\r\n\
         X-Content-Type-Options: nosniff\r\n\
         Referrer-Policy: no-referrer\r\n\
         Content-Security-Policy: default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'\r\n\
         Connection: close\r\n\r\n",
        body.len()
    )?;
    stream.write_all(body)?;
    stream.flush()
}

/// The header that starts a server-sent-events stream; events follow.
pub fn start_event_stream(stream: &mut TcpStream) -> std::io::Result<()> {
    stream.write_all(
        b"HTTP/1.1 200 OK\r\n\
          Content-Type: text/event-stream\r\n\
          Cache-Control: no-store\r\n\
          X-Content-Type-Options: nosniff\r\n\
          Connection: keep-alive\r\n\r\n",
    )?;
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_decode() {
        assert_eq!(percent_decode("a%20b+c%2Fd"), "a b c/d");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%zz"), "%zz");
    }

    #[test]
    fn queries_split_into_pairs() {
        let query = parse_query("from=alice&to=0x12&amount=5&flag");
        assert_eq!(query.len(), 4);
        assert_eq!(query[0], ("from".to_string(), "alice".to_string()));
        assert_eq!(query[3], ("flag".to_string(), String::new()));
    }

    #[test]
    fn only_localhost_is_local() {
        assert!(is_local("localhost:7878", 7878));
        assert!(is_local("127.0.0.1:7878", 7878));
        assert!(!is_local("127.0.0.1:9999", 7878));
        assert!(!is_local("evil.example:7878", 7878));
        assert!(!is_local("", 7878));
    }
}
