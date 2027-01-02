use std::collections::BTreeMap;
use std::ffi::CStr;
use std::fmt;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, SocketAddrV4, TcpStream};
use std::os::fd::FromRawFd;
use std::process::Command;
use std::thread;

use serde::Deserialize;
use socket2::{Domain, Protocol, Socket, Type};

const PEER_ID_MAX_BYTES: usize = 128;
const PROGRAM_MAX_BYTES: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SenderPurpose {
    Upload,
    Receipt,
}

impl SenderPurpose {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "upload" => Some(Self::Upload),
            "receipt" => Some(Self::Receipt),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransportError {
    InvalidConfig(String),
    StatusCommandFailed {
        program: String,
        reason: String,
    },
    InvalidStatus(String),
    ClientNotRunning(String),
    PeerNotFound(String),
    PeerOffline(String),
    PeerIsSelf(String),
    PeerAmbiguous(String),
    PeerAddressMismatch {
        peer_id: String,
        pinned: Ipv4Addr,
        announced: Vec<Ipv4Addr>,
    },
    UnsupportedPlatform,
    LocalInterfaceLookup(String),
    LocalInterfaceMissing(Ipv4Addr),
    LocalInterfaceAmbiguous(Ipv4Addr),
    InterfaceBind {
        interface: String,
        reason: String,
    },
    LocalAddressBind {
        address: Ipv4Addr,
        reason: String,
    },
    Connect {
        address: SocketAddrV4,
        reason: String,
    },
    ConnectedPeerMismatch {
        expected: SocketAddrV4,
        actual: Option<SocketAddr>,
    },
    ConnectedLocalMismatch {
        expected: Ipv4Addr,
        actual: Option<SocketAddr>,
    },
}

impl fmt::Display for TransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfig(message) => {
                write!(f, "invalid sender transport configuration: {message}")
            }
            Self::StatusCommandFailed { program, reason } => write!(
                f,
                "tailscale status command {program} failed ({reason}); refusing connection"
            ),
            Self::InvalidStatus(message) => {
                write!(
                    f,
                    "invalid tailscale status ({message}); refusing connection"
                )
            }
            Self::ClientNotRunning(state) => write!(
                f,
                "tailscale client is not running (BackendState {state}); refusing connection"
            ),
            Self::PeerNotFound(peer_id) => write!(
                f,
                "configured peer {peer_id} is not present in tailscale status; refusing connection"
            ),
            Self::PeerOffline(peer_id) => write!(
                f,
                "configured peer {peer_id} is offline in tailscale status; refusing connection"
            ),
            Self::PeerIsSelf(peer_id) => write!(
                f,
                "configured peer {peer_id} is the local tailscale node; refusing connection"
            ),
            Self::PeerAmbiguous(peer_id) => write!(
                f,
                "configured peer {peer_id} matches multiple tailscale peers; refusing connection"
            ),
            Self::PeerAddressMismatch {
                peer_id,
                pinned,
                announced,
            } => {
                let announced = announced
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(",");
                write!(
                    f,
                    "configured peer {peer_id} does not announce pinned tailnet IPv4 {pinned} (announced: {announced}); refusing connection"
                )
            }
            Self::UnsupportedPlatform => write!(
                f,
                "sender interface binding is supported only on Linux and macOS; refusing connection"
            ),
            Self::LocalInterfaceLookup(reason) => write!(
                f,
                "cannot inspect host interfaces ({reason}); refusing connection"
            ),
            Self::LocalInterfaceMissing(address) => write!(
                f,
                "local tailscale address {address} is not assigned to a host interface; refusing connection"
            ),
            Self::LocalInterfaceAmbiguous(address) => write!(
                f,
                "local tailscale address {address} is assigned to multiple host interfaces; refusing connection"
            ),
            Self::InterfaceBind { interface, reason } => write!(
                f,
                "cannot bind socket to tailscale interface {interface}: {reason}; refusing connection"
            ),
            Self::LocalAddressBind { address, reason } => write!(
                f,
                "cannot bind local tailscale address {address}: {reason}; refusing connection"
            ),
            Self::Connect { address, reason } => write!(
                f,
                "cannot connect to pinned peer {address}: {reason}; refusing connection"
            ),
            Self::ConnectedPeerMismatch { expected, actual } => write!(
                f,
                "connected peer {actual:?} does not match pinned peer {expected}; refusing connection"
            ),
            Self::ConnectedLocalMismatch { expected, actual } => write!(
                f,
                "connected local address {actual:?} is not local tailscale address {expected}; refusing connection"
            ),
        }
    }
}

