use std::fmt;
use std::future::Future;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use futures_util::task::AtomicWaker;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, ReadBuf};

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DeadlineKind {
    FirstData,
    Active,
    Persistent,
}

#[derive(Debug)]
struct DeadlineState {
    active_requests: usize,
    deadline: Option<tokio::time::Instant>,
    generation: u64,
    #[cfg(test)]
    duration: Duration,
    #[cfg(test)]
    kind: DeadlineKind,
}

struct ConnectionActivity {
    persistent_timeout: Duration,
    state: Mutex<DeadlineState>,
    waker: AtomicWaker,
}

#[derive(Clone)]
pub struct ConnectionInfo {
    address: SocketAddr,
    activity: Arc<ConnectionActivity>,
}

pub struct RequestActivity {
    activity: Option<Arc<ConnectionActivity>>,
}

pub struct RuntimeStream<I> {
    activity: Arc<ConnectionActivity>,
    deadline_active: bool,
    generation: u64,
    inner: I,
    sleep: Pin<Box<tokio::time::Sleep>>,
}

pub struct ProxyStream<I> {
    prefix: Vec<u8>,
    position: usize,
    stream: I,
}

type TcpConnection = (
    RuntimeStream<ProxyStream<tokio::net::TcpStream>>,
    ConnectionInfo,
);

pub struct ProxyProtocolTcpListener {
    listeners: Vec<tokio::net::TcpListener>,
    enabled: bool,
    persistent_timeout: Duration,
    inspections: Arc<tokio::sync::Semaphore>,
    sender: tokio::sync::mpsc::Sender<TcpConnection>,
    receiver: tokio::sync::mpsc::Receiver<TcpConnection>,
}

#[cfg(unix)]
type UnixConnection = (
    RuntimeStream<ProxyStream<tokio::net::UnixStream>>,
    ConnectionInfo,
);

#[cfg(unix)]
pub struct ProxyProtocolUnixListener {
    listener: tokio::net::UnixListener,
    enabled: bool,
    persistent_timeout: Duration,
    inspections: Arc<tokio::sync::Semaphore>,
    sender: tokio::sync::mpsc::Sender<UnixConnection>,
    receiver: tokio::sync::mpsc::Receiver<UnixConnection>,
}

impl ConnectionActivity {
    fn new(persistent_timeout: Duration) -> Arc<Self> {
        let first_data_timeout = crate::config::puma::first_data_timeout();
        Arc::new(Self {
            persistent_timeout,
            state: Mutex::new(DeadlineState {
                active_requests: 0,
                deadline: Some(tokio::time::Instant::now() + first_data_timeout),
                generation: 0,
                #[cfg(test)]
                duration: first_data_timeout,
                #[cfg(test)]
                kind: DeadlineKind::FirstData,
            }),
            waker: AtomicWaker::new(),
        })
    }

    fn begin_request(self: &Arc<Self>) -> RequestActivity {
        {
            let mut state = self.state.lock().expect("connection timing lock");
            state.active_requests = state.active_requests.saturating_add(1);
            state.deadline = None;
            state.generation = state.generation.wrapping_add(1);
            #[cfg(test)]
            {
                state.duration = Duration::ZERO;
                state.kind = DeadlineKind::Active;
            }
        }
        self.waker.wake();
        RequestActivity {
            activity: Some(self.clone()),
        }
    }

    fn finish_request(&self) {
        {
            let mut state = self.state.lock().expect("connection timing lock");
            state.active_requests = state.active_requests.saturating_sub(1);
            if state.active_requests == 0 {
                state.deadline = Some(tokio::time::Instant::now() + self.persistent_timeout);
                state.generation = state.generation.wrapping_add(1);
                #[cfg(test)]
                {
                    state.duration = self.persistent_timeout;
                    state.kind = DeadlineKind::Persistent;
                }
            }
        }
        self.waker.wake();
    }

    fn data_received(&self) {
        {
            let mut state = self.state.lock().expect("connection timing lock");
            if state.active_requests != 0 {
                return;
            }
            let first_data_timeout = crate::config::puma::first_data_timeout();
            state.deadline = Some(tokio::time::Instant::now() + first_data_timeout);
            state.generation = state.generation.wrapping_add(1);
            #[cfg(test)]
            {
                state.duration = first_data_timeout;
                state.kind = DeadlineKind::FirstData;
            }
        }
        self.waker.wake();
    }

