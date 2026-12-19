//! Retrieves a Fly.io OIDC token from the local Fly UDS, injects it into an
//! environment variable, and execs the requested command.
//!
//! Usage: fly-oidc-wrapper <ENV_NAME> <COMMAND> [ARGS...]
//!
//! FLY_OIDC_SOCKET overrides the Fly UDS path (default: /.fly/api).
//! FLY_OIDC_AUDIENCE overrides the requested OIDC audience; when unset, Fly's
//! default audience is used.

use std::env;
use std::ffi::OsString;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::time::Duration;

const DEFAULT_SOCKET_PATH: &str = "/.fly/api";
const OIDC_PATH: &str = "/v1/tokens/oidc";
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_ERROR_BODY_CHARS: usize = 512;

type Result<T> = std::result::Result<T, String>;

fn main() {
    if let Err(error) = run() {
        eprintln!("fly-oidc-wrapper: {error}");
        process::exit(1);
    }
}

fn run() -> Result<()> {
    let args: Vec<OsString> = env::args_os().skip(1).collect();
    if args.len() < 2 {
        eprintln!("usage: fly-oidc-wrapper <ENV_NAME> <COMMAND> [ARGS...]");
        process::exit(2);
    }

    let env_name = args[0]
        .to_str()
        .ok_or_else(|| "environment variable name is not valid UTF-8".to_string())?;
    validate_env_name(env_name)?;

    let socket_path = env::var_os("FLY_OIDC_SOCKET")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_SOCKET_PATH));
    let audience = match env::var_os("FLY_OIDC_AUDIENCE") {
        Some(value) => {
            let value = value
                .into_string()
                .map_err(|_| "FLY_OIDC_AUDIENCE is not valid UTF-8".to_string())?;
            if value.is_empty() {
                None
            } else {
                Some(value)
            }
        }
        None => None,
    };

    let token = fetch_token(&socket_path, audience.as_deref())?;

    let mut command = Command::new(&args[1]);
    command.args(&args[2..]);
    command.env(env_name, token);
    let error = command.exec();
    Err(format!("failed to exec {:?}: {error}", args[1]))
}

fn validate_env_name(name: &str) -> Result<()> {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return Err("environment variable name must not be empty".to_string());
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return Err(format!(
            "invalid environment variable name {name:?}: must start with an ASCII letter or '_'"
        ));
    }
    if let Some(invalid) = chars.find(|ch| !(ch.is_ascii_alphanumeric() || *ch == '_')) {
        return Err(format!(
            "invalid environment variable name {name:?}: invalid character {invalid:?}"
        ));
    }
    Ok(())
}

fn fetch_token(socket_path: &Path, audience: Option<&str>) -> Result<String> {
    let body = match audience {
        Some(audience) => format!(r#"{{"aud":"{}"}}"#, json_escape(audience)),
        None => "{}".to_string(),
    };
    let request = format!(
        "POST {OIDC_PATH} HTTP/1.1\r\nHost: localhost\r\nAccept: text/plain\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );

    let mut stream = UnixStream::connect(socket_path).map_err(|error| {
        format!(
            "failed to connect to Fly UDS {}: {error}",
            socket_path.display()
        )
    })?;
    stream
        .set_read_timeout(Some(DEFAULT_TIMEOUT))
        .map_err(|error| {
            format!(
                "failed to set read timeout for Fly UDS {}: {error}",
                socket_path.display()
            )
        })?;
    stream
        .set_write_timeout(Some(DEFAULT_TIMEOUT))
        .map_err(|error| {
            format!(
                "failed to set write timeout for Fly UDS {}: {error}",
                socket_path.display()
            )
        })?;
    stream.write_all(request.as_bytes()).map_err(|error| {
        format!(
            "failed to write OIDC request to Fly UDS {}: {error}",
            socket_path.display()
        )
    })?;

    let mut response = Vec::new();
    stream.read_to_end(&mut response).map_err(|error| {
        format!(
            "failed to read OIDC response from Fly UDS {}: {error}",
            socket_path.display()
        )
    })?;
    parse_response(&response)
}

fn parse_response(response: &[u8]) -> Result<String> {
    let boundary = b"\r\n\r\n";
    let header_end = response
        .windows(boundary.len())
        .position(|window| window == boundary)
        .ok_or_else(|| {
            "invalid HTTP response from Fly UDS: missing header terminator".to_string()
        })?;
    let head = std::str::from_utf8(&response[..header_end])
        .map_err(|_| "invalid HTTP response from Fly UDS: headers are not UTF-8".to_string())?;
    let mut lines = head.split("\r\n");
    let status_line = lines
        .next()
        .ok_or_else(|| "invalid HTTP response from Fly UDS: missing status line".to_string())?;
    let status = parse_status(status_line)?;

    let mut chunked = false;
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("transfer-encoding")
                && value
                    .split(',')
                    .any(|part| part.trim().eq_ignore_ascii_case("chunked"))
            {
                chunked = true;
            }
        }
    }

    let body_bytes = &response[header_end + boundary.len()..];
    let body = if chunked {
        decode_chunked(body_bytes)
            .map_err(|error| format!("invalid chunked HTTP response from Fly UDS: {error}"))?
    } else {
        body_bytes.to_vec()
    };
    let body = std::str::from_utf8(&body)
        .map_err(|_| "invalid HTTP response from Fly UDS: body is not UTF-8".to_string())?;
    let token = body.trim();

    if status != 200 {
        let detail = if token.is_empty() {
            "<empty response body>".to_string()
        } else {
            truncate(token)
        };
        return Err(format!(
            "Fly OIDC request failed with HTTP status {status}: {detail}"
        ));
    }
    if token.is_empty() {
        return Err("Fly OIDC response from UDS contained an empty token".to_string());
    }
    Ok(token.to_string())
}

