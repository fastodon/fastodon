use crate::vendor::ruby_string::is_blank;
use std::net::IpAddr;

use crate::app::lib::private_address_check;
use crate::config::env::RailsEnv;
use crate::vendor::addressable_uri::{self, CharClass, Uri};
use crate::vendor::base64;
use crate::vendor::cidr::Cidr;

pub const CONNECT_TIMEOUT_SECONDS: u64 = 5;
pub const READ_TIMEOUT_SECONDS: u64 = 10;
pub const WRITE_TIMEOUT_SECONDS: u64 = 10;
pub const READ_DEADLINE_SECONDS: u64 = 30;

pub const SAFE_PRESERVED_CHARS: &[u8] = b"+,";

pub const MAX_REDIRECT_HOPS: usize = 3;

pub const DEFAULT_BODY_LIMIT: usize = 1_048_576;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    BlankUrl,
    Uri(addressable_uri::Error),
    HiddenServiceBlocked,
    PrivateNetworkAddress(String),
    ContentLengthExceeded {
        content_length: usize,
        limit: usize,
    },
    BodySizeExceeded {
        limit: usize,
    },
    ReadTimeout,
    Transport(TransportError),
    /// Signing with the keypair of `on_behalf_of` raised.
    Signing(String),
}

pub async fn detached<R: Send + 'static>(work: impl FnOnce() -> R + Send + 'static) -> R {
    join(tokio::task::spawn_blocking(work)).await
}

/// The task's result, re-raising its panic.
pub async fn join<T>(task: tokio::task::JoinHandle<T>) -> T {
    match task.await {
        Ok(value) => value,
        Err(error) => std::panic::resume_unwind(error.into_panic()),
    }
}

/// Entries sent to a blocking task that writes them, such as one owning an archive file.
pub struct BlockingWriter<T, E> {
    sender: tokio::sync::mpsc::Sender<T>,
    writer: Option<tokio::task::JoinHandle<Result<(), E>>>,
    stopped: fn() -> E,
}

impl<T: Send + 'static, E: Send + 'static> BlockingWriter<T, E> {
    /// Runs `write` on a blocking thread over a channel of `capacity` entries; `stopped` is
    /// the error when the writer is gone.
    pub fn spawn(
        capacity: usize,
        stopped: fn() -> E,
        write: impl FnOnce(tokio::sync::mpsc::Receiver<T>) -> Result<(), E> + Send + 'static,
    ) -> Self {
        let (sender, receiver) = tokio::sync::mpsc::channel(capacity);
        Self {
            sender,
            writer: Some(tokio::task::spawn_blocking(move || write(receiver))),
            stopped,
        }
    }

    /// Sends one entry, or the writer's own error once it has stopped.
    pub async fn send(&mut self, entry: T) -> Result<(), E> {
        if self.sender.send(entry).await.is_ok() {
            return Ok(());
        }
        match self.writer.take() {
            Some(writer) => join(writer).await.and(Err((self.stopped)())),
            None => Err((self.stopped)()),
        }
    }

    /// Closes the channel and waits for the writer.
    pub async fn finish(self) -> Result<(), E> {
        drop(self.sender);
        match self.writer {
            Some(writer) => join(writer).await,
            None => Err((self.stopped)()),
        }
    }
}

pub fn is_valid_url(url: &str) -> bool {
    let Ok(parsed) = Uri::parse_str(url) else {
        return false;
    };
    let scheme = parsed.scheme().unwrap_or_default();
    matches!(scheme, "http" | "https") && parsed.host().is_some_and(|host| !is_blank(host))
}