    fn deadline(&self) -> (u64, Option<tokio::time::Instant>) {
        let state = self.state.lock().expect("connection timing lock");
        (state.generation, state.deadline)
    }

    #[cfg(test)]
    fn phase(&self) -> (DeadlineKind, Duration) {
        let state = self.state.lock().expect("connection timing lock");
        (state.kind, state.duration)
    }
}

impl ConnectionInfo {
    fn new(address: SocketAddr, persistent_timeout: Duration) -> Self {
        Self {
            address,
            activity: ConnectionActivity::new(persistent_timeout),
        }
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }

    pub fn begin_request(&self) -> RequestActivity {
        self.activity.begin_request()
    }
}

impl fmt::Debug for ConnectionInfo {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("ConnectionInfo")
            .field(&self.address)
            .finish()
    }
}

impl Drop for RequestActivity {
    fn drop(&mut self) {
        if let Some(activity) = self.activity.take() {
            activity.finish_request();
        }
    }
}

impl<I> RuntimeStream<I> {
    fn new(inner: I, activity: Arc<ConnectionActivity>) -> Self {
        let (generation, deadline) = activity.deadline();
        let deadline_active = deadline.is_some();
        let deadline =
            deadline.unwrap_or_else(|| tokio::time::Instant::now() + Duration::from_secs(86_400));
        Self {
            activity,
            deadline_active,
            generation,
            inner,
            sleep: Box::pin(tokio::time::sleep_until(deadline)),
        }
    }

    fn sync_deadline(&mut self) {
        let (generation, deadline) = self.activity.deadline();
        if generation == self.generation {
            return;
        }
        self.generation = generation;
        self.deadline_active = deadline.is_some();
        if let Some(deadline) = deadline {
            self.sleep.as_mut().reset(deadline);
        }
    }
}

impl<I: AsyncRead + Unpin> AsyncRead for RuntimeStream<I> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.as_mut().get_mut();
        this.activity.waker.register(context.waker());
        this.sync_deadline();
        let filled = buffer.filled().len();
        match Pin::new(&mut this.inner).poll_read(context, buffer) {
            Poll::Ready(Ok(())) => {
                if buffer.filled().len() > filled {
                    this.activity.data_received();
                }
                return Poll::Ready(Ok(()));
            }
            Poll::Ready(Err(error)) => return Poll::Ready(Err(error)),
            Poll::Pending => {}
        }
        this.sync_deadline();
        if this.deadline_active && this.sleep.as_mut().poll(context).is_ready() {
            Poll::Ready(Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "HTTP connection timed out",
            )))
        } else {
            Poll::Pending
        }
    }
}

impl<I: AsyncWrite + Unpin> AsyncWrite for RuntimeStream<I> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(context, buffer)
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(context)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(context)
    }
}

impl<I> ProxyStream<I> {
    fn new(stream: I, prefix: Vec<u8>) -> Self {
        Self {
            prefix,
            position: 0,
            stream,
        }
    }
}

impl<I: AsyncRead + Unpin> AsyncRead for ProxyStream<I> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if self.position < self.prefix.len() {
            let length = buffer
                .remaining()
                .min(self.prefix.len().saturating_sub(self.position));
            let end = self.position + length;
            buffer.put_slice(&self.prefix[self.position..end]);
            self.position = end;
            Poll::Ready(Ok(()))
        } else {
            Pin::new(&mut self.stream).poll_read(context, buffer)
        }
    }
}

impl<I: AsyncWrite + Unpin> AsyncWrite for ProxyStream<I> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(context, buffer)
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(context)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(context)
    }
}

fn wrap_connection<I>(
    stream: ProxyStream<I>,
    address: SocketAddr,
    persistent_timeout: Duration,
) -> (RuntimeStream<ProxyStream<I>>, ConnectionInfo) {
    let info = ConnectionInfo::new(address, persistent_timeout);
    let stream = RuntimeStream::new(stream, info.activity.clone());
    (stream, info)
}

async fn inspect_connection<I>(
    stream: I,
    peer: SocketAddr,
    persistent_timeout: Duration,
) -> io::Result<(RuntimeStream<ProxyStream<I>>, ConnectionInfo)>
where
    I: AsyncRead + AsyncWrite + Unpin,
{
    let (stream, address) = tokio::time::timeout(
        crate::config::puma::first_data_timeout(),
        read_header(stream, peer),
    )
    .await
    .map_err(|_| {
        io::Error::new(
            io::ErrorKind::TimedOut,
            "PROXY protocol connection timed out",
        )
    })??;
    Ok(wrap_connection(stream, address, persistent_timeout))
}

