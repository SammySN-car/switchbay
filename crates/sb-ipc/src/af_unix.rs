//! Minimal Win32 `AF_UNIX` stream socket wrapper with a `tokio::io::DuplexStream` bridge.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use windows::Win32::Networking::WinSock::{
    ADDRESS_FAMILY, AF_UNIX, INVALID_SOCKET, SD_BOTH, SOCK_STREAM, SOCKADDR, SOCKADDR_UN, SOCKET,
    SOCKET_ERROR, WSADATA, WSAGetLastError, WSAStartup, accept, bind, closesocket, connect, listen,
    recv, send, shutdown, socket,
};

static WINSOCK_INIT: OnceLock<Result<(), i32>> = OnceLock::new();

fn ensure_winsock() -> io::Result<()> {
    let res = WINSOCK_INIT.get_or_init(|| {
        let mut data = WSADATA::default();
        // SAFETY: `data` is zero-initialized and sized for `WSADATA` per WinSock2 API.
        let code = unsafe { WSAStartup(0x0202, &raw mut data) };
        if code == 0 { Ok(()) } else { Err(code) }
    });
    match res {
        Ok(()) => Ok(()),
        Err(code) => Err(io::Error::from_raw_os_error(*code)),
    }
}

fn last_wsa_error() -> io::Error {
    // SAFETY: `WSAGetLastError` reads thread-local Winsock error state with no pointers.
    let code = unsafe { WSAGetLastError() };
    io::Error::from_raw_os_error(code.0)
}

fn make_sockaddr_un(path: &Path) -> io::Result<SOCKADDR_UN> {
    let s = path
        .to_str()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "non-UTF-8 socket path"))?;
    let bytes = s.as_bytes();
    let mut addr = SOCKADDR_UN {
        sun_family: ADDRESS_FAMILY(AF_UNIX),
        sun_path: [0; 108],
    };
    if bytes.is_empty() || bytes.len() >= addr.sun_path.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("AF_UNIX path length {} exceeds 107 bytes", bytes.len()),
        ));
    }
    for (idx, byte) in bytes.iter().enumerate() {
        #[allow(clippy::cast_possible_wrap)]
        {
            addr.sun_path[idx] = *byte as i8;
        }
    }
    Ok(addr)
}

struct SocketGuard(SOCKET);

impl Drop for SocketGuard {
    fn drop(&mut self) {
        if self.0 != INVALID_SOCKET {
            // SAFETY: `self.0` is an owned WinSock `SOCKET` handle not closed elsewhere.
            unsafe {
                let _ = closesocket(self.0);
            }
        }
    }
}

/// A Win32 `AF_UNIX` stream listener.
pub struct UnixSocketListener {
    sock: SocketGuard,
    path: PathBuf,
}

impl UnixSocketListener {
    /// Binds an `AF_UNIX` stream socket at `path` (removing any stale socket file first).
    ///
    /// # Errors
    /// Returns an I/O error if socket creation, directory setup, or `bind`/`listen` fails.
    pub fn bind(path: &Path) -> io::Result<Self> {
        ensure_winsock()?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let _ = std::fs::remove_file(path);

        let addr = make_sockaddr_un(path)?;
        // SAFETY: Winsock was initialized via `ensure_winsock`; creating an AF_UNIX stream socket.
        let sock = unsafe { socket(i32::from(AF_UNIX), SOCK_STREAM, 0) }?;
        if sock == INVALID_SOCKET {
            return Err(last_wsa_error());
        }
        let guard = SocketGuard(sock);

        let addr_len = i32::try_from(size_of::<SOCKADDR_UN>()).map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidInput, "SOCKADDR_UN size overflow")
        })?;
        // SAFETY: `addr` is a stack-allocated `SOCKADDR_UN` whose prefix matches `SOCKADDR`.
        let bind_rc = unsafe { bind(guard.0, (&raw const addr).cast::<SOCKADDR>(), addr_len) };
        if bind_rc == SOCKET_ERROR {
            return Err(last_wsa_error());
        }
        // SAFETY: `guard.0` is a bound `AF_UNIX` stream socket.
        let listen_rc = unsafe { listen(guard.0, 16) };
        if listen_rc == SOCKET_ERROR {
            return Err(last_wsa_error());
        }

        Ok(Self {
            sock: guard,
            path: path.to_path_buf(),
        })
    }

    /// Returns the filesystem path this listener is bound to.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Blocks until a client connects and returns the accepted stream.
    ///
    /// # Errors
    /// Returns an I/O error if `accept` fails.
    pub fn accept(&self) -> io::Result<UnixSocketStream> {
        // SAFETY: `self.sock.0` is a listening socket; null pointers omit peer address output.
        let client = unsafe { accept(self.sock.0, None, None) }?;
        if client == INVALID_SOCKET {
            return Err(last_wsa_error());
        }
        Ok(UnixSocketStream {
            sock: Arc::new(SocketGuard(client)),
        })
    }
}