impl std::error::Error for TransportError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SenderEndpoint {
    peer_id: String,
    peer_ipv4: Ipv4Addr,
    port: u16,
}

impl SenderEndpoint {
    pub fn new(
        peer_id: impl Into<String>,
        peer_ipv4: Ipv4Addr,
        port: u16,
    ) -> Result<Self, TransportError> {
        let peer_id = peer_id.into();
        if peer_id.is_empty()
            || peer_id.len() > PEER_ID_MAX_BYTES
            || !peer_id.bytes().all(|byte| {
                byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-' | b':')
            })
        {
            return Err(TransportError::InvalidConfig(
                "peer id must be one non-empty [A-Za-z0-9._:-] token".to_owned(),
            ));
        }
        if port == 0 {
            return Err(TransportError::InvalidConfig(
                "peer port must not be zero".to_owned(),
            ));
        }
        if peer_ipv4.is_unspecified() || peer_ipv4.is_broadcast() || peer_ipv4.is_multicast() {
            return Err(TransportError::InvalidConfig(
                "pinned peer IPv4 must be a unicast tailnet address".to_owned(),
            ));
        }
        Ok(Self {
            peer_id,
            peer_ipv4,
            port,
        })
    }

    pub fn peer_id(&self) -> &str {
        &self.peer_id
    }

    pub fn peer_ipv4(&self) -> Ipv4Addr {
        self.peer_ipv4
    }