fn log_connection_error(error: io::Error, address: SocketAddr) {
    if error.kind() == io::ErrorKind::TimedOut {
        tracing::warn!(%address, "proxy protocol connection timed out");
    } else {
        tracing::warn!(%error, %address, "invalid proxy protocol connection");
    }
}

impl ProxyProtocolTcpListener {
    pub fn new(
        listener: tokio::net::TcpListener,
        enabled: bool,
        persistent_timeout: Duration,
        inspection_limit: usize,
    ) -> Self {
        Self::from_listeners(
            vec![listener],
            enabled,
            persistent_timeout,
            inspection_limit,
        )
    }

    pub fn from_listeners(
        listeners: Vec<tokio::net::TcpListener>,
        enabled: bool,
        persistent_timeout: Duration,
        inspection_limit: usize,
    ) -> Self {
        assert!(
            !listeners.is_empty(),
            "at least one TCP listener is required"
        );
        assert!(inspection_limit > 0, "inspection limit must be positive");
        let (sender, receiver) = tokio::sync::mpsc::channel(inspection_limit);
        Self {
            listeners,
            enabled,
            persistent_timeout,
            inspections: Arc::new(tokio::sync::Semaphore::new(inspection_limit)),
            sender,
            receiver,
        }
    }
}

async fn accept_tcp(
    listeners: &[tokio::net::TcpListener],
) -> io::Result<(tokio::net::TcpStream, SocketAddr)> {
    std::future::poll_fn(|context| {
        for listener in listeners {
            if let Poll::Ready(result) = listener.poll_accept(context) {
                return Poll::Ready(result);
            }
        }
        Poll::Pending
    })
    .await
}

async fn accept_tcp_with_slot(
    listeners: &[tokio::net::TcpListener],
    enabled: bool,
    inspections: Arc<tokio::sync::Semaphore>,
) -> io::Result<(
    tokio::net::TcpStream,
    SocketAddr,
    Option<tokio::sync::OwnedSemaphorePermit>,
)> {
    let permit = if enabled {
        Some(
            inspections
                .acquire_owned()
                .await
                .expect("inspection semaphore is open"),
        )
    } else {
        None
    };
    let (stream, address) = accept_tcp(listeners).await?;
    Ok((stream, address, permit))
}

impl axum::serve::Listener for ProxyProtocolTcpListener {
    type Io = RuntimeStream<ProxyStream<tokio::net::TcpStream>>;
    type Addr = ConnectionInfo;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        let enabled = self.enabled;
        let persistent_timeout = self.persistent_timeout;
        let inspections = self.inspections.clone();
        let sender = self.sender.clone();
        let listeners = &self.listeners;
        let receiver = &mut self.receiver;
        loop {
            tokio::select! {
                connection = receiver.recv() => {
                    if let Some(connection) = connection {
                        return connection;
                    }
                }
                accepted = accept_tcp_with_slot(
                    listeners,
                    enabled,
                    inspections.clone(),
                ) => {
                    match accepted {
                        Ok((stream, address, permit)) => {
                            if let Err(error) = stream.set_nodelay(true) {
                                tracing::warn!(%error, %address, "tcp nodelay configuration failed");
                            }
                            if !enabled {
                                return wrap_connection(
                                    ProxyStream::new(stream, Vec::new()),
                                    address,
                                    persistent_timeout,
                                );
                            }
                            let sender = sender.clone();
                            tokio::spawn(async move {
                                let _permit = permit;
                                match inspect_connection(stream, address, persistent_timeout).await {
                                    Ok(connection) => {
                                        let _ = sender.send(connection).await;
                                    }
                                    Err(error) => log_connection_error(error, address),
                                }
                            });
                        }
                        Err(error) => {
                            tracing::error!(%error, "tcp accept failed");
                            tokio::time::sleep(Duration::from_secs(1)).await;
                        }
                    }
                }
            }
        }
    }

    fn local_addr(&self) -> io::Result<Self::Addr> {
        Ok(ConnectionInfo::new(
            self.listeners[0].local_addr()?,
            self.persistent_timeout,
        ))
    }
}

#[cfg(unix)]
impl ProxyProtocolUnixListener {
    pub fn new(
        listener: tokio::net::UnixListener,
        enabled: bool,
        persistent_timeout: Duration,
        inspection_limit: usize,
    ) -> Self {
        assert!(inspection_limit > 0, "inspection limit must be positive");
        let (sender, receiver) = tokio::sync::mpsc::channel(inspection_limit);
        Self {
            listener,
            enabled,
            persistent_timeout,
            inspections: Arc::new(tokio::sync::Semaphore::new(inspection_limit)),
            sender,
            receiver,
        }
    }
}

