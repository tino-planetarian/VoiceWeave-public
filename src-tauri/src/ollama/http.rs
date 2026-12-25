//! HTTP/1.1 with the server on this PC: no TLS, and never any address but loopback.

use super::OllamaError;
use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

const MAX_RESPONSE_BYTES: usize = 1 << 20;
/// A stopped Ollama on Windows makes a connect wait about this long for the refusal.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);

/// Resolve `http://host:port` to a loopback socket address, refusing anything else.
pub fn loopback_endpoint(endpoint: &str) -> Result<SocketAddr, OllamaError> {
    let rest = endpoint
        .trim()
        .strip_prefix("http://")
        .ok_or(OllamaError::NotLocal)?
        .trim_end_matches('/');
    let (host, port) = match rest.rsplit_once(':') {
        Some((host, port)) => (
            host,
            port.parse::<u16>().map_err(|_| OllamaError::NotLocal)?,
        ),
        None => (rest, 80),
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    if !matches!(host, "127.0.0.1" | "localhost" | "::1") {
        return Err(OllamaError::NotLocal);
    }
    (host, port)
        .to_socket_addrs()
        .map_err(|_| OllamaError::NotLocal)?
        .find(|address| address.ip().is_loopback())
        .ok_or(OllamaError::NotLocal)
}

/// One request and its whole answer's body. The limit covers connecting and sending too
/// (review 2026-12-17, A5-01/C5-02).
pub(super) fn exchange(
    endpoint: &str,
    method: &str,
    path: &str,
    body: &str,
    timeout: Duration,
) -> Result<Vec<u8>, OllamaError> {
    let address = loopback_endpoint(endpoint)?;
    let mut stream = connect(address, timeout)?;
    stream
        .set_read_timeout(Some(timeout))
        .and_then(|()| stream.set_write_timeout(Some(timeout.min(Duration::from_secs(5)))))
        .map_err(|_| OllamaError::Unreachable)?;
    send(&mut stream, address, method, path, body)?;
    let mut response = Vec::new();
    stream
        .take(MAX_RESPONSE_BYTES as u64)
        .read_to_end(&mut response)
        .map_err(|error| {
            if timed_out(&error) {
                OllamaError::Timeout
            } else {
                OllamaError::BadResponse
            }
        })?;
    whole_body(&response)
}

/// A POST whose answer is read until `deadline`, or until `abandoned()`: the body that
/// arrived by then is returned, and closing the connection stops the model, so it is free
/// for the next recording at once (review 2026-12-14, C4-06/A4-05).
pub(super) fn post_until(
    endpoint: &str,
    path: &str,
    body: &str,
    deadline: Instant,
    abandoned: &dyn Fn() -> bool,
) -> Result<Vec<u8>, OllamaError> {
    let address = loopback_endpoint(endpoint)?;
    let left = || deadline.saturating_duration_since(Instant::now());
    // Cancelled or out of time before anything is sent: nothing reaches Ollama. Sending
    // keeps to the same deadline (review 2026-12-17, C5-04).
    if abandoned() || left().is_zero() {
        return Err(OllamaError::Timeout);
    }
    let mut stream = connect(address, left())?;
    if abandoned() {
        return Err(OllamaError::Timeout);
    }
    stream
        .set_write_timeout(Some(left().max(Duration::from_millis(1))))
        .map_err(|_| OllamaError::Unreachable)?;
    send(&mut stream, address, "POST", path, body)?;
    let mut response = Vec::new();
    let mut buffer = [0_u8; 4096];
    while !abandoned() && !left().is_zero() && response.len() <= MAX_RESPONSE_BYTES {
        let wait = left().clamp(Duration::from_millis(1), Duration::from_millis(100));
        stream
            .set_read_timeout(Some(wait))
            .map_err(|_| OllamaError::Unreachable)?;
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => response.extend_from_slice(&buffer[..read]),
            Err(error) if timed_out(&error) => {}
            Err(_) => return Err(OllamaError::BadResponse),
        }
    }
    drop(stream);
    let (body, chunked) = split(&response).ok_or(OllamaError::Timeout)??;
    Ok(if chunked {
        dechunk(body).0
    } else {
        body.to_vec()
    })
}

