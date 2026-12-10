use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

use crate::app::lib::request::Stream;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub tls: bool,
    pub host: String,
    pub port: u16,
    pub target: String,
}

impl Endpoint {
    pub fn parse(url: &str) -> Result<Self, Error> {
        let (scheme, rest) = url
            .split_once("://")
            .ok_or_else(|| Error::Url(url.to_owned()))?;
        let tls = match scheme.to_ascii_lowercase().as_str() {
            "https" => true,
            "http" => false,
            _ => return Err(Error::Url(url.to_owned())),
        };
        let (authority, path) = match rest.find(['/', '?', '#']) {
            Some(index) => (&rest[..index], &rest[index..]),
            None => (rest, ""),
        };
        let authority = authority.rsplit('@').next().unwrap_or(authority);
        let (host, port) = split_host_port(authority, tls)?;
        let target = if path.is_empty() {
            "/".to_owned()
        } else {
            path.split('#').next().unwrap_or("/").to_owned()
        };
        Ok(Self {
            tls,
            host,
            port,
            target,
        })
    }

    pub fn host_header(&self) -> String {
        let default = if self.tls { 443 } else { 80 };
        if self.port == default {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }
}

fn split_host_port(authority: &str, tls: bool) -> Result<(String, u16), Error> {
    let default = if tls { 443 } else { 80 };
    if let Some(rest) = authority.strip_prefix('[') {
        let (host, tail) = rest
            .split_once(']')
            .ok_or_else(|| Error::Url(authority.to_owned()))?;
        let port = match tail.strip_prefix(':') {
            Some(port) => port.parse().map_err(|_| Error::Url(authority.to_owned()))?,
            None => default,
        };
        return Ok((host.to_owned(), port));
    }
    match authority.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => Ok((
            host.to_owned(),
            port.parse().map_err(|_| Error::Url(authority.to_owned()))?,
        )),
        _ => Ok((authority.to_owned(), default)),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("not an absolute http(s) URL: {0}")]
    Url(String),
    #[error("no address for {0}")]
    NoAddress(String),
    #[error("connect failed: {0}")]
    Connect(String),
    #[error("TLS handshake failed: {0}")]
    Tls(String),
    #[error("I/O error: {0}")]
    Io(String),
    #[error("malformed response: {0}")]
    Malformed(String),
}

#[derive(Debug, Clone)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timeouts {
    pub open_seconds: u64,
    pub read_seconds: u64,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            open_seconds: 5,
            read_seconds: 5,
        }
    }
}

impl Timeouts {
    fn open(self) -> Duration {
        Duration::from_secs(self.open_seconds.max(1))
    }

    fn read(self) -> Duration {
        Duration::from_secs(self.read_seconds.max(1))
    }
}

pub fn perform(
    method: &str,
    endpoint: &Endpoint,
    headers: &[(String, String)],
    body: &[u8],
    timeouts: Timeouts,
) -> Result<Response, Error> {
    perform_with_ca(method, endpoint, headers, body, timeouts, None)
}