#[cfg(unix)]
async fn accept_unix_with_slot(
    listener: &tokio::net::UnixListener,
    inspections: Arc<tokio::sync::Semaphore>,
) -> io::Result<(
    tokio::net::UnixStream,
    tokio::net::unix::SocketAddr,
    tokio::sync::OwnedSemaphorePermit,
)> {
    let permit = inspections
        .acquire_owned()
        .await
        .expect("inspection semaphore is open");
    let (stream, address) = listener.accept().await?;
    Ok((stream, address, permit))
}

#[cfg(unix)]
impl axum::serve::Listener for ProxyProtocolUnixListener {
    type Io = RuntimeStream<ProxyStream<tokio::net::UnixStream>>;
    type Addr = ConnectionInfo;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        let enabled = self.enabled;
        let persistent_timeout = self.persistent_timeout;
        let inspections = self.inspections.clone();
        let sender = self.sender.clone();
        let listener = &self.listener;
        let receiver = &mut self.receiver;
        let peer = SocketAddr::from(([127, 0, 0, 1], 0));
        loop {
            tokio::select! {
                connection = receiver.recv() => {
                    if let Some(connection) = connection {
                        return connection;
                    }
                }
                accepted = accept_unix_with_slot(
                    listener,
                    inspections.clone(),
                ), if enabled => {
                    match accepted {
                        Ok((stream, _, permit)) => {
                            let sender = sender.clone();
                            tokio::spawn(async move {
                                let _permit = permit;
                                match inspect_connection(stream, peer, persistent_timeout).await {
                                    Ok(connection) => {
                                        let _ = sender.send(connection).await;
                                    }
                                    Err(error) => log_connection_error(error, peer),
                                }
                            });
                        }
                        Err(error) => {
                            tracing::error!(%error, "unix socket accept failed");
                            tokio::time::sleep(Duration::from_secs(1)).await;
                        }
                    }
                }
                accepted = listener.accept(), if !enabled => {
                    match accepted {
                        Ok((stream, _)) => {
                            return wrap_connection(
                                ProxyStream::new(stream, Vec::new()),
                                peer,
                                persistent_timeout,
                            );
                        }
                        Err(error) => {
                            tracing::error!(%error, "unix socket accept failed");
                            tokio::time::sleep(Duration::from_secs(1)).await;
                        }
                    }
                }
            }
        }
    }

    fn local_addr(&self) -> io::Result<Self::Addr> {
        self.listener.local_addr()?;
        Ok(ConnectionInfo::new(
            SocketAddr::from(([127, 0, 0, 1], 0)),
            self.persistent_timeout,
        ))
    }
}

impl<'a>
    axum::extract::connect_info::Connected<
        axum::serve::IncomingStream<'a, ProxyProtocolTcpListener>,
    > for ConnectionInfo
{
    fn connect_info(stream: axum::serve::IncomingStream<'a, ProxyProtocolTcpListener>) -> Self {
        stream.remote_addr().clone()
    }
}

#[cfg(unix)]
impl<'a>
    axum::extract::connect_info::Connected<
        axum::serve::IncomingStream<'a, ProxyProtocolUnixListener>,
    > for ConnectionInfo
{
    fn connect_info(stream: axum::serve::IncomingStream<'a, ProxyProtocolUnixListener>) -> Self {
        stream.remote_addr().clone()
    }
}

async fn read_header<I>(mut stream: I, peer: SocketAddr) -> io::Result<(ProxyStream<I>, SocketAddr)>
where
    I: AsyncRead + AsyncWrite + Unpin,
{
    let expected = b"PROXY ";
    let mut bytes = Vec::with_capacity(107);
    for expected_byte in expected {
        let mut byte = [0];
        if stream.read_exact(&mut byte).await.is_err() {
            return Ok((ProxyStream::new(stream, bytes), peer));
        }
        bytes.push(byte[0]);
        if byte[0] != *expected_byte {
            return Ok((ProxyStream::new(stream, bytes), peer));
        }
    }
    while !bytes.ends_with(b"\r\n") {
        if bytes.len() >= 107 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "PROXY protocol v1 line is too long",
            ));
        }
        let mut byte = [0];
        stream.read_exact(&mut byte).await?;
        bytes.push(byte[0]);
    }
    let address = parse_address(&bytes, peer)?;
    Ok((ProxyStream::new(stream, Vec::new()), address))
}

