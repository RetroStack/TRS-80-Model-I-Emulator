//! What is on the other end of the RS-232 card.
//!
//! The core models the UART; this decides where its bytes go and where the bytes it
//! receives come from. Three answers are useful and none of them needs a dependency:
//! nothing at all, the card's own transmit wired back to its receive, and a TCP socket.
//!
//! A serial line is the one part of this machine with no natural record of what
//! happened, so everything the machine sends is also kept as a transcript. That is what
//! makes a session with a modem or a terminal programme reviewable afterwards.

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use trs80_core::serial::{control, modem};
use trs80_core::Machine;

/// How much of the conversation to keep.
///
/// A rolling window, so a machine left talking to a socket for an hour cannot grow this
/// without limit. What falls off the front is counted, so a transcript can say it is
/// incomplete rather than being silently short.
const TRANSCRIPT_MAX: usize = 1 << 20;

#[derive(Debug)]
pub enum SerialError {
    Io(std::io::Error),
    /// The endpoint spelling was not one of the ones that exist.
    Unknown(String),
    /// A failure with the endpoint or file it happened to: "Connection refused" alone does
    /// not say which address was refused.
    Named(String),
}

impl std::fmt::Display for SerialError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SerialError::Io(e) => write!(f, "{e}"),
            SerialError::Named(m) => f.write_str(m),
            SerialError::Unknown(s) => write!(
                f,
                "unknown serial endpoint {s:?}; use none, loopback, \
                 tcp:HOST:PORT or listen:PORT"
            ),
        }
    }
}

impl std::error::Error for SerialError {}

impl From<std::io::Error> for SerialError {
    fn from(e: std::io::Error) -> Self {
        SerialError::Io(e)
    }
}

/// What the card is plugged into.
#[derive(Debug, Default)]
pub enum Endpoint {
    /// Nothing. The machine can transmit; nothing ever comes back.
    #[default]
    None,
    /// `TXD` wired to `RXD`, which is what a loopback plug does and the cheapest way to
    /// check a driver end to end.
    Loopback,
    /// A socket, read without blocking so a quiet peer never stalls the machine.
    Tcp(TcpStream),
    /// Waiting for someone to connect.
    Listening(TcpListener),
}

impl Endpoint {
    /// Parse a command-line spelling.
    pub fn parse(spec: &str) -> Result<Endpoint, SerialError> {
        let s = spec.trim();
        if s.eq_ignore_ascii_case("none") || s.is_empty() {
            return Ok(Endpoint::None);
        }
        if s.eq_ignore_ascii_case("loopback") || s.eq_ignore_ascii_case("loop") {
            return Ok(Endpoint::Loopback);
        }
        if let Some(addr) = s.strip_prefix("tcp:") {
            let named =
                |e: std::io::Error| SerialError::Named(format!("connecting to tcp:{addr}: {e}"));
            let stream = TcpStream::connect(addr).map_err(named)?;
            stream.set_nodelay(true).map_err(named)?;
            stream.set_nonblocking(true).map_err(named)?;
            return Ok(Endpoint::Tcp(stream));
        }
        if let Some(port) = s.strip_prefix("listen:") {
            // Not `unwrap_or(0)`: port 0 means "any free port", so `listen:hhtp` used
            // to bind something the caller could not predict and report success.
            let port: u16 = port
                .trim()
                .parse()
                .map_err(|_| SerialError::Unknown(spec.to_string()))?;
            let named = |e: std::io::Error| {
                SerialError::Named(format!("listening on 127.0.0.1:{port}: {e}"))
            };
            let listener = TcpListener::bind(("127.0.0.1", port)).map_err(named)?;
            listener.set_nonblocking(true).map_err(named)?;
            return Ok(Endpoint::Listening(listener));
        }
        Err(SerialError::Unknown(spec.to_string()))
    }

    pub fn label(&self) -> &'static str {
        match self {
            Endpoint::None => "none",
            Endpoint::Loopback => "loopback",
            Endpoint::Tcp(_) => "tcp",
            Endpoint::Listening(_) => "listening",
        }
    }
}

/// The host side of the serial card.
#[derive(Default)]
pub struct SerialHost {
    pub endpoint: Endpoint,
    /// Everything the machine has sent, oldest first.
    transcript: Vec<u8>,
    /// Bytes that fell off the front of the transcript.
    dropped: u64,
    /// Bytes received from the endpoint, for a front-end that wants to show them.
    received: Vec<u8>,
}

impl SerialHost {
    pub fn connect(&mut self, spec: &str) -> Result<(), SerialError> {
        self.endpoint = Endpoint::parse(spec)?;
        crate::diag::debug(|| format!("serial: plugged into {}", crate::diag::clean(spec)));
        Ok(())
    }