fn connect(address: SocketAddr, timeout: Duration) -> Result<TcpStream, OllamaError> {
    TcpStream::connect_timeout(&address, timeout.min(CONNECT_TIMEOUT))
        .map_err(|_| OllamaError::Unreachable)
}

fn send(
    stream: &mut TcpStream,
    address: SocketAddr,
    method: &str,
    path: &str,
    body: &str,
) -> Result<(), OllamaError> {
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: {address}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|_| OllamaError::Unreachable)
}

fn timed_out(error: &std::io::Error) -> bool {
    matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)
}

/// The body (plain or chunked) of a complete response.
fn whole_body(response: &[u8]) -> Result<Vec<u8>, OllamaError> {
    let (body, chunked) = split(response).ok_or(OllamaError::BadResponse)??;
    if !chunked {
        return Ok(body.to_vec());
    }
    match dechunk(body) {
        (body, true) => Ok(body),
        (_, false) => Err(OllamaError::BadResponse),
    }
}

/// A response's body and whether it comes in chunks, or why it is not a success. None:
/// the head has not arrived whole.
fn split(response: &[u8]) -> Option<Result<(&[u8], bool), OllamaError>> {
    let end = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")?;
    Some(is_chunked(&response[..end]).map(|chunked| (&response[end + 4..], chunked)))
}

fn is_chunked(head: &[u8]) -> Result<bool, OllamaError> {
    let head = std::str::from_utf8(head).map_err(|_| OllamaError::BadResponse)?;
    let status = head
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or(OllamaError::BadResponse)?;
    if !(200..300).contains(&status) {
        return Err(OllamaError::Rejected);
    }
    Ok(head.lines().any(|line| {
        let line = line.to_ascii_lowercase();
        line.starts_with("transfer-encoding:") && line.contains("chunked")
    }))
}

/// The chunks of a chunked body that arrived, the last one perhaps in part, and whether
/// the body is whole (its closing chunk came).
fn dechunk(mut body: &[u8]) -> (Vec<u8>, bool) {
    let mut out = Vec::new();
    while let Some(line_end) = body.windows(2).position(|window| window == b"\r\n") {
        let Some(size) = std::str::from_utf8(&body[..line_end])
            .ok()
            .and_then(|text| usize::from_str_radix(text.split(';').next()?.trim(), 16).ok())
        else {
            break;
        };
        body = &body[line_end + 2..];
        if size == 0 {
            return (out, true);
        }
        out.extend_from_slice(&body[..size.min(body.len())]);
        if body.len() < size.saturating_add(2) {
            break;
        }
        body = &body[size + 2..];
    }
    (out, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_loopback_endpoints_are_accepted() {
        assert!(loopback_endpoint("http://127.0.0.1:11434").is_ok());
        assert!(loopback_endpoint("http://localhost:11434/").is_ok());
        assert!(loopback_endpoint("http://[::1]:11434").is_ok());
        for remote in [
            "http://192.168.0.5:11434",
            "http://example.com:11434",
            "https://127.0.0.1:11434",
            "127.0.0.1:11434",
            "http://127.0.0.1:port",
            "http://127.0.0.1.example.com:11434",
        ] {
            assert_eq!(
                loopback_endpoint(remote),
                Err(OllamaError::NotLocal),
                "{remote}"
            );
        }
    }

    #[test]
    fn plain_and_chunked_bodies_are_read_and_errors_reported() {
        let plain = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}";
        assert_eq!(whole_body(plain).unwrap(), b"{}");
        let chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n";
        assert_eq!(whole_body(chunked).unwrap(), b"abcde");
        let missing = b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n";
        assert_eq!(whole_body(missing), Err(OllamaError::Rejected));
        assert_eq!(whole_body(b"garbage"), Err(OllamaError::BadResponse));
    }

    #[test]
    fn a_chunked_body_cut_short_gives_what_arrived_and_is_not_whole() {
        assert_eq!(dechunk(b"3\r\nabc\r\n5\r\nde"), (b"abcde".to_vec(), false));
        let cut = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n5\r\nde";
        assert_eq!(whole_body(cut), Err(OllamaError::BadResponse));
    }
}