fn parse_address(header: &[u8], peer: SocketAddr) -> io::Result<SocketAddr> {
    let header = std::str::from_utf8(header)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let fields = header
        .strip_prefix("PROXY ")
        .and_then(|header| header.strip_suffix("\r\n"))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid PROXY header"))?
        .split_ascii_whitespace()
        .collect::<Vec<_>>();
    if fields.first() == Some(&"UNKNOWN") {
        return Ok(peer);
    }
    if fields.len() != 5 || !matches!(fields[0], "TCP4" | "TCP6") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid PROXY address",
        ));
    }
    let source = fields[1]
        .parse::<IpAddr>()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let destination = fields[2]
        .parse::<IpAddr>()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let source_port = fields[3]
        .parse::<u16>()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    fields[4]
        .parse::<u16>()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if !matches!(
        (fields[0], source, destination),
        ("TCP4", IpAddr::V4(_), IpAddr::V4(_)) | ("TCP6", IpAddr::V6(_), IpAddr::V6(_))
    ) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "PROXY address family mismatch",
        ));
    }
    Ok(SocketAddr::new(source, source_port))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::serve::Listener as _;
    use tokio::io::AsyncWriteExt as _;

    #[test]
    fn web_runtime_proxy_addresses_are_validated_and_unknown_keeps_the_peer() {
        let peer = "127.0.0.1:3000".parse().unwrap();
        assert_eq!(
            parse_address(b"PROXY TCP4 192.0.2.1 198.51.100.2 1234 443\r\n", peer).unwrap(),
            "192.0.2.1:1234".parse().unwrap()
        );
        assert_eq!(parse_address(b"PROXY UNKNOWN\r\n", peer).unwrap(), peer);
        assert_eq!(
            parse_address(b"PROXY UNKNOWN ignored fields\r\n", peer).unwrap(),
            peer
        );
        assert!(parse_address(b"PROXY TCP6 192.0.2.1 198.51.100.2 1 2\r\n", peer).is_err());
    }

    #[test]
    fn web_runtime_request_lifetime_switches_between_first_data_and_persistent_timeouts() {
        let info = ConnectionInfo::new("127.0.0.1:3000".parse().unwrap(), Duration::from_secs(7));
        assert_eq!(
            info.activity.phase(),
            (DeadlineKind::FirstData, Duration::from_secs(30))
        );
        let request = info.begin_request();
        assert_eq!(
            info.activity.phase(),
            (DeadlineKind::Active, Duration::ZERO)
        );
        drop(request);
        assert_eq!(
            info.activity.phase(),
            (DeadlineKind::Persistent, Duration::from_secs(7))
        );
        info.activity.data_received();
        assert_eq!(
            info.activity.phase(),
            (DeadlineKind::FirstData, Duration::from_secs(30))
        );
    }

    #[tokio::test]
    async fn web_runtime_elapsed_persistent_deadline_closes_the_stream() {
        let (stream, _peer) = tokio::io::duplex(1);
        let info = ConnectionInfo::new("127.0.0.1:3000".parse().unwrap(), Duration::ZERO);
        drop(info.begin_request());
        let mut stream = RuntimeStream::new(ProxyStream::new(stream, Vec::new()), info.activity);
        let mut byte = [0];
        let error = stream.read_exact(&mut byte).await.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    }

    #[tokio::test]
    async fn web_runtime_unix_connections_accept_proxy_v1_and_preserve_http_bytes() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("proxy.sock");
        let raw = tokio::net::UnixListener::bind(&path).unwrap();
        let mut listener = ProxyProtocolUnixListener::new(raw, true, Duration::from_secs(20), 2);
        let client_path = path.clone();
        let client = tokio::spawn(async move {
            let mut stream = tokio::net::UnixStream::connect(client_path).await.unwrap();
            stream
                .write_all(b"PROXY TCP4 192.0.2.1 198.51.100.2 1234 443\r\nGET / HTTP/1.1\r\n")
                .await
                .unwrap();
        });
        let (mut stream, info) = listener.accept().await;
        assert_eq!(info.address(), "192.0.2.1:1234".parse().unwrap());
        let mut request = [0; 16];
        stream.read_exact(&mut request).await.unwrap();
        assert_eq!(&request, b"GET / HTTP/1.1\r\n");
        client.await.unwrap();
    }
}
