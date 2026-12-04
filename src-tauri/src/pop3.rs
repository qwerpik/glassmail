//! A small POP3 client (RFC 1939, STLS from RFC 2595): enough to list,
//! download and delete messages over TLS.

use std::{
    io::{BufRead, BufReader, Write},
    net::{TcpStream, ToSocketAddrs},
    time::Duration,
};

use crate::{config::Security, tls};

const TIMEOUT: Duration = Duration::from_secs(30);

pub struct Pop3 {
    stream: BufReader<tls::Stream>,
}

impl Pop3 {
    pub fn connect(host: &str, port: u16, security: Security) -> Result<Pop3, String> {
        Self::connect_with_timeout(host, port, security, TIMEOUT)
    }

    pub fn connect_with_timeout(host: &str, port: u16, security: Security, timeout: Duration) -> Result<Pop3, String> {
        let mut addresses = (host, port)
            .to_socket_addrs()
            .map_err(|e| format!("Can't find {host}: {e}"))?;
        let tcp = addresses.find_map(|addr| TcpStream::connect_timeout(&addr, timeout).ok())
            .ok_or_else(|| format!("Can't reach {host}:{port}"))?;
        tcp.set_read_timeout(Some(timeout)).ok();
        tcp.set_write_timeout(Some(timeout)).ok();
        let tcp = match security {
            Security::Tls => tcp,
            Security::Starttls => {
                let mut plain = BufReader::new(tcp);
                expect_ok(&mut plain)?;
                plain.get_mut().write_all(b"STLS\r\n").map_err(io)?;
                expect_ok(&mut plain).map_err(|e| format!("{host} doesn't offer STARTTLS: {e}"))?;
                plain.into_inner()
            }
        };
        let mut pop = Pop3 { stream: BufReader::new(tls::connect(host, tcp)?) };
        if security == Security::Tls {
            expect_ok(&mut pop.stream)?;
        }
        Ok(pop)
    }

    pub fn login(&mut self, user: &str, password: &str) -> Result<(), String> {
        self.command(&format!("USER {user}"))?;
        self.command(&format!("PASS {password}"))
            .map(|_| ())
            .map_err(|e| format!("The server didn't accept the password ({e})"))
    }

    /// Message numbers and their unique ids.
    pub fn uidl(&mut self) -> Result<Vec<(u32, String)>, String> {
        self.command("UIDL")?;
        let body = self.multiline()?;
        Ok(String::from_utf8_lossy(&body)
            .lines()
            .filter_map(|l| {
                let (n, id) = l.trim().split_once(' ')?;
                Some((n.parse().ok()?, id.to_string()))
            })
            .collect())
    }

    /// The raw message, with line ends turned into `\n` as Maildir files have them.
    pub fn retr(&mut self, n: u32) -> Result<Vec<u8>, String> {
        self.command(&format!("RETR {n}"))?;
        let body = self.multiline()?;
        let mut out = Vec::with_capacity(body.len());
        let mut i = 0;
        while i < body.len() {
            if body[i] == b'\r' && body.get(i + 1) == Some(&b'\n') {
                i += 1;
                continue;
            }
            out.push(body[i]);
            i += 1;
        }
        Ok(out)
    }

    /// Marks a message for deletion; it goes when the session ends with QUIT.
    pub fn dele(&mut self, n: u32) -> Result<(), String> {
        self.command(&format!("DELE {n}")).map(|_| ())
    }

    pub fn quit(mut self) -> Result<(), String> {
        self.command("QUIT").map(|_| ())
    }

    fn command(&mut self, line: &str) -> Result<String, String> {
        self.stream.get_mut().write_all(format!("{line}\r\n").as_bytes()).map_err(io)?;
        self.stream.get_mut().flush().map_err(io)?;
        expect_ok(&mut self.stream)
    }

    /// A dot-terminated response body, dot-stuffing undone.
    fn multiline(&mut self) -> Result<Vec<u8>, String> {
        let mut body = Vec::new();
        let mut line = Vec::new();
        loop {
            line.clear();
            if self.stream.read_until(b'\n', &mut line).map_err(io)? == 0 {
                return Err("The server closed the connection".into());
            }
            if line == b".\r\n" || line == b".\n" {
                return Ok(body);
            }
            body.extend_from_slice(if line.starts_with(b"..") { &line[1..] } else { &line });
        }
    }
}

/// Reads one status line: `+OK …` is the text after it, `-ERR …` an error.
fn expect_ok(stream: &mut impl BufRead) -> Result<String, String> {
    let mut line = String::new();
    if stream.read_line(&mut line).map_err(io)? == 0 {
        return Err("The server closed the connection".into());
    }
    let line = line.trim_end();
    match line.strip_prefix("+OK") {
        Some(rest) => Ok(rest.trim().to_string()),
        None => Err(line.strip_prefix("-ERR").unwrap_or(line).trim().to_string()),
    }
}

fn io(e: std::io::Error) -> String {
    format!("Connection problem: {e}")
}