    pub fn port(&self) -> u16 {
        self.port
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalInterface {
    name: String,
    index: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SenderTransport {
    endpoint: SenderEndpoint,
    tailscale_program: String,
}

impl SenderTransport {
    pub fn new(
        endpoint: SenderEndpoint,
        tailscale_program: impl Into<String>,
    ) -> Result<Self, TransportError> {
        let tailscale_program = tailscale_program.into();
        if tailscale_program.is_empty()
            || tailscale_program.len() > PROGRAM_MAX_BYTES
            || !tailscale_program.bytes().all(|byte| {
                byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'.' | b'_' | b'-' | b'+')
            })
        {
            return Err(TransportError::InvalidConfig(
                "tailscale program must be one non-empty shell-safe path token".to_owned(),
            ));
        }
        Ok(Self {
            endpoint,
            tailscale_program,
        })
    }

    pub fn endpoint(&self) -> &SenderEndpoint {
        &self.endpoint
    }

    pub fn connect(&self, purpose: SenderPurpose) -> Result<TcpStream, TransportError> {
        match purpose {
            SenderPurpose::Upload | SenderPurpose::Receipt => {
                self.connect_with(purpose, || self.read_status(), os_lookup_interface)
            }
        }
    }

    fn read_status(&self) -> Result<Vec<u8>, TransportError> {
        let output = Command::new(&self.tailscale_program)
            .args(["status", "--json"])
            .output()
            .map_err(|error| TransportError::StatusCommandFailed {
                program: self.tailscale_program.clone(),
                reason: error.to_string(),
            })?;
        if !output.status.success() {
            return Err(TransportError::StatusCommandFailed {
                program: self.tailscale_program.clone(),
                reason: format!("exit status {}", output.status),
            });
        }
        Ok(output.stdout)
    }

    fn connect_with<F, L>(
        &self,
        purpose: SenderPurpose,
        read_status: F,
        lookup: L,
    ) -> Result<TcpStream, TransportError>
    where
        F: FnOnce() -> Result<Vec<u8>, TransportError>,
        L: FnOnce(Ipv4Addr) -> Result<LocalInterface, TransportError>,
    {
        match purpose {
            SenderPurpose::Upload | SenderPurpose::Receipt => {
                let raw = read_status()?;
                let route = validate_tailscale_status(&raw, &self.endpoint)?;
                let interface = lookup(route.local_ipv4)?;
                open_bound_stream(&route, &interface)
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ValidatedRoute {
    local_ipv4: Ipv4Addr,
    peer_ipv4: Ipv4Addr,
    port: u16,
}

#[derive(Debug, Deserialize)]
struct RawStatus {
    #[serde(rename = "BackendState")]
    backend_state: Option<String>,
    #[serde(rename = "TUN")]
    tun: Option<bool>,
    #[serde(rename = "TailscaleIPs")]
    tailscale_ips: Option<Vec<String>>,
    #[serde(rename = "Self")]
    self_node: Option<RawPeer>,
    #[serde(rename = "Peer")]
    peers: Option<BTreeMap<String, RawPeer>>,
}

#[derive(Debug, Deserialize)]
struct RawPeer {
    #[serde(rename = "ID")]
    id: Option<String>,
    #[serde(rename = "TailscaleIPs")]
    tailscale_ips: Option<Vec<String>>,
    #[serde(rename = "Online")]
    online: Option<bool>,
}

fn ipv4_addresses(field: &str, values: &[String]) -> Result<Vec<Ipv4Addr>, TransportError> {
    let mut addresses = Vec::new();
    for value in values {
        let address = value.parse::<IpAddr>().map_err(|error| {
            TransportError::InvalidStatus(format!(
                "{field} contains invalid IP address {value:?}: {error}"
            ))
        })?;
        if let IpAddr::V4(address) = address {
            addresses.push(address);
        }
    }
    Ok(addresses)
}

fn validate_tailscale_status(
    bytes: &[u8],
    endpoint: &SenderEndpoint,
) -> Result<ValidatedRoute, TransportError> {
    let status: RawStatus = serde_json::from_slice(bytes)
        .map_err(|error| TransportError::InvalidStatus(format!("invalid JSON: {error}")))?;
    let backend_state = status
        .backend_state
        .ok_or_else(|| TransportError::InvalidStatus("missing BackendState".to_owned()))?;
    if backend_state != "Running" {
        return Err(TransportError::ClientNotRunning(backend_state));
    }
    match status.tun {
        Some(true) => {}
        Some(false) => {
            return Err(TransportError::InvalidStatus(
                "TUN interface is disabled".to_owned(),
            ));
        }
        None => {
            return Err(TransportError::InvalidStatus(
                "missing TUN field".to_owned(),
            ));
        }
    }
    let root_ips = status
        .tailscale_ips
        .ok_or_else(|| TransportError::InvalidStatus("missing TailscaleIPs".to_owned()))?;
    let self_node = status
        .self_node
        .ok_or_else(|| TransportError::InvalidStatus("missing Self".to_owned()))?;
    let self_id = self_node
        .id
        .filter(|id| !id.is_empty())
        .ok_or_else(|| TransportError::InvalidStatus("missing Self.ID".to_owned()))?;
    let self_ips = self_node
        .tailscale_ips
        .ok_or_else(|| TransportError::InvalidStatus("missing Self.TailscaleIPs".to_owned()))?;
    let root_v4 = ipv4_addresses("TailscaleIPs", &root_ips)?;
    let self_v4 = ipv4_addresses("Self.TailscaleIPs", &self_ips)?;
    if root_v4.len() != 1 || self_v4.len() != 1 {
        return Err(TransportError::InvalidStatus(
            "expected exactly one local Tailscale IPv4 address".to_owned(),
        ));
    }
    if root_v4[0] != self_v4[0] {
        return Err(TransportError::InvalidStatus(
            "TailscaleIPs does not match Self.TailscaleIPs".to_owned(),
        ));
    }
    let local_ipv4 = self_v4[0];
    if endpoint.peer_id == self_id {
        return Err(TransportError::PeerIsSelf(self_id));
    }

    let peers = status
        .peers
        .ok_or_else(|| TransportError::InvalidStatus("missing Peer".to_owned()))?;
    let mut matches = Vec::new();
    for (map_key, peer) in peers {
        if peer.id.as_deref() == Some(endpoint.peer_id.as_str()) || map_key == endpoint.peer_id {
            matches.push(peer);
        }
    }
    if matches.is_empty() {
        return Err(TransportError::PeerNotFound(endpoint.peer_id.clone()));
    }
    if matches.len() > 1 {
        return Err(TransportError::PeerAmbiguous(endpoint.peer_id.clone()));
    }
    let peer = matches.into_iter().next().expect("one matching peer");
    let peer_id = peer
        .id
        .filter(|id| !id.is_empty())
        .ok_or_else(|| TransportError::InvalidStatus("matching peer is missing ID".to_owned()))?;
    if peer_id == self_id {
        return Err(TransportError::PeerIsSelf(peer_id));
    }
    if peer.online != Some(true) {
        return Err(TransportError::PeerOffline(peer_id));
    }
    let peer_ips = peer.tailscale_ips.ok_or_else(|| {
        TransportError::InvalidStatus("matching peer is missing TailscaleIPs".to_owned())
    })?;
    let peer_v4 = ipv4_addresses("peer TailscaleIPs", &peer_ips)?;
    if peer_v4.len() != 1 {
        return Err(TransportError::InvalidStatus(
            "expected exactly one IPv4 address for matching peer".to_owned(),
        ));
    }
    if peer_v4[0] != endpoint.peer_ipv4 {
        return Err(TransportError::PeerAddressMismatch {
            peer_id,
            pinned: endpoint.peer_ipv4,
            announced: peer_v4,
        });
    }
    Ok(ValidatedRoute {
        local_ipv4,
        peer_ipv4: endpoint.peer_ipv4,
        port: endpoint.port,
    })
}

#[cfg(unix)]
fn os_lookup_interface(local_ipv4: Ipv4Addr) -> Result<LocalInterface, TransportError> {
    unsafe {
        let mut head: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut head) != 0 {
            return Err(TransportError::LocalInterfaceLookup(format!(
                "getifaddrs: {}",
                io::Error::last_os_error()
            )));
        }
        struct IfAddrsGuard(*mut libc::ifaddrs);
        impl Drop for IfAddrsGuard {
            fn drop(&mut self) {
                unsafe {
                    libc::freeifaddrs(self.0);
                }
            }
        }
        let _guard = IfAddrsGuard(head);
        let mut found: Option<LocalInterface> = None;
        let mut cursor = head;
        while let Some(entry) = cursor.as_ref() {
            cursor = entry.ifa_next;
            let Some(address) = (entry.ifa_addr as *const libc::sockaddr_in).as_ref() else {
                continue;
            };
            if address.sin_family as i32 != libc::AF_INET {
                continue;
            }
            let ipv4 = Ipv4Addr::from(u32::from_be(address.sin_addr.s_addr));
            if ipv4 != local_ipv4 {
                continue;
            }
            let name = CStr::from_ptr(entry.ifa_name).to_str().map_err(|_| {
                TransportError::LocalInterfaceLookup("interface name is not valid UTF-8".to_owned())
            })?;
            let index = libc::if_nametoindex(entry.ifa_name);
            if index == 0 {
                return Err(TransportError::LocalInterfaceLookup(format!(
                    "if_nametoindex({name}): {}",
                    io::Error::last_os_error()
                )));
            }
            if found.is_some() {
                return Err(TransportError::LocalInterfaceAmbiguous(local_ipv4));
            }
            found = Some(LocalInterface {
                name: name.to_owned(),
                index,
            });
        }
        found.ok_or(TransportError::LocalInterfaceMissing(local_ipv4))
    }
}

#[cfg(not(unix))]
fn os_lookup_interface(_local_ipv4: Ipv4Addr) -> Result<LocalInterface, TransportError> {
    Err(TransportError::UnsupportedPlatform)
}

fn open_bound_stream(
    route: &ValidatedRoute,
    interface: &LocalInterface,
) -> Result<TcpStream, TransportError> {
    let socket = Socket::new(Domain::IPV4, Type::STREAM, Some(Protocol::TCP)).map_err(|error| {
        TransportError::InterfaceBind {
            interface: format!("{} (index {})", interface.name, interface.index),
            reason: format!("cannot create TCP socket: {error}"),
        }
    })?;
    apply_interface_binding(&socket, interface)?;
    let local = SocketAddrV4::new(route.local_ipv4, 0);
    socket
        .bind(&local.into())
        .map_err(|error| TransportError::LocalAddressBind {
            address: route.local_ipv4,
            reason: error.to_string(),
        })?;
    let peer = SocketAddrV4::new(route.peer_ipv4, route.port);
    socket
        .connect(&peer.into())
        .map_err(|error| TransportError::Connect {
            address: peer,
            reason: error.to_string(),
        })?;
    let stream: TcpStream = socket.into();
    let actual_peer = stream.peer_addr().ok();
    if actual_peer != Some(SocketAddr::V4(peer)) {
        return Err(TransportError::ConnectedPeerMismatch {
            expected: peer,
            actual: actual_peer,
        });
    }
    let actual_local = stream.local_addr().ok();
    if actual_local.map(|address| address.ip()) != Some(IpAddr::V4(route.local_ipv4)) {
        return Err(TransportError::ConnectedLocalMismatch {
            expected: route.local_ipv4,
            actual: actual_local,
        });
    }
    Ok(stream)
}

fn apply_interface_binding(
    socket: &Socket,
    interface: &LocalInterface,
) -> Result<(), TransportError> {
    let label = format!("{} (index {})", interface.name, interface.index);
    if interface.name.is_empty()
        || interface.name.len() >= libc::IFNAMSIZ as usize
        || interface.name.as_bytes().contains(&0)
    {
        return Err(TransportError::InterfaceBind {
            interface: label,
            reason: "invalid interface name".to_owned(),
        });
    }
    #[cfg(target_os = "linux")]
    {
        if interface.index == 0 {
            return Err(TransportError::InterfaceBind {
                interface: label,
                reason: "interface index is zero".to_owned(),
            });
        }
        socket
            .bind_device(Some(interface.name.as_bytes()))
            .map_err(|error| TransportError::InterfaceBind {
                interface: label,
                reason: error.to_string(),
            })
    }
    #[cfg(target_os = "macos")]
    {
        let index = std::num::NonZeroU32::new(interface.index).ok_or_else(|| {
            TransportError::InterfaceBind {
                interface: label.clone(),
                reason: "interface index is zero".to_owned(),
            }
        })?;
        socket
            .bind_device_by_index_v4(Some(index))
            .map_err(|error| TransportError::InterfaceBind {
                interface: label,
                reason: error.to_string(),
            })
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = (socket, label);
        Err(TransportError::UnsupportedPlatform)
    }
}

fn copy_unbuffered<R: io::Read, W: io::Write>(
    reader: &mut R,
    writer: &mut W,
) -> io::Result<()> {
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
        writer.write_all(&buf[..n])?;
    }
}

pub fn bridge_stdio(stream: TcpStream) -> io::Result<()> {
    let mut reader = stream.try_clone()?;
    let mut writer = stream;
    let _writer = thread::spawn(move || -> io::Result<()> {
        let stdin = io::stdin();
        let mut stdin = stdin.lock();
        copy_unbuffered(&mut stdin, &mut writer)?;
        writer.shutdown(Shutdown::Write)
    });
    // Rust's stdout is line-buffered, and io::copy() specializes socket->pipe
    // copies to splice(2), which stalls under x86_64 binfmt emulation. rsync's
    // binary protocol needs immediate unbuffered writes, so copy manually to
    // fd 1 instead.
    let mut stdout = std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(1) });
    copy_unbuffered(&mut reader, &mut *stdout)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
    use std::time::Duration;

    const SELF_ID: &str = "nSelf123";
    const PEER_ID: &str = "nPeer456";
    const MISSING_LOCAL_IP: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 254);

    fn status_bytes_with(
        self_ip: &str,
        backend: &str,
        tun: bool,
        self_id: &str,
        peers: &[(&str, &str, &str, bool)],
    ) -> Vec<u8> {
        let peers_json = peers
            .iter()
            .map(|(key, id, ip, online)| {
                format!(
                    r#""{key}":{{"ID":"{id}","TailscaleIPs":["{ip}","fd7a:115c:a1e0::2"],"Online":{online}}}"#
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        format!(
            r#"{{
                "BackendState":"{backend}",
                "TUN":{tun},
                "TailscaleIPs":["{self_ip}","fd7a:115c:a1e0::1"],
                "Self":{{"ID":"{self_id}","TailscaleIPs":["{self_ip}","fd7a:115c:a1e0::1"]}},
                "Peer":{{{peers_json}}}
            }}"#
        )
        .into_bytes()
    }

    fn status_bytes(self_ip: &str, peer_id: &str, peer_ip: &str, online: bool) -> Vec<u8> {
        status_bytes_with(
            self_ip,
            "Running",
            true,
            SELF_ID,
            &[("nodekey:peer", peer_id, peer_ip, online)],
        )
    }

    fn endpoint(peer_ip: &str, port: u16) -> SenderEndpoint {
        SenderEndpoint::new(PEER_ID, peer_ip.parse().unwrap(), port).unwrap()
    }

    fn assert_no_connection(listener: &TcpListener) {
        std::thread::sleep(Duration::from_millis(50));
        match listener.accept() {
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
            other => panic!("transport opened an unexpected fallback connection: {other:?}"),
        }
    }

    fn reachable_listener() -> (TcpListener, u16) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let probe = TcpStream::connect(address).unwrap();
        let (accepted, _) = listener.accept().unwrap();
        drop(accepted);
        drop(probe);
        listener.set_nonblocking(true).unwrap();
        (listener, address.port())
    }

    fn assert_stream_bound_to_interface(stream: &TcpStream, interface: &LocalInterface) {
        let socket = socket2::SockRef::from(stream);
        #[cfg(target_os = "macos")]
        {
            assert_eq!(
                socket.device_index_v4().unwrap().map(|index| index.get()),
                Some(interface.index)
            );
        }
        #[cfg(target_os = "linux")]
        {
            assert_eq!(
                socket.device().unwrap(),
                Some(interface.name.as_bytes().to_vec())
            );
        }
    }

    #[test]
    fn status_validation_accepts_pinned_peer_and_local_address() {
        let endpoint = endpoint("127.0.0.1", 41641);
        let route = validate_tailscale_status(
            &status_bytes("127.0.0.1", PEER_ID, "127.0.0.1", true),
            &endpoint,
        )
        .unwrap();
        assert_eq!(route.local_ipv4, Ipv4Addr::new(127, 0, 0, 1));
        assert_eq!(route.peer_ipv4, Ipv4Addr::new(127, 0, 0, 1));
        assert_eq!(route.port, 41641);
    }

    #[test]
    fn status_validation_rejects_missing_or_offline_peer() {
        let endpoint = endpoint("127.0.0.1", 41641);
        let missing = validate_tailscale_status(
            &status_bytes("127.0.0.1", "nOtherPeer", "127.0.0.1", true),
            &endpoint,
        )
        .unwrap_err();
        assert!(
            matches!(missing, TransportError::PeerNotFound(_)),
            "{missing:?}"
        );

        let offline = validate_tailscale_status(
            &status_bytes("127.0.0.1", PEER_ID, "127.0.0.1", false),
            &endpoint,
        )
        .unwrap_err();
        assert!(
            matches!(offline, TransportError::PeerOffline(_)),
            "{offline:?}"
        );
    }

    #[test]
    fn status_validation_rejects_untrusted_or_ambiguous_peer() {
        let pinned = endpoint("127.0.0.1", 41641);
        let mismatch = validate_tailscale_status(
            &status_bytes("127.0.0.1", PEER_ID, "127.0.0.2", true),
            &pinned,
        )
        .unwrap_err();
        assert!(
            matches!(mismatch, TransportError::PeerAddressMismatch { .. }),
            "{mismatch:?}"
        );

        let self_peer = validate_tailscale_status(
            &status_bytes("127.0.0.1", SELF_ID, "127.0.0.1", true),
            &SenderEndpoint::new(SELF_ID, "127.0.0.1".parse().unwrap(), 41641).unwrap(),
        )
        .unwrap_err();
        assert!(
            matches!(self_peer, TransportError::PeerIsSelf(_)),
            "{self_peer:?}"
        );

        let duplicate = validate_tailscale_status(
            &status_bytes_with(
                "127.0.0.1",
                "Running",
                true,
                SELF_ID,
                &[
                    ("nodekey:a", PEER_ID, "127.0.0.1", true),
                    ("nodekey:b", PEER_ID, "127.0.0.2", true),
                ],
            ),
            &pinned,
        )
        .unwrap_err();
        assert!(
            matches!(duplicate, TransportError::PeerAmbiguous(_)),
            "{duplicate:?}"
        );
    }

    #[test]
    fn status_validation_rejects_client_or_status_that_is_not_trustworthy() {
        let endpoint = endpoint("127.0.0.1", 41641);
        let stopped = validate_tailscale_status(
            &status_bytes_with(
                "127.0.0.1",
                "Stopped",
                true,
                SELF_ID,
                &[("nodekey:peer", PEER_ID, "127.0.0.1", true)],
            ),
            &endpoint,
        )
        .unwrap_err();
        assert!(
            matches!(stopped, TransportError::ClientNotRunning(_)),
            "{stopped:?}"
        );

        let no_tun = validate_tailscale_status(
            &status_bytes_with(
                "127.0.0.1",
                "Running",
                false,
                SELF_ID,
                &[("nodekey:peer", PEER_ID, "127.0.0.1", true)],
            ),
            &endpoint,
        )
        .unwrap_err();
        assert!(
            matches!(no_tun, TransportError::InvalidStatus(_)),
            "{no_tun:?}"
        );

        let malformed = validate_tailscale_status(b"{not-json", &endpoint).unwrap_err();
        assert!(
            matches!(malformed, TransportError::InvalidStatus(_)),
            "{malformed:?}"
        );

        let missing_root = validate_tailscale_status(
            br#"{
                "BackendState":"Running",
                "TUN":true,
                "Self":{"ID":"nSelf123","TailscaleIPs":["127.0.0.1"]},
                "Peer":{"nodekey:peer":{"ID":"nPeer456","TailscaleIPs":["127.0.0.1"],"Online":true}}
            }"#,
            &endpoint,
        )
        .unwrap_err();
        assert!(
            matches!(missing_root, TransportError::InvalidStatus(_)),
            "{missing_root:?}"
        );

        let mismatched_root = validate_tailscale_status(
            br#"{
                "BackendState":"Running",
                "TUN":true,
                "TailscaleIPs":["127.0.0.2"],
                "Self":{"ID":"nSelf123","TailscaleIPs":["127.0.0.1"]},
                "Peer":{"nodekey:peer":{"ID":"nPeer456","TailscaleIPs":["127.0.0.1"],"Online":true}}
            }"#,
            &endpoint,
        )
        .unwrap_err();
        assert!(
            matches!(mismatched_root, TransportError::InvalidStatus(_)),
            "{mismatched_root:?}"
        );

