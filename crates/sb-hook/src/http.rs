use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::{Duration, Instant};

pub(crate) struct Endpoint<'a> {
    addr: SocketAddr,
    path: &'a str,
}

impl<'a> Endpoint<'a> {
    pub(crate) fn parse(url: &'a str) -> Option<Self> {
        let (host, nonce) = url.strip_prefix("http://")?.split_once("/v1/")?;
        let addr: SocketAddr = host.parse().ok()?;
        if addr.ip() != Ipv4Addr::LOCALHOST
            || addr.port() == 0
            || addr.to_string() != host
            || nonce.len() != 22
            || !nonce
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return None;
        }
        Some(Self {
            addr,
            path: &url["http://".len() + host.len()..],
        })
    }

    pub(crate) fn post(
        &self,
        agent: &str,
        event: &str,
        body: &[u8],
        truncated: bool,
        budget: Duration,
    ) -> io::Result<Vec<u8>> {
        let deadline = Instant::now() + budget;
        let mut conn =
            TcpStream::connect_timeout(&self.addr, Duration::from_millis(200).min(budget))?;
        conn.set_nodelay(true)?;
        let flag = if truncated {
            "X-Switchbay-Truncated: 1\r\n"
        } else {
            ""
        };
        let request = format!(
            "POST {}/{agent}/{event} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\n\
             Content-Length: {}\r\nConnection: close\r\n{flag}\r\n",
            self.path,
            self.addr,
            body.len()
        );
        for mut remaining in [request.as_bytes(), body] {
            while !remaining.is_empty() {
                conn.set_write_timeout(Some(time_left(deadline)?))?;
                let written = conn.write(remaining)?;
                if written == 0 {
                    return Err(io::ErrorKind::WriteZero.into());
                }
                remaining = &remaining[written..];
            }
        }
        let mut response = Vec::new();
        let mut chunk = [0; 4096];
        loop {
            conn.set_read_timeout(Some(time_left(deadline)?))?;
            let count = conn.read(&mut chunk)?;
            if count == 0 {
                break;
            }
            if response.len() + count > 1024 * 1024 {
                return Err(io::ErrorKind::InvalidData.into());
            }
            response.extend_from_slice(&chunk[..count]);
        }
        let end = response
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .ok_or(io::ErrorKind::InvalidData)?;
        let head = std::str::from_utf8(&response[..end]).map_err(|_| io::ErrorKind::InvalidData)?;
        let mut lines = head.lines();
        if lines
            .next()
            .and_then(|status| status.split_ascii_whitespace().nth(1))
            != Some("200")
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let payload = &response[end + 4..];
        if lines.any(|line| {
            line.split_once(':').is_some_and(|(key, value)| {
                key.eq_ignore_ascii_case("transfer-encoding")
                    || (key.eq_ignore_ascii_case("content-length")
                        && value.trim().parse() != Ok(payload.len()))
            })
        }) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(payload.to_vec())
    }
}

fn time_left(deadline: Instant) -> io::Result<Duration> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        Err(io::ErrorKind::TimedOut.into())
    } else {
        Ok(remaining)
    }
}