pub fn perform_with_ca(
    method: &str,
    endpoint: &Endpoint,
    headers: &[(String, String)],
    body: &[u8],
    timeouts: Timeouts,
    ca_file: Option<&std::path::Path>,
) -> Result<Response, Error> {
    let mut stream = connect(endpoint, timeouts, ca_file)?;

    let mut head = format!("{} {} HTTP/1.1\r\n", method, endpoint.target);
    head.push_str(&format!("Host: {}\r\n", endpoint.host_header()));
    for (name, value) in headers {
        if name.eq_ignore_ascii_case("host")
            || name.eq_ignore_ascii_case("content-length")
            || name.eq_ignore_ascii_case("connection")
        {
            continue;
        }
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    head.push_str("Connection: close\r\n\r\n");

    stream
        .write_all(head.as_bytes())
        .and_then(|()| stream.write_all(body))
        .and_then(|()| stream.flush())
        .map_err(|error| Error::Io(error.to_string()))?;

    read_response(stream)
}

fn connect(
    endpoint: &Endpoint,
    timeouts: Timeouts,
    ca_file: Option<&std::path::Path>,
) -> Result<Stream, Error> {
    let addresses: Vec<SocketAddr> = (endpoint.host.as_str(), endpoint.port)
        .to_socket_addrs()
        .map_err(|_| Error::NoAddress(endpoint.host.clone()))?
        .collect();
    let mut last = None;
    for address in addresses {
        match TcpStream::connect_timeout(&address, timeouts.open()) {
            Ok(socket) => {
                socket.set_nodelay(true).ok();
                socket.set_read_timeout(Some(timeouts.read())).ok();
                socket.set_write_timeout(Some(timeouts.read())).ok();
                if !endpoint.tls {
                    return Ok(Stream::Plain(socket));
                }
                let connector = match ca_file {
                    Some(ca_file) => {
                        let mut builder = crate::support::tls::builder()
                            .map_err(|error| Error::Tls(error.to_string()))?;
                        builder
                            .set_ca_file(ca_file)
                            .map_err(|error| Error::Tls(error.to_string()))?;
                        builder.build()
                    }
                    None => crate::support::tls::connector()
                        .map_err(|error| Error::Tls(error.to_string()))?,
                };
                let tls = connector
                    .connect(&endpoint.host, socket)
                    .map_err(|error| Error::Tls(error.to_string()))?;
                return Ok(Stream::Tls(Box::new(tls)));
            }
            Err(error) => last = Some(Error::Connect(error.to_string())),
        }
    }
    Err(last.unwrap_or_else(|| Error::NoAddress(endpoint.host.clone())))
}

fn read_response(stream: Stream) -> Result<Response, Error> {
    let mut reader = BufReader::new(stream);

    let status_line = read_line(&mut reader)?;
    let mut parts = status_line.trim_end().splitn(3, ' ');
    let version = parts.next().unwrap_or_default();
    if !version.starts_with("HTTP/") {
        return Err(Error::Malformed(status_line));
    }
    let status: u16 = parts
        .next()
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| Error::Malformed(status_line.clone()))?;

    let mut headers = Vec::new();
    loop {
        let line = read_line(&mut reader)?;
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            break;
        }
        let (name, value) = line
            .split_once(':')
            .ok_or_else(|| Error::Malformed(line.to_owned()))?;
        headers.push((name.trim().to_owned(), value.trim().to_owned()));
    }

    let header = |name: &str| {
        headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    };
    let chunked = header("transfer-encoding")
        .is_some_and(|value| value.to_ascii_lowercase().contains("chunked"));
    let length: Option<usize> =
        header("content-length").and_then(|value| value.trim().parse().ok());

    let body = if chunked {
        read_chunked(&mut reader)?
    } else if let Some(length) = length {
        let mut body = vec![0u8; length];
        reader
            .read_exact(&mut body)
            .map_err(|error| Error::Io(error.to_string()))?;
        body
    } else if status == 204 || status == 304 || (100..200).contains(&status) {
        Vec::new()
    } else {
        let mut body = Vec::new();
        reader
            .read_to_end(&mut body)
            .map_err(|error| Error::Io(error.to_string()))?;
        body
    };

    Ok(Response {
        status,
        headers,
        body,
    })
}

fn read_line(reader: &mut BufReader<Stream>) -> Result<String, Error> {
    let mut line = String::new();
    match reader.read_line(&mut line) {
        // `EOFError`, an `IOError`: the peer closed the connection.
        Ok(0) => Err(Error::Io("connection closed".into())),
        Ok(_) => Ok(line),
        Err(error) => Err(Error::Io(error.to_string())),
    }
}

fn read_chunked(reader: &mut BufReader<Stream>) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    loop {
        let line = read_line(reader)?;
        let hex = line.trim().split(';').next().unwrap_or_default().trim();
        let size = usize::from_str_radix(hex, 16)
            .map_err(|_| Error::Malformed(format!("bad chunk size {hex:?}")))?;
        if size == 0 {
            while !read_line(reader)?.trim().is_empty() {}
            return Ok(out);
        }
        let start = out.len();
        out.resize(start + size, 0);
        reader
            .read_exact(&mut out[start..])
            .map_err(|error| Error::Io(error.to_string()))?;
        read_line(reader)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_defaults_the_port_and_keeps_the_query() {
        let endpoint = Endpoint::parse("https://s3.example/bucket/key?x=1").unwrap();
        assert!(endpoint.tls);
        assert_eq!(endpoint.host, "s3.example");
        assert_eq!(endpoint.port, 443);
        assert_eq!(endpoint.target, "/bucket/key?x=1");
        assert_eq!(endpoint.host_header(), "s3.example");
    }

    #[test]
    fn a_non_default_port_stays_in_the_host_header() {
        let endpoint = Endpoint::parse("http://minio.internal:9000").unwrap();
        assert!(!endpoint.tls);
        assert_eq!(endpoint.port, 9000);
        assert_eq!(endpoint.target, "/");
        assert_eq!(endpoint.host_header(), "minio.internal:9000");
    }

    #[test]
    fn ipv6_literals_keep_their_brackets_out_of_the_host() {
        let endpoint = Endpoint::parse("https://[2001:db8::1]:8443/x").unwrap();
        assert_eq!(endpoint.host, "2001:db8::1");
        assert_eq!(endpoint.port, 8443);
    }

    #[test]
    fn a_non_http_scheme_is_rejected() {
        assert!(Endpoint::parse("ftp://files.example/x").is_err());
        assert!(Endpoint::parse("/relative").is_err());
    }
}