        let multiple_ips = validate_tailscale_status(
            br#"{
                "BackendState":"Running",
                "TUN":true,
                "TailscaleIPs":["127.0.0.1","127.0.0.2"],
                "Self":{"ID":"nSelf123","TailscaleIPs":["127.0.0.1","127.0.0.2"]},
                "Peer":{"nodekey:peer":{"ID":"nPeer456","TailscaleIPs":["127.0.0.1"],"Online":true}}
            }"#,
            &endpoint,
        )
        .unwrap_err();
        assert!(
            matches!(multiple_ips, TransportError::InvalidStatus(_)),
            "{multiple_ips:?}"
        );

        let bad_ip = validate_tailscale_status(
            &status_bytes("not-an-ip", PEER_ID, "127.0.0.1", true),
            &endpoint,
        )
        .unwrap_err();
        assert!(
            matches!(bad_ip, TransportError::InvalidStatus(_)),
            "{bad_ip:?}"
        );
    }

    #[test]
    fn config_validation_rejects_unsafe_destinations_and_programs() {
        for (peer_id, peer_ip, port) in [
            ("", "127.0.0.1", 41641),
            ("peer id", "127.0.0.1", 41641),
            ("peer;id", "127.0.0.1", 41641),
            (PEER_ID, "0.0.0.0", 41641),
            (PEER_ID, "224.0.0.1", 41641),
            (PEER_ID, "127.0.0.1", 0),
        ] {
            let result = SenderEndpoint::new(peer_id, peer_ip.parse().unwrap(), port);
            assert!(
                matches!(result, Err(TransportError::InvalidConfig(_))),
                "{peer_id:?} {peer_ip} {port}: {result:?}"
            );
        }
        let valid = endpoint("127.0.0.1", 41641);
        for program in ["", "tailscale;rm", "tail scale", "tailscale\n"] {
            let result = SenderTransport::new(valid.clone(), program);
            assert!(
                matches!(result, Err(TransportError::InvalidConfig(_))),
                "{program:?}: {result:?}"
            );
        }
        assert!(SenderTransport::new(valid, "/nix/store/abc-tailscale/bin/tailscale").is_ok());
    }

    #[test]
    fn os_lookup_interface_finds_loopback_and_reports_missing_address() {
        let interface = os_lookup_interface(Ipv4Addr::new(127, 0, 0, 1)).unwrap();
        assert!(!interface.name.is_empty());
        assert_ne!(interface.index, 0);
        assert!(
            matches!(
                os_lookup_interface(MISSING_LOCAL_IP),
                Err(TransportError::LocalInterfaceMissing(ip)) if ip == MISSING_LOCAL_IP
            ),
            "missing local address must fail closed"
        );
    }

    #[test]
    fn connect_refuses_missing_local_interface_without_dialing_competing_route() {
        let (listener, port) = reachable_listener();
        let transport = SenderTransport::new(endpoint("127.0.0.1", port), "tailscale").unwrap();
        let status = status_bytes("192.0.2.254", PEER_ID, "127.0.0.1", true);
        for purpose in [SenderPurpose::Upload, SenderPurpose::Receipt] {
            let result =
                transport.connect_with(purpose, || Ok(status.clone()), os_lookup_interface);
            assert!(
                matches!(result, Err(TransportError::LocalInterfaceMissing(ip)) if ip == MISSING_LOCAL_IP),
                "{purpose:?}: {result:?}"
            );
        }
        assert_no_connection(&listener);
    }

    #[test]
    fn connect_refuses_binding_failure_without_dialing_competing_route() {
        let (listener, port) = reachable_listener();
        let transport = SenderTransport::new(endpoint("127.0.0.1", port), "tailscale").unwrap();
        let status = status_bytes("127.0.0.1", PEER_ID, "127.0.0.1", true);
        let bogus = LocalInterface {
            name: "sysupdate-missing0".to_owned(),
            index: 2_000_000,
        };
        let result = transport.connect_with(
            SenderPurpose::Upload,
            || Ok(status.clone()),
            |_| Ok(bogus.clone()),
        );
        assert!(
            matches!(result, Err(TransportError::InterfaceBind { .. })),
            "{result:?}"
        );
        assert_no_connection(&listener);
    }

    #[test]
    fn connect_refuses_wrong_port_without_using_another_listener() {
        let (listener, _) = reachable_listener();
        let closed_port = TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let transport =
            SenderTransport::new(endpoint("127.0.0.1", closed_port), "tailscale").unwrap();
        let status = status_bytes("127.0.0.1", PEER_ID, "127.0.0.1", true);
        let interface = os_lookup_interface(Ipv4Addr::new(127, 0, 0, 1)).unwrap();
        let result = transport.connect_with(
            SenderPurpose::Upload,
            || Ok(status.clone()),
            |_| Ok(interface.clone()),
        );
        assert!(
            matches!(result, Err(TransportError::Connect { address, .. }) if address.port() == closed_port),
            "{result:?}"
        );
        assert_no_connection(&listener);
    }

    #[test]
    fn connect_uses_bound_interface_identically_for_upload_and_receipt() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let transport = SenderTransport::new(endpoint("127.0.0.1", port), "tailscale").unwrap();
        let status = status_bytes("127.0.0.1", PEER_ID, "127.0.0.1", true);
        let interface = os_lookup_interface(Ipv4Addr::new(127, 0, 0, 1)).unwrap();
        for purpose in [SenderPurpose::Upload, SenderPurpose::Receipt] {
            let mut stream = transport
                .connect_with(purpose, || Ok(status.clone()), |_| Ok(interface.clone()))
                .unwrap();
            assert_eq!(
                stream.peer_addr().unwrap(),
                SocketAddr::from(([127, 0, 0, 1], port))
            );
            assert_eq!(
                stream.local_addr().unwrap().ip(),
                Ipv4Addr::new(127, 0, 0, 1)
            );
            assert_stream_bound_to_interface(&stream, &interface);

            stream.write_all(b"ping").unwrap();
            let (mut server, _) = listener.accept().unwrap();
            let mut received = [0u8; 4];
            server.read_exact(&mut received).unwrap();
            assert_eq!(&received, b"ping");
        }
    }

    #[test]
    fn status_command_failure_and_invalid_output_refuse_connection() {
        let transport =
            SenderTransport::new(endpoint("127.0.0.1", 41641), "/nonexistent/tailscale").unwrap();
        let missing = transport.connect(SenderPurpose::Upload).unwrap_err();
        assert!(
            matches!(missing, TransportError::StatusCommandFailed { .. }),
            "{missing:?}"
        );

        let invalid = SenderTransport::new(endpoint("127.0.0.1", 41641), "true")
            .unwrap()
            .connect(SenderPurpose::Receipt)
            .unwrap_err();
        assert!(
            matches!(invalid, TransportError::InvalidStatus(_)),
            "{invalid:?}"
        );
    }
}