    /// Move whatever is waiting in each direction. Called once a slice.
    pub fn pump(&mut self, m: &mut Machine) {
        let Some(card) = m.hw.serial.as_mut() else {
            return;
        };
        let cycle = m.cpu.cycles;
        let sent = card.take_sent();
        if !sent.is_empty() {
            self.transcript.extend_from_slice(&sent);
            if self.transcript.len() > TRANSCRIPT_MAX {
                let excess = self.transcript.len() - TRANSCRIPT_MAX;
                self.transcript.drain(..excess);
                self.dropped += excess as u64;
            }
        }

        match &mut self.endpoint {
            Endpoint::None => {}
            Endpoint::Loopback => {
                // A loopback plug is not just TXD tied to RXD: it ties RTS to CTS and
                // DTR to DSR and CD, which is the whole reason one is useful for
                // testing. Without it those three read permanently deasserted, and a
                // driver that waits for CTS before sending waits for ever — against a
                // configuration whose entire purpose is that everything is connected.
                let out = card.control();
                let mut modem = 0u8;
                if out & control::RTS != 0 {
                    modem |= modem::CTS;
                }
                if out & control::DTR != 0 {
                    modem |= modem::DSR | modem::CD;
                }
                card.set_modem(modem);
                for b in sent {
                    card.receive(b, cycle);
                }
            }
            Endpoint::Tcp(stream) => {
                if !sent.is_empty() {
                    // A peer that has gone away is not a reason to stop the machine: a
                    // real serial line does not fail, it just goes quiet.
                    let _ = stream.write_all(&sent);
                }
                let mut buf = [0u8; 256];
                loop {
                    match stream.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            for &b in &buf[..n] {
                                card.receive(b, cycle);
                            }
                            self.received.extend_from_slice(&buf[..n]);
                        }
                        Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                        Err(_) => break,
                    }
                }
            }
            Endpoint::Listening(listener) => {
                if let Ok((stream, peer)) = listener.accept() {
                    crate::diag::debug(|| format!("serial: {peer} connected"));
                    let _ = stream.set_nodelay(true);
                    let _ = stream.set_nonblocking(true);
                    self.endpoint = Endpoint::Tcp(stream);
                }
            }
        }
    }

    /// Everything the machine has sent.
    /// What the machine is plugged into.
    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    pub fn transcript(&self) -> &[u8] {
        &self.transcript
    }

    /// Everything that came back.
    pub fn received(&self) -> &[u8] {
        &self.received
    }

    /// Bytes lost off the front of the transcript.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Write the transcript out, whole or not at all.
    pub fn save(&self, path: &Path) -> Result<usize, SerialError> {
        crate::files::replace(path, &self.transcript)
            .map_err(|e| SerialError::Named(format!("writing {}: {e}", path.display())))?;
        Ok(self.transcript.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `listen:` used to `unwrap_or(0)` its port, and port 0 means "any free port" —
    /// so a typo bound a listener on a number the caller could not predict and then
    /// reported success. Nothing to connect to, and no error to explain why.
    #[test]
    fn a_listen_endpoint_with_an_unparseable_port_is_refused() {
        for spec in ["listen:abc", "listen:", "listen:99999", "listen:-1"] {
            assert!(
                matches!(Endpoint::parse(spec), Err(SerialError::Unknown(_))),
                "{spec} should be refused"
            );
        }
    }
    use trs80_core::serial::{format, status};
    use trs80_core::Bus;
    use trs80_core::{EiConfig, MachineConfig, Roms};

    fn machine() -> Machine {
        let cfg = MachineConfig {
            ei: Some(EiConfig {
                rs232: true,
                ..EiConfig::default()
            }),
            ..MachineConfig::ei_48k()
        };
        let mut m = Machine::new(cfg, Roms::embedded()).expect("valid configuration");
        // 9600 baud both ways, 8N1.
        m.hw.io_write(0xE9, 0xEE);
        m.hw.io_write(0xEA, format::WORD_LEN | format::PARITY_INHIBIT);
        m
    }

    /// Send a byte and let the wire carry it.
    fn send(m: &mut Machine, b: u8, host: &mut SerialHost) {
        m.hw.io_write(0xEB, b);
        m.run_cycles(trs80_core::CPU_HZ / 9600 * 12);
        host.pump(m);
    }

    /// A loopback plug ties RTS to CTS and DTR to DSR and CD, not just TXD to RXD.
    ///
    /// The card latched the three outgoing lines and nothing ever read them, so the four
    /// modem inputs stayed deasserted even here — and a driver that waits for CTS before
    /// sending waits for ever, against the one configuration where everything is by
    /// definition connected.
    #[test]
    fn a_loopback_plug_ties_the_modem_lines_back_too() {
        let mut m = machine();
        let mut host = SerialHost {
            endpoint: Endpoint::Loopback,
            ..Default::default()
        };

        m.hw.io_write(0xE8, control::DTR | control::RTS);
        host.pump(&mut m);
        let up = m.hw.io_read(0xE8);
        assert_ne!(up & modem::CTS, 0, "RTS should come back as CTS");
        assert_ne!(up & modem::DSR, 0, "DTR should come back as DSR");
        assert_ne!(up & modem::CD, 0, "DTR should come back as CD");

        // And they follow the outputs down again.
        m.hw.io_write(0xE8, 0);
        host.pump(&mut m);
        let down = m.hw.io_read(0xE8);
        assert_eq!(down & (modem::CTS | modem::DSR | modem::CD), 0);
        // The three bits with no buffer behind them float high either way.
        assert_eq!(down & modem::UNDRIVEN, modem::UNDRIVEN);
    }

    #[test]
    fn a_loopback_plug_gives_back_what_was_sent() {
        let mut m = machine();
        let mut host = SerialHost {
            endpoint: Endpoint::Loopback,
            ..Default::default()
        };
        send(&mut m, b'H', &mut host);
        m.run_cycles(trs80_core::CPU_HZ / 9600 * 12);
        assert!(m.hw.io_read(0xEA) & status::DATA_RECEIVED != 0);
        assert_eq!(m.hw.io_read(0xEB), b'H');
        assert_eq!(host.transcript(), b"H");
    }

    #[test]
    fn with_nothing_plugged_in_nothing_comes_back() {
        let mut m = machine();
        let mut host = SerialHost::default();
        send(&mut m, b'?', &mut host);
        m.run_cycles(trs80_core::CPU_HZ);
        assert_eq!(m.hw.io_read(0xEA) & status::DATA_RECEIVED, 0);
        // But it is still on the record.
        assert_eq!(host.transcript(), b"?");
    }

    #[test]
    fn the_endpoint_spellings_are_named_rather_than_guessed() {
        assert!(matches!(Endpoint::parse("none"), Ok(Endpoint::None)));
        assert!(matches!(
            Endpoint::parse("loopback"),
            Ok(Endpoint::Loopback)
        ));
        assert!(matches!(Endpoint::parse(""), Ok(Endpoint::None)));
        let e = Endpoint::parse("serial0").unwrap_err().to_string();
        assert!(e.contains("loopback"), "{e}");
    }

    /// Two ends of a socket, with the machine on one of them.
    #[test]
    fn a_socket_carries_the_conversation_both_ways() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let peer = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut buf = [0u8; 2];
            s.read_exact(&mut buf).unwrap();
            s.write_all(b"OK").unwrap();
            buf
        });

        let mut m = machine();
        let mut host = SerialHost::default();
        host.connect(&format!("tcp:{addr}")).unwrap();
        send(&mut m, b'A', &mut host);
        send(&mut m, b'T', &mut host);
        assert_eq!(&peer.join().unwrap(), b"AT");

        // The reply takes a moment to cross the socket, and then a character-time each
        // to come off the wire — so the poll has to be finer than a character, exactly
        // as a real driver's would be. Poll more slowly than that and the second byte
        // overwrites the first, which is what OVERRUN means.
        let mut got = Vec::new();
        for _ in 0..2000 {
            m.run_cycles(600);
            host.pump(&mut m);
            if m.hw.io_read(0xEA) & status::DATA_RECEIVED != 0 {
                got.push(m.hw.io_read(0xEB));
                if got.len() == 2 {
                    break;
                }
            }
        }
        assert_eq!(got, b"OK", "the socket's reply never reached the machine");
        assert_eq!(host.transcript(), b"AT");
        assert_eq!(host.received(), b"OK");
    }

    /// An endpoint that cannot be reached, and a log that cannot be written, are named. The
    /// io error went through bare, so `--serial tcp:…` that nobody answered said only
    /// "Connection refused (os error 61)".
    #[test]
    fn an_endpoint_or_a_log_that_fails_is_named() {
        let e = Endpoint::parse("tcp:127.0.0.1:1").unwrap_err();
        assert!(e.to_string().contains("tcp:127.0.0.1:1"), "{e}");

        let mut p = std::env::temp_dir();
        p.push(format!("trs80-serial-none-{}", std::process::id()));
        p.push("serial.txt");
        let e = SerialHost::default().save(&p).unwrap_err();
        assert!(e.to_string().contains("serial.txt"), "{e}");
    }

    #[test]
    fn the_transcript_can_be_written_out() {
        let mut m = machine();
        let mut host = SerialHost::default();
        for b in b"HELLO" {
            send(&mut m, *b, &mut host);
        }
        let mut p = std::env::temp_dir();
        p.push(format!("trs80-serial-{}.txt", std::process::id()));
        assert_eq!(host.save(&p).unwrap(), 5);
        assert_eq!(std::fs::read(&p).unwrap(), b"HELLO");
        let _ = std::fs::remove_file(&p);
    }
}