pub fn wire_url(url: &str) -> Result<String, Error> {
    if is_blank(url) {
        return Err(Error::BlankUrl);
    }

    let original = Uri::parse_str(url).map_err(Error::Uri)?;
    let mut normalized = original.normalize().map_err(Error::Uri)?;

    if let Some(query) = original.query() {
        // `normalize_component` adds `%` to the `String` class (`CharacterClasses::QUERY`
        // without `&` and `;`, which becomes `NormalizeByPosition::QUERY_PAIR`) and to the
        // characters to leave encoded.
        let leave_encoded = [SAFE_PRESERVED_CHARS, b"%"].concat();
        let rebuilt = query
            .split('&')
            .map(|pair| {
                String::from_utf8_lossy(&addressable_uri::normalize_component(
                    pair.as_bytes(),
                    CharClass::PositionQueryPair,
                    &leave_encoded,
                ))
                .into_owned()
            })
            .collect::<Vec<String>>()
            .join("&");
        normalized.set_query(if rebuilt.is_empty() {
            None
        } else {
            Some(&rebuilt)
        });
    }

    Ok(normalized.to_s())
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Headers(Vec<(String, String)>);

impl Headers {
    /// `Request#set_common_headers!`. The body digests are not among them: Mastodon 5 merges
    /// `Digest` or `content-digest` in only as it sends a signed attempt.
    pub fn common(user_agent: &str, host: &str, date: &str, verb: &str) -> Self {
        let mut headers = Vec::new();
        headers.push(("User-Agent".to_owned(), user_agent.to_owned()));
        headers.push(("Host".to_owned(), host.to_owned()));
        headers.push(("Date".to_owned(), date.to_owned()));
        if verb != "head" {
            headers.push(("Accept-Encoding".to_owned(), "gzip".to_owned()));
        }
        Self(headers)
    }

    pub fn add(&mut self, name: &str, value: &str) -> &mut Self {
        match self.0.iter_mut().find(|(key, _)| key == name) {
            Some(entry) => entry.1 = value.to_owned(),
            None => self.0.push((name.to_owned(), value.to_owned())),
        }
        self
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    pub fn as_slice(&self) -> &[(String, String)] {
        &self.0
    }

    /// `headers.keys - %w(User-Agent Accept-Encoding Accept)`: the names the draft-cavage
    /// signature covers, fixed once per request.
    pub fn cavage_covered_names(&self) -> Vec<String> {
        self.0
            .iter()
            .map(|(key, _)| key)
            .filter(|key| !CAVAGE_UNCOVERED_HEADERS.contains(&key.as_str()))
            .cloned()
            .collect()
    }

    /// `request.headers.to_h.slice(*names)`: the named headers in the order of `names`,
    /// skipping any the request no longer carries.
    pub fn slice(&self, names: &[String]) -> Vec<(String, String)> {
        names
            .iter()
            .filter_map(|name| self.get(name).map(|value| (name.clone(), value.to_owned())))
            .collect()
    }
}

/// The request headers `Request#perform_cavage_signed_request` leaves out of the signature.
pub const CAVAGE_UNCOVERED_HEADERS: [&str; 3] = ["User-Agent", "Accept-Encoding", "Accept"];

impl opentelemetry::propagation::Injector for Headers {
    fn set(&mut self, key: &str, value: String) {
        self.add(key, &value);
    }
}

/// The `Digest` header of a draft-cavage signed request.
pub fn digest_header(body: &[u8]) -> String {
    format!("SHA-256={}", crate::vendor::sha256_base64(body))
}

/// The RFC 9530 `content-digest` header of an RFC 9421 signed request.
pub fn content_digest_header(body: &[u8]) -> String {
    format!("sha-256=:{}:", crate::vendor::sha256_base64(body))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proxy {
    pub address: String,
    pub port: u16,
    pub username: Option<String>,
    pub password: Option<String>,
}

impl Proxy {
    pub fn authorization(&self) -> Option<String> {
        let username = self.username.as_deref()?;
        let password = self.password.as_deref()?;
        Some(format!(
            "Basic {}",
            base64::strict_encode64(format!("{username}:{password}").as_bytes())
        ))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Transport {
    pub access_to_hidden_service: bool,
    pub proxy: Option<Proxy>,
    pub hidden_proxy: Option<Proxy>,
}

pub fn is_hidden_service(host: &str) -> bool {
    host.ends_with(".onion") || host.ends_with(".i2p")
}

impl Transport {
    pub fn proxy_for(&self, host: &str) -> Option<&Proxy> {
        if is_hidden_service(host) && self.hidden_proxy.is_some() {
            return self.hidden_proxy.as_ref();
        }
        self.proxy.as_ref()
    }

    pub fn use_proxy(&self, host: &str) -> bool {
        self.proxy_for(host).is_some()
    }

    pub fn blocks_hidden_service(&self, host: &str) -> bool {
        !self.access_to_hidden_service && is_hidden_service(host)
    }
}

pub fn ordered_addresses(resolved: &[IpAddr]) -> Vec<IpAddr> {
    let v6 = resolved.iter().filter(|address| address.is_ipv6());
    let v4 = resolved.iter().filter(|address| address.is_ipv4());
    v6.take(2).chain(v4.take(2)).copied().collect()
}

pub fn check_private_address(
    address: IpAddr,
    host: &str,
    exceptions: &[Cidr],
) -> Result<(), Error> {
    if exceptions.iter().any(|range| range.contains(address)) {
        return Ok(());
    }
    if private_address_check::private_address(address) {
        return Err(Error::PrivateNetworkAddress(host.to_owned()));
    }
    Ok(())
}

pub fn check_private_address_via_proxy() -> Result<(), Error> {
    Ok(())
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ReadDeadline {
    deadline: Option<u64>,
    read_deadline: u64,
}

impl ReadDeadline {
    pub fn new(read_deadline_seconds: u64) -> Self {
        Self {
            deadline: None,
            read_deadline: read_deadline_seconds,
        }
    }

    pub fn remaining(&mut self, now_seconds: u64) -> Result<u64, Error> {
        let deadline = *self
            .deadline
            .get_or_insert(now_seconds + self.read_deadline);
        if now_seconds >= deadline {
            return Err(Error::ReadTimeout);
        }
        Ok(deadline - now_seconds)
    }

    pub fn reset(&mut self) {
        self.deadline = None;
    }

    pub fn wait_for(&mut self, now_seconds: u64, read_timeout: u64) -> Result<u64, Error> {
        Ok(self.remaining(now_seconds)?.min(read_timeout))
    }
}

pub fn require_limit_not_exceeded(
    content_length: Option<usize>,
    limit: usize,
) -> Result<(), Error> {
    match content_length {
        Some(length) if length > limit => Err(Error::ContentLengthExceeded {
            content_length: length,
            limit,
        }),
        _ => Ok(()),
    }
}

pub fn truncated_body<I>(chunks: I, limit: usize) -> Vec<u8>
where
    I: IntoIterator<Item = Vec<u8>>,
{
    let mut contents: Vec<u8> = Vec::new();
    for chunk in chunks {
        contents.extend_from_slice(&chunk);
        if contents.len() > limit {
            break;
        }
    }
    contents
}

pub fn body_with_limit<I>(
    chunks: I,
    content_length: Option<usize>,
    limit: usize,
) -> Result<Vec<u8>, Error>
where
    I: IntoIterator<Item = Vec<u8>>,
{
    require_limit_not_exceeded(content_length, limit)?;
    let contents = truncated_body(chunks, limit);
    if contents.len() > limit {
        return Err(Error::BodySizeExceeded { limit });
    }
    Ok(contents)
}

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use openssl::ssl::SslStream;

const REDIRECT_CODES: [u16; 6] = [300, 301, 302, 303, 307, 308];
const STRICT_SENSITIVE_CODES: [u16; 3] = [300, 301, 302];
const UNSAFE_VERBS: [&str; 3] = ["put", "delete", "post"];
const SEE_OTHER_ALLOWED_VERBS: [&str; 2] = ["get", "head"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransportError {
    NoAddress(String),
    ConnectFailed(String),
    ConnectTimeout,
    Tls(String),
    Io(String),
    MalformedResponse(String),
    TooManyRedirects,
    EndlessRedirect,
    RedirectState(String),
    PersistenceState(String),
    UnsupportedScheme(String),
}

impl Error {
    pub fn is_connection_error(&self) -> bool {
        matches!(
            self,
            Error::Transport(
                TransportError::NoAddress(_)
                    | TransportError::ConnectFailed(_)
                    | TransportError::Io(_)
            )
        )
    }

    pub fn is_http_error(&self) -> bool {
        matches!(self, Error::Transport(_) | Error::ReadTimeout)
    }

    pub fn message(&self) -> String {
        match self {
            Error::BlankUrl => "URL is blank".to_owned(),
            Error::Uri(error) => format!("{error:?}"),
            Error::HiddenServiceBlocked => {
                "Instance does not support hidden service connections".to_owned()
            }
            Error::PrivateNetworkAddress(host) => {
                format!(
                    "Requests to private network addresses are disallowed (tried to query {host})"
                )
            }
            Error::ContentLengthExceeded { content_length, .. } => {
                format!("Content-Length {content_length} exceeds limit")
            }
            Error::BodySizeExceeded { limit } => format!("Body size exceeds limit of {limit}"),
            Error::ReadTimeout => "Read timed out".to_owned(),
            Error::Transport(error) => error.message(),
            Error::Signing(message) => message.clone(),
        }
    }
}

impl TransportError {
    pub fn message(&self) -> String {
        match self {
            TransportError::NoAddress(host) => format!("failed to resolve {host}"),
            TransportError::ConnectFailed(detail) => format!("failed to connect: {detail}"),
            TransportError::ConnectTimeout => "failed to connect: timed out".to_owned(),
            TransportError::Tls(detail) => detail.clone(),
            TransportError::Io(detail) => detail.clone(),
            TransportError::MalformedResponse(detail) => detail.clone(),
            TransportError::TooManyRedirects => "too many redirects".to_owned(),
            TransportError::EndlessRedirect => "endless redirect".to_owned(),
            TransportError::RedirectState(detail) => detail.clone(),
            TransportError::PersistenceState(detail) => detail.clone(),
            TransportError::UnsupportedScheme(scheme) => {
                format!("unsupported URI scheme: {scheme}")
            }
        }
    }
}

impl From<TransportError> for Error {
    fn from(error: TransportError) -> Self {
        Error::Transport(error)
    }
}

pub(crate) enum Stream {
    Plain(TcpStream),
    Tls(Box<SslStream<TcpStream>>),
}

impl Stream {
    fn tcp(&self) -> &TcpStream {
        match self {
            Stream::Plain(stream) => stream,
            Stream::Tls(stream) => stream.get_ref(),
        }
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Stream::Plain(stream) => stream.read(buf),
            Stream::Tls(stream) => stream.read(buf),
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            Stream::Plain(stream) => stream.write(buf),
            Stream::Tls(stream) => stream.write(buf),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Stream::Plain(stream) => stream.flush(),
            Stream::Tls(stream) => stream.flush(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Endpoint {
    host: String,
    port: u16,
    tls: bool,
}

pub struct HttpClient {
    persistent: Option<String>,
    keep_alive_timeout: u64,
    live: Option<Live>,
}

struct Live {
    endpoint: Endpoint,
    settled_at: u64,
    reader: BufReader<Stream>,
}

impl Default for HttpClient {
    fn default() -> Self {
        Self::one_shot()
    }
}

impl HttpClient {
    pub fn one_shot() -> Self {
        Self {
            persistent: None,
            keep_alive_timeout: 0,
            live: None,
        }
    }

    pub fn persistent(site: &str, keep_alive_timeout: u64) -> Self {
        Self {
            persistent: Some(site.to_owned()),
            keep_alive_timeout,
            live: None,
        }
    }

    pub fn is_persistent(&self) -> bool {
        self.persistent.is_some()
    }

    pub fn persistent_site(&self) -> Option<&str> {
        self.persistent.as_deref()
    }

    pub fn is_connected(&self) -> bool {
        self.live.is_some()
    }

    pub fn close(&mut self) {
        self.live = None;
    }

    fn checkout(&mut self, endpoint: &Endpoint) -> Option<BufReader<Stream>> {
        let live = self.live.take()?;
        let expired =
            monotonic_seconds().saturating_sub(live.settled_at) >= self.keep_alive_timeout;
        if live.endpoint == *endpoint && !expired {
            Some(live.reader)
        } else {
            None
        }
    }

    fn settle(&mut self, response: Response) {
        if !self.is_persistent() || !response.finished_request() || !response.keep_alive() {
            self.close();
            return;
        }
        self.live = Some(Live {
            endpoint: response.endpoint.clone(),
            settled_at: monotonic_seconds(),
            reader: response.reader,
        });
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Framing {
    Length(usize),
    Chunked,
    UntilClose,
}

pub struct Response {
    pub code: u16,
    pub url: String,
    pub headers: Vec<(String, String)>,
    framing: Framing,
    gzip: bool,
    reader: BufReader<Stream>,
    deadline: ReadDeadline,
    endpoint: Endpoint,
    keep_alive: bool,
    consumed: usize,
    finished: bool,
}

impl Response {
    fn header(&self, name: &str) -> Option<&str> {
        crate::vendor::rack::header(&self.headers, name)
    }

    pub fn content_length(&self) -> Option<usize> {
        self.header("content-length")?.trim().parse().ok()
    }

    pub fn mime_type(&self) -> Option<String> {
        let value = self.header("content-type")?;
        let media = value.split(';').next().unwrap_or_default().trim();
        media.contains('/').then(|| media.to_ascii_lowercase())
    }

    pub fn content_type_header(&self) -> Option<&str> {
        self.header("content-type")
    }

    pub fn charset(&self) -> Option<&str> {
        let content_type = self.header("content-type")?;
        content_type.split(';').skip(1).find_map(|parameter| {
            let (name, value) = parameter.split_once('=')?;
            name.trim()
                .eq_ignore_ascii_case("charset")
                .then(|| value.trim().trim_matches('"'))
        })
    }

    pub fn location(&self) -> Option<&str> {
        self.header("location")
    }

    pub fn truncated_body(&mut self, limit: usize) -> Result<Vec<u8>, Error> {
        let raw = self.read_framed(limit)?;
        if !self.gzip {
            return Ok(raw);
        }
        let mut out = Vec::new();
        let mut decoder = flate2::read::MultiGzDecoder::new(&raw[..]);
        let _ = decoder.read_to_end(&mut out);
        Ok(out)
    }

    pub fn body_with_limit(&mut self, limit: usize) -> Result<Vec<u8>, Error> {
        require_limit_not_exceeded(self.content_length(), limit)?;
        let contents = self.truncated_body(limit)?;
        if contents.len() > limit {
            return Err(Error::BodySizeExceeded { limit });
        }
        Ok(contents)
    }

    pub fn finished_request(&self) -> bool {
        self.finished
    }

    pub fn keep_alive(&self) -> bool {
        self.keep_alive
    }

    fn read_framed(&mut self, limit: usize) -> Result<Vec<u8>, Error> {
        let mut out = Vec::new();
        if self.finished {
            return Ok(out);
        }
        match self.framing {
            Framing::Length(length) => {
                while self.consumed < length && out.len() <= limit {
                    let want = (length - self.consumed).min(16_384);
                    let mut chunk = vec![0u8; want];
                    let read = self.read_some(&mut chunk)?;
                    if read == 0 {
                        break;
                    }
                    chunk.truncate(read);
                    self.consumed += read;
                    out.extend_from_slice(&chunk);
                }
                if self.consumed >= length {
                    self.finished = true;
                }
            }
            Framing::UntilClose => {
                let mut chunk = [0u8; 16_384];
                while out.len() <= limit {
                    let read = self.read_some(&mut chunk)?;
                    if read == 0 {
                        self.finished = true;
                        break;
                    }
                    self.consumed += read;
                    out.extend_from_slice(&chunk[..read]);
                }
            }
            Framing::Chunked => loop {
                let size = self.read_chunk_size()?;
                if size == 0 {
                    loop {
                        let line = self.read_line()?;
                        if line.trim().is_empty() {
                            break;
                        }
                    }
                    self.finished = true;
                    break;
                }
                let mut chunk = vec![0u8; size];
                let mut filled = 0usize;
                while filled < size {
                    let read = self.read_some(&mut chunk[filled..])?;
                    if read == 0 {
                        break;
                    }
                    filled += read;
                }
                chunk.truncate(filled);
                out.extend_from_slice(&chunk);
                let _ = self.read_line()?;
                if out.len() > limit {
                    break;
                }
            },
        }
        Ok(out)
    }

    fn read_some(&mut self, buf: &mut [u8]) -> Result<usize, Error> {
        let wait = self
            .deadline
            .wait_for(monotonic_seconds(), READ_TIMEOUT_SECONDS)?;
        self.reader
            .get_ref()
            .tcp()
            .set_read_timeout(Some(Duration::from_secs(wait.max(1))))
            .map_err(|error| Error::Transport(TransportError::Io(error.to_string())))?;
        match self.reader.read(buf) {
            Ok(read) => Ok(read),
            Err(error) if is_timeout(&error) => Err(Error::ReadTimeout),
            Err(error) => Err(Error::Transport(TransportError::Io(error.to_string()))),
        }
    }

    fn read_line(&mut self) -> Result<String, Error> {
        let wait = self
            .deadline
            .wait_for(monotonic_seconds(), READ_TIMEOUT_SECONDS)?;
        self.reader
            .get_ref()
            .tcp()
            .set_read_timeout(Some(Duration::from_secs(wait.max(1))))
            .map_err(|error| Error::Transport(TransportError::Io(error.to_string())))?;
        let mut line = String::new();
        match self.reader.read_line(&mut line) {
            Ok(_) => Ok(line),
            Err(error) if is_timeout(&error) => Err(Error::ReadTimeout),
            Err(error) => Err(Error::Transport(TransportError::Io(error.to_string()))),
        }
    }

    fn read_chunk_size(&mut self) -> Result<usize, Error> {
        let line = self.read_line()?;
        let hex = line.trim().split(';').next().unwrap_or("").trim();
        usize::from_str_radix(hex, 16).map_err(|_| {
            Error::Transport(TransportError::MalformedResponse(format!(
                "bad chunk size {hex:?}"
            )))
        })
    }
}

fn is_timeout(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
    )
}

fn monotonic_seconds() -> u64 {
    use std::sync::OnceLock;
    use std::time::Instant;
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs()
}

#[derive(Debug, Clone)]
pub struct Environment {
    pub user_agent: String,
    pub transport: Transport,
    pub exceptions: Vec<Cidr>,
}

#[derive(Debug)]
pub enum EnvironmentError {
    Proxy(crate::config::http_client_proxy::Error),
    PrivateAddressException(crate::vendor::cidr::ParseError),
}

impl std::fmt::Display for EnvironmentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EnvironmentError::Proxy(error) => error.fmt(f),
            EnvironmentError::PrivateAddressException(error) => {
                write!(
                    f,
                    "invalid address in ALLOWED_PRIVATE_ADDRESSES: {}",
                    error.0
                )
            }
        }
    }
}

impl std::error::Error for EnvironmentError {}

impl Environment {
    pub fn resolve(
        env: &crate::config::Env,
        rails_env: RailsEnv,
    ) -> Result<Self, EnvironmentError> {
        let hosts = crate::config::Hosts::resolve(env, rails_env);
        Ok(Self {
            user_agent: crate::support::mastodon::version::user_agent(
                env,
                &hosts.web_domain,
                hosts.use_https,
            ),
            transport: crate::config::http_client_proxy::resolve(env)
                .map_err(EnvironmentError::Proxy)?,
            exceptions: crate::config::allowed_private_addresses::resolve(env)
                .map_err(EnvironmentError::PrivateAddressException)?,
        })
    }

    pub fn from_process() -> Result<Self, EnvironmentError> {
        let env = crate::config::env::process();
        let rails_env = RailsEnv::from_env(env);
        Self::resolve(env, rails_env)
    }
}

pub const HTTP_RB_USER_AGENT: &str = "http.rb/5.3.1";

/// The `signature` and `signature-input` headers of an RFC 9421 signed request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rfc9421Signature {
    pub signature: String,
    pub signature_input: String,
}

/// The signing keypair of `Request#on_behalf_of`, as the two http.rb features use it.
pub trait RequestSigning: Send + Sync {
    /// `CavageSignatureFeature#wrap_request`: the `Signature` header over `covered`.
    fn cavage(&self, covered: &[(String, String)], verb: &str, url: &str)
        -> Result<String, String>;

    /// `Linzer::HTTP::SignatureFeature#wrap_request`: signs `components` of the request.
    fn rfc9421(
        &self,
        headers: &[(String, String)],
        verb: &str,
        url: &str,
        components: &[&str],
    ) -> Result<Rfc9421Signature, String>;
}

pub type RequestSigner = std::sync::Arc<dyn RequestSigning>;

/// How one attempt of `Request#perform` signs each of its hops.
#[derive(Clone, Copy)]
enum Signing<'a> {
    Unsigned,
    Cavage(Signer<'a>, &'a [String]),
    Rfc9421(Signer<'a>, &'a [&'a str]),
}

pub type Signer<'a> = &'a RequestSigner;

pub struct PreparedRequest {
    verb: String,
    url: String,
    headers: Headers,
    body: Option<Vec<u8>>,
    transport: Transport,
    exceptions: Vec<Cidr>,
    allow_local: bool,
    follow: bool,
}

impl PreparedRequest {
    pub fn new(
        verb: &str,
        url: &str,
        date: &str,
        body: Option<Vec<u8>>,
        environment: &Environment,
    ) -> Result<Self, Error> {
        let Environment {
            user_agent,
            transport,
            exceptions,
            ..
        } = environment.clone();
        let wire = wire_url(url)?;
        let parsed = Uri::parse_str(&wire).map_err(Error::Uri)?;
        let host = parsed
            .host()
            .ok_or_else(|| Error::Transport(TransportError::NoAddress(wire.clone())))?
            .to_owned();

        if transport.blocks_hidden_service(&host) {
            return Err(Error::HiddenServiceBlocked);
        }

        let headers = Headers::common(&user_agent, &host, date, verb);
        Ok(Self {
            verb: verb.to_owned(),
            url: wire,
            headers,
            body,
            transport,
            exceptions,
            allow_local: false,
            follow: true,
        })
    }

    pub fn raw(
        verb: &str,
        url: &str,
        request_headers: &[(String, String)],
        body: Option<Vec<u8>>,
        environment: &Environment,
    ) -> Result<Self, Error> {
        let Environment {
            transport,
            exceptions,
            ..
        } = environment.clone();
        let wire = wire_url(url)?;
        let parsed = Uri::parse_str(&wire).map_err(Error::Uri)?;
        let host = parsed
            .host()
            .ok_or_else(|| Error::Transport(TransportError::NoAddress(wire.clone())))?
            .to_owned();

        if transport.blocks_hidden_service(&host) {
            return Err(Error::HiddenServiceBlocked);
        }

        let mut headers = Headers(Vec::new());
        for (name, value) in request_headers {
            headers.add(name, value);
        }
        if headers
            .0
            .iter()
            .all(|(name, _)| !name.eq_ignore_ascii_case("host"))
        {
            let authority = match parsed.port_number() {
                Some(port) => format!("{host}:{port}"),
                None => host.clone(),
            };
            headers.add("Host", &authority);
        }
        if headers
            .0
            .iter()
            .all(|(name, _)| !name.eq_ignore_ascii_case("user-agent"))
        {
            headers.add("User-Agent", HTTP_RB_USER_AGENT);
        }

        Ok(Self {
            verb: verb.to_owned(),
            url: wire,
            headers,
            body,
            transport,
            exceptions,
            allow_local: false,
            follow: true,
        })
    }

    pub fn perform_once(&self, client: &mut HttpClient) -> Result<Response, Error> {
        let mut response = self.send(
            client,
            &self.verb,
            &self.url,
            &self.headers,
            self.body.as_deref(),
        )?;
        response.url.clone_from(&self.url);
        Ok(response)
    }

    pub fn allow_local(&mut self) -> &mut Self {
        self.allow_local = true;
        self
    }

    pub fn no_follow(&mut self) -> &mut Self {
        self.follow = false;
        self
    }

    pub fn add_headers(&mut self, name: &str, value: &str) -> &mut Self {
        self.headers.add(name, value);
        self
    }

    pub fn headers(&self) -> &Headers {
        &self.headers
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn perform(&self, sign: Option<Signer<'_>>) -> Result<Response, Error> {
        self.perform_in(&mut HttpClient::one_shot(), sign)
    }

    pub fn perform_with<R>(
        &self,
        client: &mut HttpClient,
        sign: Option<Signer<'_>>,
        block: impl FnOnce(&mut Response) -> R,
    ) -> Result<R, Error> {
        let mut response = self.perform_in(client, sign)?;
        let value = block(&mut response);
        if client.is_persistent() && !response.finished_request() {
            let _ = response.truncated_body(DEFAULT_BODY_LIMIT);
        }
        client.settle(response);
        Ok(value)
    }

    /// `Request#perform`: draft-cavage signed first, then, when a signed request is answered
    /// with 400 or 401, knocked again from the start with an RFC 9421 signature.
    pub fn perform_in(
        &self,
        client: &mut HttpClient,
        sign: Option<Signer<'_>>,
    ) -> Result<Response, Error> {
        // `perform_cavage_signed_request`
        let mut headers = self.headers.clone();
        if let Some(body) = &self.body {
            headers.add("Digest", &digest_header(body));
        }
        let covered = headers.cavage_covered_names();
        let signing = sign.map_or(Signing::Unsigned, |sign| Signing::Cavage(sign, &covered));
        let mut response = self.follow(client, headers, signing)?;

        let Some(sign) = sign else {
            return Ok(response);
        };
        if !matches!(response.code, 400 | 401) {
            return Ok(response);
        }
        if client.is_persistent() && !response.finished_request() {
            let _ = response.truncated_body(DEFAULT_BODY_LIMIT);
        }
        client.settle(response);

        // `perform_rfc9421_signed_request`
        let mut headers = self.headers.clone();
        if let Some(body) = &self.body {
            headers.add("content-digest", &content_digest_header(body));
        }
        let components: &[&str] = if self.body.is_some() {
            &["@method", "@target-uri", "content-digest"]
        } else {
            &["@method", "@target-uri"]
        };
        self.follow(client, headers, Signing::Rfc9421(sign, components))
    }

    /// `HTTP::Client#request` with `follow: { max_hops: 3 }`: every hop goes through the
    /// signing feature again, over the headers carried from the previous one.
    fn follow(
        &self,
        client: &mut HttpClient,
        mut headers: Headers,
        signing: Signing<'_>,
    ) -> Result<Response, Error> {
        let mut url = self.url.clone();
        let mut verb = self.verb.clone();
        let mut body = self.body.clone();
        let mut visited: Vec<String> = Vec::new();

        loop {
            let signed = match signing {
                Signing::Unsigned => headers.clone(),
                Signing::Cavage(sign, covered) => {
                    let signature = sign
                        .cavage(&headers.slice(covered), &verb, &url)
                        .map_err(Error::Signing)?;
                    let mut signed = headers.clone();
                    signed.add("Signature", &signature);
                    signed
                }
                Signing::Rfc9421(sign, components) => {
                    let signature = sign
                        .rfc9421(headers.as_slice(), &verb, &url, components)
                        .map_err(Error::Signing)?;
                    let mut signed = headers.clone();
                    signed.add("signature", &signature.signature);
                    signed.add("signature-input", &signature.signature_input);
                    signed
                }
            };

            let mut response = self.send(client, &verb, &url, &signed, body.as_deref())?;
            response.url.clone_from(&url);

            if !self.follow || !REDIRECT_CODES.contains(&response.code) {
                return Ok(response);
            }

            visited.push(format!("{verb} {url}"));
            if MAX_REDIRECT_HOPS >= 1 && MAX_REDIRECT_HOPS < visited.len() {
                return Err(Error::Transport(TransportError::TooManyRedirects));
            }
            let last = visited.last().cloned().unwrap_or_default();
            if visited.iter().filter(|entry| **entry == last).count() >= 2 {
                return Err(Error::Transport(TransportError::EndlessRedirect));
            }

            let location = response.location().map(str::to_owned).ok_or_else(|| {
                Error::Transport(TransportError::RedirectState(
                    "no Location header in redirect".into(),
                ))
            })?;
            let _ = response.truncated_body(DEFAULT_BODY_LIMIT);
            let code = response.code;
            client.settle(response);

            if UNSAFE_VERBS.contains(&verb.as_str()) && STRICT_SENSITIVE_CODES.contains(&code) {
                return Err(Error::Transport(TransportError::RedirectState(format!(
                    "can't follow {code} redirect"
                ))));
            }
            if code == 303 && !SEE_OTHER_ALLOWED_VERBS.contains(&verb.as_str()) {
                verb = "get".to_owned();
            }

            url = resolve_location(&url, &location)?;
            let host = Uri::parse_str(&url)
                .map_err(Error::Uri)?
                .host()
                .ok_or_else(|| Error::Transport(TransportError::NoAddress(url.clone())))?
                .to_owned();

            headers.add("Host", &host);
            if verb == "get" {
                body = None;
            }
        }
    }

    fn send(
        &self,
        client: &mut HttpClient,
        verb: &str,
        url: &str,
        headers: &Headers,
        body: Option<&[u8]>,
    ) -> Result<Response, Error> {
        let span = tracing::info_span!(
            "http.client",
            otel.kind = "client",
            otel.name = format!("{} {}", verb.to_uppercase(), url),
            http.request.method = verb.to_uppercase(),
            url.full = url
        );
        let _entered = span.enter();
        let mut headers = headers.clone();
        inject_context(&mut headers);
        let started = Instant::now();
        tracing::debug!(
            method = verb.to_uppercase(),
            url,
            body_bytes = body.map_or(0, <[u8]>::len),
            "outbound request"
        );
        let parsed = Uri::parse_str(url).map_err(Error::Uri)?;
        let scheme = parsed.scheme().unwrap_or_default().to_owned();
        let host = parsed
            .host()
            .ok_or_else(|| Error::Transport(TransportError::NoAddress(url.to_owned())))?
            .to_owned();
        let tls = match scheme.as_str() {
            "https" => true,
            "http" => false,
            other => {
                return Err(Error::Transport(TransportError::UnsupportedScheme(
                    other.to_owned(),
                )));
            }
        };
        let port = parsed.port_number().unwrap_or(if tls { 443 } else { 80 }) as u16;

        if let Some(site) = client.persistent_site() {
            let origin = parsed.normalized_site().unwrap_or_default();
            if origin != site {
                return Err(Error::Transport(TransportError::PersistenceState(format!(
                    "Persistence is enabled for {site}, but we got {origin}"
                ))));
            }
        }

        let endpoint = Endpoint {
            host: host.clone(),
            port,
            tls,
        };
        let reused = client.checkout(&endpoint);
        let mut stream = match reused {
            Some(reader) => reader,
            None => BufReader::new(self.connect(&host, port, tls)?),
        };

        let proxy = self.transport.proxy_for(&host);
        let forwarding = proxy.is_some() && !tls;

        let mut target = if forwarding {
            let mut absolute = parsed.clone();
            absolute.set_fragment(None);
            absolute.to_s()
        } else {
            let mut target = parsed.path().to_owned();
            if target.is_empty() {
                target.push('/');
            }
            if let Some(query) = parsed.query() {
                target.push('?');
                target.push_str(query);
            }
            target
        };
        if target.is_empty() {
            target.push('/');
        }

        let mut head = format!("{} {target} HTTP/1.1\r\n", verb.to_uppercase());
        for (name, value) in headers.as_slice() {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        if forwarding {
            if let Some(authorization) = proxy.and_then(Proxy::authorization) {
                head.push_str(&format!("Proxy-Authorization: {authorization}\r\n"));
            }
        }
        head.push_str(&format!(
            "Content-Length: {}\r\n",
            body.map_or(0, <[u8]>::len)
        ));
        head.push_str(if client.is_persistent() {
            "Connection: Keep-Alive\r\n\r\n"
        } else {
            "Connection: close\r\n\r\n"
        });

        let socket = stream.get_mut();
        socket
            .write_all(head.as_bytes())
            .and_then(|()| socket.write_all(body.unwrap_or_default()))
            .and_then(|()| socket.flush())
            .map_err(|error| Error::Transport(TransportError::Io(error.to_string())))?;

        let response = read_head(stream, endpoint, verb);
        match &response {
            Ok(response) => tracing::debug!(
                method = verb.to_uppercase(),
                url,
                status = response.code,
                duration_ms = started.elapsed().as_secs_f64() * 1000.0,
                "outbound response"
            ),
            Err(error) => tracing::debug!(
                method = verb.to_uppercase(),
                url,
                error = error.message(),
                duration_ms = started.elapsed().as_secs_f64() * 1000.0,
                "outbound response"
            ),
        }
        response
    }

    fn connect(&self, host: &str, port: u16, tls: bool) -> Result<Stream, Error> {
        let proxy = self.transport.proxy_for(host);
        let dial_host = proxy.map_or(host, |proxy| proxy.address.as_str());
        let dial_port = proxy.map_or(port, |proxy| proxy.port);

        let resolved = resolve(dial_host, dial_port)?;
        let ordered = ordered_addresses(&resolved.iter().map(SocketAddr::ip).collect::<Vec<_>>());
        if ordered.is_empty() {
            return Err(Error::Transport(TransportError::NoAddress(
                dial_host.to_owned(),
            )));
        }

        let mut last: Option<Error> = None;
        for address in ordered {
            if proxy.is_some() || self.allow_local {
                check_private_address_via_proxy()?;
            } else {
                check_private_address(address, host, &self.exceptions)?;
            }

            let target = SocketAddr::new(address, dial_port);
            match TcpStream::connect_timeout(&target, Duration::from_secs(CONNECT_TIMEOUT_SECONDS))
            {
                Ok(socket) => {
                    socket.set_nodelay(true).ok();
                    socket
                        .set_write_timeout(Some(Duration::from_secs(WRITE_TIMEOUT_SECONDS)))
                        .ok();
                    return if tls {
                        if let Some(proxy) = proxy {
                            tunnel(&socket, proxy, host, port)?;
                        }
                        let connector = crate::support::tls::connector().map_err(|error| {
                            Error::Transport(TransportError::Tls(error.to_string()))
                        })?;
                        let stream = connector.connect(host, socket).map_err(|error| {
                            Error::Transport(TransportError::Tls(error.to_string()))
                        })?;
                        Ok(Stream::Tls(Box::new(stream)))
                    } else {
                        Ok(Stream::Plain(socket))
                    };
                }
                Err(error) if is_timeout(&error) => {
                    last = Some(Error::Transport(TransportError::ConnectTimeout));
                }
                Err(error) => {
                    last = Some(Error::Transport(TransportError::ConnectFailed(
                        error.to_string(),
                    )));
                }
            }
        }
        Err(last.unwrap_or(Error::Transport(TransportError::NoAddress(
            dial_host.to_owned(),
        ))))
    }
}

fn inject_context(headers: &mut Headers) {
    use tracing_opentelemetry::OpenTelemetrySpanExt;

    let context = tracing::Span::current().context();
    opentelemetry::global::get_text_map_propagator(|propagator| {
        propagator.inject_context(&context, headers);
    });
}

fn tunnel(socket: &TcpStream, proxy: &Proxy, host: &str, port: u16) -> Result<(), Error> {
    let authority = format!("{host}:{port}");
    let mut head = format!("CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\n");
    if let Some(authorization) = proxy.authorization() {
        head.push_str(&format!("Proxy-Authorization: {authorization}\r\n"));
    }
    head.push_str("\r\n");

    let mut writer = socket;
    writer
        .write_all(head.as_bytes())
        .and_then(|()| writer.flush())
        .map_err(|error| Error::Transport(TransportError::Io(error.to_string())))?;

    let mut reader = BufReader::new(socket);
    let mut status = String::new();
    reader
        .read_line(&mut status)
        .map_err(|error| Error::Transport(TransportError::Io(error.to_string())))?;

    let code = status
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| {
            Error::Transport(TransportError::ConnectFailed(format!(
                "malformed proxy response: {}",
                status.trim_end()
            )))
        })?;

    loop {
        let mut line = String::new();
        let read = reader
            .read_line(&mut line)
            .map_err(|error| Error::Transport(TransportError::Io(error.to_string())))?;
        if read == 0 || line == "\r\n" || line == "\n" {
            break;
        }
    }

    if (200..300).contains(&code) {
        Ok(())
    } else {
        Err(Error::Transport(TransportError::ConnectFailed(format!(
            "proxy refused CONNECT with {code}"
        ))))
    }
}

fn resolve(host: &str, port: u16) -> Result<Vec<SocketAddr>, Error> {
    if let Ok(address) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
        return Ok(vec![SocketAddr::new(address, port)]);
    }
    match (host, port).to_socket_addrs() {
        Ok(addresses) => Ok(addresses.collect()),
        Err(_) => Err(Error::Transport(TransportError::NoAddress(host.to_owned()))),
    }
}

fn resolve_location(current: &str, location: &str) -> Result<String, Error> {
    let base = Uri::parse_str(current).map_err(Error::Uri)?;
    let reference = Uri::parse_str(location).map_err(Error::Uri)?;
    Ok(base.join(&reference).map_err(Error::Uri)?.to_s())
}

fn read_head(
    mut reader: BufReader<Stream>,
    endpoint: Endpoint,
    verb: &str,
) -> Result<Response, Error> {
    let mut deadline = ReadDeadline::new(READ_DEADLINE_SECONDS);
    let _ = deadline.remaining(monotonic_seconds())?;

    let mut status_line = String::new();
    let read = reader
        .read_line(&mut status_line)
        .map_err(|error| Error::Transport(TransportError::Io(error.to_string())))?;
    if read == 0 {
        return Err(Error::Transport(TransportError::Io(
            "Could not read response".to_owned(),
        )));
    }
    let version = status_line
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    let code: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| {
            Error::Transport(TransportError::MalformedResponse(format!(
                "bad status line {status_line:?}"
            )))
        })?;

    let mut headers: Vec<(String, String)> = Vec::new();
    loop {
        let mut line = String::new();
        let read = reader
            .read_line(&mut line)
            .map_err(|error| Error::Transport(TransportError::Io(error.to_string())))?;
        if read == 0 || line.trim_end_matches(['\r', '\n']).is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.push((name.trim().to_owned(), value.trim().to_owned()));
        }
    }

    let lookup = |name: &str| crate::vendor::rack::header(&headers, name);
    let bodyless = verb.eq_ignore_ascii_case("head")
        || code == 204
        || code == 304
        || (100..200).contains(&code);
    let framing = if bodyless {
        Framing::Length(0)
    } else if lookup("transfer-encoding")
        .is_some_and(|value| value.to_ascii_lowercase().contains("chunked"))
    {
        Framing::Chunked
    } else {
        match lookup("content-length").and_then(|value| value.trim().parse::<usize>().ok()) {
            Some(length) => Framing::Length(length),
            None => Framing::UntilClose,
        }
    };
    let gzip = lookup("content-encoding").is_some_and(|value| value.eq_ignore_ascii_case("gzip"));
    let connection = lookup("connection")
        .unwrap_or_default()
        .to_ascii_lowercase();
    let keep_alive = if connection.split(',').any(|token| token.trim() == "close") {
        false
    } else if version == "HTTP/1.0" {
        connection
            .split(',')
            .any(|token| token.trim() == "keep-alive")
    } else {
        !matches!(framing, Framing::UntilClose)
    };

    Ok(Response {
        code,
        url: String::new(),
        headers,
        framing,
        gzip,
        reader,
        deadline,
        endpoint,
        keep_alive,
        consumed: 0,
        finished: matches!(framing, Framing::Length(0)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wire_url_rebuilds_the_query_without_amp_or_semicolon() {
        assert_eq!(
            wire_url("https://example.com/?a=1;b=2").unwrap(),
            "https://example.com/?a=1%3Bb=2"
        );
        assert_eq!(
            wire_url("https://example.com/?a=1&b=2").unwrap(),
            "https://example.com/?a=1&b=2"
        );
    }

    #[test]
    fn preserved_encodings_are_upcased_and_other_triplets_kept() {
        // Addressable 2.10 keeps every triplet when `%` is left encoded, so a double encoding
        // stays double.
        for (input, expected) in [
            ("%2b", "%2B"),
            ("%2B", "%2B"),
            ("%252b", "%252b"),
            ("%25", "%25"),
            ("%", "%25"),
        ] {
            assert_eq!(
                wire_url(&format!("https://example.com/?a={input}")).unwrap(),
                format!("https://example.com/?a={expected}"),
                "{input}"
            );
        }
    }

    #[test]
    fn a_lone_question_mark_is_dropped_but_a_lone_amp_is_not() {
        assert_eq!(
            wire_url("https://example.com/?").unwrap(),
            "https://example.com/"
        );
        assert_eq!(
            wire_url("https://example.com/?&").unwrap(),
            "https://example.com/?&"
        );
    }

    #[test]
    fn a_blank_url_is_an_argument_error() {
        assert_eq!(wire_url(""), Err(Error::BlankUrl));
        assert_eq!(wire_url("   "), Err(Error::BlankUrl));
    }

    #[test]
    fn valid_url_is_http_schemes_with_a_host() {
        assert!(is_valid_url("https://example.com"));
        assert!(is_valid_url("http://example.com/x"));
        assert!(!is_valid_url("ftp://example.com/x"));
        assert!(!is_valid_url("javascript:alert(1)"));
        assert!(!is_valid_url("example.com"));
        assert!(!is_valid_url(""));
    }

    #[test]
    fn head_requests_do_not_advertise_gzip_and_digests_cover_the_body() {
        let get = Headers::common("ua", "example.com", "date", "get");
        assert_eq!(get.get("Accept-Encoding"), Some("gzip"));
        assert_eq!(get.get("Digest"), None);

        let head = Headers::common("ua", "example.com", "date", "head");
        assert_eq!(head.get("Accept-Encoding"), None);

        assert_eq!(
            digest_header(b""),
            "SHA-256=47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU="
        );
        assert_eq!(
            content_digest_header(b""),
            "sha-256=:47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=:"
        );
    }

    #[test]
    fn the_cavage_signature_covers_the_named_headers_in_their_order() {
        let mut headers = Headers::common("ua", "example.com", "date", "post");
        headers.add("Accept", "application/activity+json");
        headers.add("Digest", "SHA-256=x");
        let covered = headers.cavage_covered_names();
        assert_eq!(covered, ["Host", "Date", "Digest"]);

        // A redirect resets Host in place and keeps the rest; a lost header is skipped.
        headers.add("Host", "elsewhere.example");
        let mut lost = covered.clone();
        lost.push("Content-Type".to_owned());
        assert_eq!(
            headers.slice(&lost),
            [
                ("Host".to_owned(), "elsewhere.example".to_owned()),
                ("Date".to_owned(), "date".to_owned()),
                ("Digest".to_owned(), "SHA-256=x".to_owned()),
            ]
        );
    }

    #[test]
    fn hidden_services_are_recognised_by_suffix() {
        assert!(is_hidden_service("example.onion"));
        assert!(is_hidden_service("sub.example.onion"));
        assert!(is_hidden_service("example.i2p"));
        assert!(!is_hidden_service("example.onion.example"));
        assert!(!is_hidden_service("example.com"));
    }

    #[test]
    fn the_hidden_proxy_only_wins_when_configured() {
        let tor = Proxy {
            address: "tor.example".into(),
            port: 9050,
            username: None,
            password: None,
        };
        let http = Proxy {
            address: "proxy.example".into(),
            port: 3128,
            username: None,
            password: None,
        };

        let both = Transport {
            access_to_hidden_service: true,
            proxy: Some(http.clone()),
            hidden_proxy: Some(tor.clone()),
        };
        assert_eq!(both.proxy_for("example.onion"), Some(&tor));
        assert_eq!(both.proxy_for("example.com"), Some(&http));

        let only_http = Transport {
            access_to_hidden_service: true,
            proxy: Some(http.clone()),
            hidden_proxy: None,
        };
        assert_eq!(only_http.proxy_for("example.onion"), Some(&http));

        let only_tor = Transport {
            access_to_hidden_service: true,
            proxy: None,
            hidden_proxy: Some(tor),
        };
        assert!(!only_tor.use_proxy("example.com"));
    }

    #[test]
    fn hidden_services_are_blocked_unless_access_is_configured() {
        let closed = Transport::default();
        assert!(closed.blocks_hidden_service("example.onion"));
        assert!(!closed.blocks_hidden_service("example.com"));

        let open = Transport {
            access_to_hidden_service: true,
            ..Transport::default()
        };
        assert!(!open.blocks_hidden_service("example.onion"));
    }

    #[test]
    fn at_most_two_addresses_per_family_are_tried_ipv6_first() {
        let resolved: Vec<IpAddr> = [
            "1.1.1.1", "2.2.2.2", "3.3.3.3", "2606::1", "2606::2", "2606::3",
        ]
        .iter()
        .map(|address| address.parse().unwrap())
        .collect();
        let ordered: Vec<String> = ordered_addresses(&resolved)
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(ordered, ["2606::1", "2606::2", "1.1.1.1", "2.2.2.2"]);
    }

    #[test]
    fn the_ssrf_gate_rejects_private_addresses_unless_excepted() {
        let loopback: IpAddr = "127.0.0.1".parse().unwrap();
        assert_eq!(
            check_private_address(loopback, "example.com", &[]),
            Err(Error::PrivateNetworkAddress("example.com".into()))
        );
        let exception = Cidr::parse("127.0.0.0/8").unwrap();
        assert!(check_private_address(loopback, "example.com", &[exception]).is_ok());
    }

    #[test]
    fn the_read_deadline_is_cumulative_and_resettable() {
        let mut deadline = ReadDeadline::new(30);
        assert_eq!(deadline.remaining(1_000), Ok(30));
        assert_eq!(deadline.remaining(1_020), Ok(10));
        assert_eq!(deadline.wait_for(1_020, 10), Ok(10));
        assert_eq!(deadline.wait_for(1_025, 10), Ok(5));
        assert_eq!(deadline.remaining(1_030), Err(Error::ReadTimeout));

        deadline.reset();
        assert_eq!(deadline.remaining(1_030), Ok(30));
    }

    #[test]
    fn the_body_cap_is_enforced_only_by_body_with_limit() {
        let chunks = || vec![b"aaaa".to_vec(), b"bbbb".to_vec(), b"cccc".to_vec()];
        assert_eq!(truncated_body(chunks(), 6), b"aaaabbbb".to_vec());
        assert_eq!(
            body_with_limit(chunks(), None, 6),
            Err(Error::BodySizeExceeded { limit: 6 })
        );
        assert_eq!(
            body_with_limit(chunks(), None, 12).unwrap(),
            b"aaaabbbbcccc"
        );
    }

    #[test]
    fn content_length_is_checked_first() {
        assert_eq!(
            body_with_limit(vec![b"x".to_vec()], Some(99), 16),
            Err(Error::ContentLengthExceeded {
                content_length: 99,
                limit: 16
            })
        );
        assert_eq!(
            body_with_limit(vec![b"x".to_vec()], Some(16), 16).unwrap(),
            b"x"
        );
    }
}