impl Drop for UnixSocketListener {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// A clonable blocking Win32 `AF_UNIX` stream socket.
#[derive(Clone)]
pub struct UnixSocketStream {
    sock: Arc<SocketGuard>,
}

impl UnixSocketStream {
    /// Connects to an `AF_UNIX` stream listener at `path`.
    ///
    /// # Errors
    /// Returns an I/O error if socket creation or `connect` fails.
    pub fn connect(path: &Path) -> io::Result<Self> {
        ensure_winsock()?;
        let addr = make_sockaddr_un(path)?;
        // SAFETY: Winsock was initialized via `ensure_winsock`.
        let sock = unsafe { socket(i32::from(AF_UNIX), SOCK_STREAM, 0) }?;
        if sock == INVALID_SOCKET {
            return Err(last_wsa_error());
        }
        let guard = SocketGuard(sock);

        let addr_len = i32::try_from(size_of::<SOCKADDR_UN>()).map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidInput, "SOCKADDR_UN size overflow")
        })?;
        // SAFETY: `addr` is a valid `SOCKADDR_UN` whose layout begins with `sun_family`.
        let rc = unsafe { connect(guard.0, (&raw const addr).cast::<SOCKADDR>(), addr_len) };
        if rc == SOCKET_ERROR {
            return Err(last_wsa_error());
        }

        Ok(Self {
            sock: Arc::new(guard),
        })
    }

    /// Shuts down both directions of the socket to unblock any pending `read` or `write`.
    ///
    /// # Errors
    /// Returns an I/O error if `WinSock` `shutdown` fails.
    pub fn shutdown_both(&self) -> io::Result<()> {
        // SAFETY: `self.sock.0` is a valid connected socket.
        let rc = unsafe { shutdown(self.sock.0, SD_BOTH) };
        if rc == SOCKET_ERROR {
            return Err(last_wsa_error());
        }
        Ok(())
    }
}

impl Read for UnixSocketStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        // SAFETY: `self.sock.0` is valid and `buf` is exclusively borrowed for this call.
        let n = unsafe {
            recv(
                self.sock.0,
                buf,
                windows::Win32::Networking::WinSock::SEND_RECV_FLAGS(0),
            )
        };
        if n == SOCKET_ERROR {
            return Err(last_wsa_error());
        }
        usize::try_from(n).map_err(|_| io::Error::other("negative recv length from WinSock"))
    }
}

impl Write for UnixSocketStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        // SAFETY: `self.sock.0` is valid and `buf` is borrowed for the duration of `send`.
        let n = unsafe {
            send(
                self.sock.0,
                buf,
                windows::Win32::Networking::WinSock::SEND_RECV_FLAGS(0),
            )
        };
        if n == SOCKET_ERROR {
            return Err(last_wsa_error());
        }
        usize::try_from(n).map_err(|_| io::Error::other("negative send length from WinSock"))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Bridges a blocking [`UnixSocketStream`] into a Tokio `DuplexStream` via two pump threads.
#[must_use]
pub fn bridge_to_tokio(stream: UnixSocketStream) -> tokio::io::DuplexStream {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let (client_end, server_end) = tokio::io::duplex(64 * 1024);
    let (mut duplex_read, mut duplex_write) = tokio::io::split(server_end);

    let mut sock_reader = stream.clone();
    let rt_handle = tokio::runtime::Handle::current();
    std::thread::Builder::new()
        .name("sb-af-unix-r".to_string())
        .spawn(move || {
            let mut buf = [0_u8; 8192];
            loop {
                match sock_reader.read(&mut buf) {
                    Ok(0) | Err(_) => {
                        let _ = rt_handle.block_on(duplex_write.shutdown());
                        break;
                    }
                    Ok(n) => {
                        if rt_handle
                            .block_on(duplex_write.write_all(&buf[..n]))
                            .is_err()
                        {
                            break;
                        }
                    }
                }
            }
        })
        .ok();

    let mut sock_writer = stream;
    let rt_handle_w = tokio::runtime::Handle::current();
    std::thread::Builder::new()
        .name("sb-af-unix-w".to_string())
        .spawn(move || {
            let mut buf = [0_u8; 8192];
            loop {
                match rt_handle_w.block_on(duplex_read.read(&mut buf)) {
                    Ok(0) | Err(_) => {
                        let _ = sock_writer.shutdown_both();
                        break;
                    }
                    Ok(n) => {
                        if sock_writer.write_all(&buf[..n]).is_err() {
                            let _ = sock_writer.shutdown_both();
                            break;
                        }
                    }
                }
            }
        })
        .ok();

    client_end
}