fn parse_status(line: &str) -> Result<u16> {
    let mut parts = line.split_whitespace();
    let version = parts.next().unwrap_or_default();
    if !version.starts_with("HTTP/") {
        return Err(format!(
            "invalid HTTP response from Fly UDS: unexpected status line {line:?}"
        ));
    }
    let code = parts.next().ok_or_else(|| {
        format!("invalid HTTP response from Fly UDS: missing status code in {line:?}")
    })?;
    code.parse::<u16>()
        .map_err(|_| format!("invalid HTTP response from Fly UDS: invalid status code {code:?}"))
}

fn decode_chunked(mut data: &[u8]) -> std::result::Result<Vec<u8>, String> {
    let mut decoded = Vec::new();
    loop {
        let line_end = data
            .windows(2)
            .position(|window| window == b"\r\n")
            .ok_or_else(|| "missing chunk size line".to_string())?;
        let size_line = std::str::from_utf8(&data[..line_end])
            .map_err(|_| "chunk size line is not UTF-8".to_string())?;
        let size_text = size_line.split(';').next().unwrap_or_default().trim();
        let size = usize::from_str_radix(size_text, 16)
            .map_err(|_| format!("invalid chunk size {size_text:?}"))?;
        data = &data[line_end + 2..];
        if size == 0 {
            return Ok(decoded);
        }
        if data.len() < size {
            return Err("truncated chunk body".to_string());
        }
        decoded.extend_from_slice(&data[..size]);
        data = &data[size..];
        if data.len() < 2 || &data[..2] != b"\r\n" {
            return Err("missing CRLF after chunk body".to_string());
        }
        data = &data[2..];
    }
}

fn json_escape(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '"' => escaped.push_str("\\\""),
            '\\' => escaped.push_str("\\\\"),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            ch if ch <= '\u{1f}' => escaped.push_str(&format!("\\u{:04x}", ch as u32)),
            ch => escaped.push(ch),
        }
    }
    escaped
}

fn truncate(value: &str) -> String {
    if value.chars().count() <= MAX_ERROR_BODY_CHARS {
        return value.to_string();
    }
    let mut truncated: String = value.chars().take(MAX_ERROR_BODY_CHARS).collect();
    truncated.push_str("...");
    truncated
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_status_and_chunked_body() {
        let response =
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nd\r\nchunked.token\r\n0\r\n\r\n";
        assert_eq!(parse_response(response).unwrap(), "chunked.token");
    }

    #[test]
    fn reports_non_200_response_body() {
        let response = b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 6\r\n\r\ndenied";
        let error = parse_response(response).unwrap_err();
        assert!(error.contains("HTTP status 500"), "{error}");
        assert!(error.contains("denied"), "{error}");
    }

    #[test]
    fn validates_env_names_and_escapes_json() {
        assert!(validate_env_name("TS_ID_TOKEN").is_ok());
        assert!(validate_env_name("_FOO1").is_ok());
        assert!(validate_env_name("").is_err());
        assert!(validate_env_name("1FOO").is_err());
        assert!(validate_env_name("FOO-BAR").is_err());
        assert_eq!(json_escape("a\"b\\c\n"), r#"a\"b\\c\n"#);
    }
}
