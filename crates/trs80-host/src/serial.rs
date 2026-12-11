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
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use trs80_core::serial::{control, modem};
use trs80_core::Machine;

/// How much of the conversation to keep.
///
/// A rolling window, so a machine left talking to a socket for an hour cannot grow this
/// without limit. What falls off the front is counted, so a transcript can say it is
/// incomplete rather than being silently short.
const TRANSCRIPT_MAX: usize = 1 << 20;

/// How much a peer that reads slowly may fall behind before what it has not taken is counted
/// as lost: about a minute of 9600 baud.
const PENDING_MAX: usize = 1 << 16;

#[derive(Debug, thiserror::Error)]
pub enum SerialError {
    #[error(transparent)]
    Io(std::io::Error),
    /// The endpoint spelling was not one of the ones that exist.
    #[error("unknown serial endpoint {0:?}; use none, loopback, tcp:HOST:PORT or listen:PORT")]
    Unknown(String),
    /// A failure with the endpoint or file it happened to: "Connection refused" alone does
    /// not say which address was refused.
    #[error("{0}")]
    Named(String),
}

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
    /// A socket, read and written without blocking so a quiet or slow peer never stalls the
    /// machine.
    Tcp(Link),
    /// Waiting for someone to connect.
    Listening(TcpListener),
    /// A dialled peer that hung up. The line is dead, and says so, until another endpoint is
    /// plugged in.
    Closed,
}

/// Which of the [`Endpoint`]s the card is plugged into, without the socket: what a published
/// view can carry, and what a lamp needs to know.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EndpointKind {
    #[default]
    None,
    Loopback,
    Tcp,
    Listening,
    Closed,
}

impl EndpointKind {
    /// One word for it, as `trs80_state serial` reports it.
    pub fn label(self) -> &'static str {
        match self {
            EndpointKind::None => "none",
            EndpointKind::Loopback => "loopback",
            EndpointKind::Tcp => "tcp",
            EndpointKind::Listening => "listening",
            EndpointKind::Closed => "closed",
        }
    }
}

/// Whether an endpoint spelling stays on this computer: nothing, a loopback plug, a listener
/// (which binds 127.0.0.1 only), or a socket dialled to a loopback address.
///
/// Decided from the spelling, never by resolving a name: looking a host up is itself a trip
/// off this computer. So `tcp:localhost:23` is local, and a name that merely resolves to
/// 127.0.0.1 is not.
pub fn stays_local(spec: &str) -> bool {
    let s = spec.trim();
    let Some(addr) = s.strip_prefix("tcp:") else {
        return true;
    };
    let host = match addr.rsplit_once(':') {
        Some((host, _port)) => host,
        None => addr,
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// A connected socket and what goes with it.
#[derive(Debug)]
pub struct Link {
    stream: TcpStream,
    /// Who is on the other end, for what is said when they come and go.
    peer: Option<SocketAddr>,
    /// What a `listen:` endpoint was waiting on, to go back to when this peer leaves.
    listener: Option<TcpListener>,
    /// What the machine sent that the socket has not taken yet.
    pending: Vec<u8>,
}

impl Link {
    fn new(stream: TcpStream, listener: Option<TcpListener>) -> Link {
        Link {
            peer: stream.peer_addr().ok(),
            stream,
            listener,
            pending: Vec::new(),
        }
    }
}

/// Add `bytes` to a rolling window of [`TRANSCRIPT_MAX`] bytes, counting what falls off the
/// front in `dropped`.
fn keep(window: &mut Vec<u8>, dropped: &mut u64, bytes: &[u8]) {
    window.extend_from_slice(bytes);
    if window.len() > TRANSCRIPT_MAX {
        let excess = window.len() - TRANSCRIPT_MAX;
        window.drain(..excess);
        *dropped += excess as u64;
    }
}

/// A peer on the line: carrier and data set ready, and clear to send following the card's
/// request, as a modem's would. TCP left all three deasserted, so software that checks for
/// carrier never saw any.
fn carrier(card: &mut trs80_core::serial::Serial) {
    let mut lines = modem::DSR | modem::CD;
    if card.control() & control::RTS != 0 {
        lines |= modem::CTS;
    }
    card.set_modem(lines);
}

/// Write what the socket will take of `pending` now, keeping the rest for the next pump. An
/// error other than "would block" means the peer has gone.
fn write_pending(out: &mut impl Write, pending: &mut Vec<u8>) -> std::io::Result<()> {
    let mut written = 0;
    let result = loop {
        if written == pending.len() {
            break Ok(());
        }
        match out.write(&pending[written..]) {
            Ok(0) => break Err(ErrorKind::WriteZero.into()),
            Ok(n) => written += n,
            Err(e) if e.kind() == ErrorKind::WouldBlock => break Ok(()),
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => break Err(e),
        }
    };
    pending.drain(..written);
    result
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
            return Ok(Endpoint::Tcp(Link::new(stream, None)));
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
        self.kind().label()
    }

    pub fn kind(&self) -> EndpointKind {
        match self {
            Endpoint::None => EndpointKind::None,
            Endpoint::Loopback => EndpointKind::Loopback,
            Endpoint::Tcp(_) => EndpointKind::Tcp,
            Endpoint::Listening(_) => EndpointKind::Listening,
            Endpoint::Closed => EndpointKind::Closed,
        }
    }

    /// What it is, in a sentence for a person: who is on the other end, or who is awaited.
    pub fn describe(&self) -> String {
        let port = |l: &TcpListener| {
            l.local_addr()
                .map_or_else(|_| "a port".to_string(), |a| a.to_string())
        };
        match self {
            Endpoint::None => "nothing: what the machine sends goes nowhere".into(),
            Endpoint::Loopback => "a loopback plug: what the machine sends comes back".into(),
            Endpoint::Tcp(link) => {
                let who = SerialHost::who(link.peer);
                match &link.listener {
                    Some(l) => format!("{who}, who connected to {}", port(l)),
                    None => format!("{who}, dialled"),
                }
            }
            Endpoint::Listening(l) => format!("listening on {}, nobody connected yet", port(l)),
            Endpoint::Closed => {
                "a dialled peer that hung up: the line is dead until another endpoint is \
                 plugged in"
                    .into()
            }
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
    /// Bytes received from the endpoint, for a front-end that wants to show them. A rolling
    /// window, as the transcript is.
    received: Vec<u8>,
    /// Bytes that fell off the front of `received`.
    received_dropped: u64,
    /// Bytes the machine sent that no peer got: written after one hung up, left unsent when it
    /// did, or dropped by the card because a slice sent more than it holds.
    lost: u64,
    /// The spelling the card was last plugged in with, `none` for nothing, and `None` if
    /// nothing has plugged it in this run. A window saving its settings keeps it, so the
    /// card comes back plugged into the same thing.
    spec: Option<String>,
    /// What was said about peers coming and going, for the tests to count.
    #[cfg(test)]
    said: Vec<String>,
}

impl SerialHost {
    pub fn connect(&mut self, spec: &str) -> Result<(), SerialError> {
        let endpoint = Endpoint::parse(spec)?;
        self.plug(endpoint, spec);
        Ok(())
    }

    /// Plug in an endpoint opened elsewhere, with the spelling that opened it. A window
    /// dials a `tcp:` endpoint off its own thread, since a host that does not answer holds
    /// a connect for as long as the system allows, and hands the socket over with this.
    pub fn plug(&mut self, endpoint: Endpoint, spec: &str) {
        self.endpoint = endpoint;
        self.spec = Some(match self.endpoint {
            Endpoint::None => "none".to_string(),
            _ => spec.trim().to_string(),
        });
        crate::diag::debug(|| format!("serial: plugged into {}", crate::diag::clean(spec)));
    }

    /// The spelling the card was last plugged in with: `none` for nothing, and `None` when
    /// nothing has plugged it in this run.
    pub fn spec(&self) -> Option<&str> {
        self.spec.as_deref()
    }

    /// Move whatever is waiting in each direction. Called once a slice.
    pub fn pump(&mut self, m: &mut Machine) {
        let Some(card) = m.hw.serial.as_mut() else {
            return;
        };
        let cycle = m.cpu.cycles;
        let sent = card.take_sent();
        keep(&mut self.transcript, &mut self.dropped, &sent);
        self.lost += card.take_dropped();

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
            Endpoint::Tcp(link) => {
                carrier(card);

                // What the socket will not take yet waits for the next pump, up to a point.
                link.pending.extend_from_slice(&sent);
                let mut gone = write_pending(&mut link.stream, &mut link.pending).is_err();
                if link.pending.len() > PENDING_MAX {
                    let excess = link.pending.len() - PENDING_MAX;
                    link.pending.drain(..excess);
                    self.lost += excess as u64;
                }
                let mut buf = [0u8; 256];
                while !gone {
                    match link.stream.read(&mut buf) {
                        // The end of the stream: the peer has hung up.
                        Ok(0) => gone = true,
                        Ok(n) => {
                            for &b in &buf[..n] {
                                card.receive(b, cycle);
                            }
                            keep(&mut self.received, &mut self.received_dropped, &buf[..n]);
                        }
                        Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                        Err(e) if e.kind() == ErrorKind::Interrupted => {}
                        Err(_) => gone = true,
                    }
                }
                if gone {
                    // A peer that has gone away is not a reason to stop the machine: a real
                    // serial line does not fail, it loses carrier.
                    card.set_modem(0);
                    self.hang_up();
                }
            }
            Endpoint::Listening(listener) => match listener.accept() {
                Ok((stream, _)) => {
                    let _ = stream.set_nodelay(true);
                    let _ = stream.set_nonblocking(true);
                    self.answer(stream);
                    carrier(card);
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                Err(e) => crate::diag::debug(|| format!("serial: accept failed: {e}")),
            },
            Endpoint::Closed => self.lost += sent.len() as u64,
        }
    }

    /// Take a caller on a `listen:` endpoint, which keeps its listener for when they leave.
    fn answer(&mut self, stream: TcpStream) {
        if let Endpoint::Listening(listener) = std::mem::take(&mut self.endpoint) {
            let link = Link::new(stream, Some(listener));
            let who = Self::who(link.peer);
            self.endpoint = Endpoint::Tcp(link);
            self.say(format!("serial peer {who} connected"));
        }
    }

    /// The peer has gone: a `listen:` endpoint waits for the next one, and a dialled one is
    /// closed. Said once, with whatever it never got.
    fn hang_up(&mut self) {
        if let Endpoint::Tcp(link) = std::mem::take(&mut self.endpoint) {
            let unsent = link.pending.len() as u64;
            self.lost += unsent;
            let who = Self::who(link.peer);
            self.endpoint = match link.listener {
                Some(listener) => Endpoint::Listening(listener),
                None => Endpoint::Closed,
            };
            self.say(match unsent {
                0 => format!("serial peer {who} closed the line"),
                n => {
                    format!("serial peer {who} closed the line; {n} byte(s) it never got are lost")
                }
            });
        }
    }

    fn who(peer: Option<SocketAddr>) -> String {
        peer.map_or_else(|| "on the other end".to_string(), |p| p.to_string())
    }

    /// A peer coming or going: once, as it happens, never once a slice.
    fn say(&mut self, line: String) {
        crate::diag::warn(&line);
        #[cfg(test)]
        self.said.push(line);
    }

    /// Bytes the machine sent that no peer got.
    pub fn lost(&self) -> u64 {
        self.lost
    }

    /// What the machine is plugged into.
    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    /// Everything the machine has sent.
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

    /// Bytes lost off the front of what came back.
    pub fn received_dropped(&self) -> u64 {
        self.received_dropped
    }

    /// Keep bytes that came back, in their rolling window.
    #[cfg(test)]
    fn keep_received(&mut self, bytes: &[u8]) {
        keep(&mut self.received, &mut self.received_dropped, bytes);
    }

    /// Write the transcript out, whole or not at all.
    pub fn save(&self, path: &Path) -> Result<usize, SerialError> {
        crate::files::replace(path, &self.transcript)
            .map_err(|e| SerialError::Named(format!("writing {}: {e}", path.display())))?;
        Ok(self.transcript.len())
    }

    /// Save the transcript and say what happened, in the words every front end uses: how much
    /// went where and what had rolled off, or why it could not be saved, the file named once.
    pub fn save_and_say(&self, path: &Path) -> String {
        match self.save(path) {
            Ok(n) if self.dropped() > 0 => format!(
                "wrote {n} bytes of transcript to {}; {} earlier bytes had rolled off",
                path.display(),
                self.dropped()
            ),
            Ok(n) => format!("wrote {n} bytes of transcript to {}", path.display()),
            // Its own text names the file.
            Err(e) => format!("could not save the serial transcript: {e}"),
        }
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

    /// Pump until `done`, or fail after a second of real time: a socket's other end moves on
    /// its own clock.
    fn pump_until(m: &mut Machine, host: &mut SerialHost, done: impl Fn(&SerialHost) -> bool) {
        for _ in 0..1000 {
            m.run_cycles(600);
            host.pump(m);
            if done(host) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("the endpoint never got there: {}", host.endpoint().label());
    }

    /// A peer that connects raises carrier, and one that leaves drops it. A `listen:`
    /// endpoint then waits again, and takes the next caller. TCP never touched the modem
    /// lines, so carrier-checking software saw no carrier all connection; and the endpoint
    /// gave up its listener on the first accept, so a second caller was refused.
    #[test]
    fn a_listener_raises_carrier_and_takes_the_next_caller() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let mut m = machine();
        let mut host = SerialHost {
            endpoint: Endpoint::Listening(listener),
            ..Default::default()
        };
        m.hw.io_write(0xE8, control::DTR | control::RTS);

        let first = TcpStream::connect(addr).unwrap();
        pump_until(&mut m, &mut host, |h| h.endpoint().label() == "tcp");
        let up = m.hw.io_read(0xE8);
        assert_ne!(up & modem::CD, 0, "carrier while a peer is there");
        assert_ne!(up & modem::DSR, 0, "and data set ready");
        assert_ne!(up & modem::CTS, 0, "and clear to send, following RTS");

        drop(first);
        pump_until(&mut m, &mut host, |h| h.endpoint().label() == "listening");
        let down = m.hw.io_read(0xE8);
        assert_eq!(
            down & (modem::CD | modem::DSR | modem::CTS),
            0,
            "dropped with the peer"
        );
        for _ in 0..20 {
            host.pump(&mut m);
        }

        let mut second = TcpStream::connect(addr).unwrap();
        pump_until(&mut m, &mut host, |h| h.endpoint().label() == "tcp");
        second.write_all(b"Z").unwrap();
        pump_until(&mut m, &mut host, |h| h.received() == b"Z");
        assert_eq!(
            host.said.len(),
            3,
            "each coming and going said once: {:?}",
            host.said
        );
        assert!(host.said[0].ends_with("connected"), "{:?}", host.said);
        assert!(host.said[1].contains("closed"), "{:?}", host.said);
        assert!(host.said[2].ends_with("connected"), "{:?}", host.said);
    }

    /// What the card had to drop, because a slice sent more than it holds, is counted as lost,
    /// as a byte sent to nobody is. The card counted it, and nothing read the count.
    #[test]
    fn what_the_card_drops_is_counted_as_lost() {
        let mut m = machine();
        let mut host = SerialHost::default();
        for _ in 0..4100 {
            m.hw.io_write(0xEB, b'x');
        }
        host.pump(&mut m);
        assert_eq!(host.lost(), 4, "the card holds 4096");
    }

    /// A dialled peer that hangs up leaves the line closed, and says so, and what the
    /// machine sends after that is counted as lost rather than written into nothing. The
    /// endpoint stayed `tcp`, its end of file read as "no data yet", every slice.
    #[test]
    fn a_dialled_peer_hanging_up_closes_the_line() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let mut m = machine();
        let mut host = SerialHost::default();
        host.connect(&format!("tcp:{addr}")).unwrap();
        let (peer, _) = listener.accept().unwrap();
        drop(peer);
        pump_until(&mut m, &mut host, |h| h.endpoint().label() == "closed");
        send(&mut m, b'X', &mut host);
        assert_eq!(host.lost(), 1, "the byte sent to nobody");
        assert_eq!(host.said.len(), 1, "{:?}", host.said);
    }

    /// A socket that takes only part of what is written keeps the rest for the next pump.
    /// `write_all` on a socket that would block dropped the remainder, though the transcript
    /// said it was sent.
    #[test]
    fn what_a_slow_reader_cannot_take_yet_waits() {
        struct Slow(Vec<u8>, usize);
        impl Write for Slow {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                if self.1 == 0 {
                    return Err(ErrorKind::WouldBlock.into());
                }
                let n = b.len().min(self.1);
                self.0.extend_from_slice(&b[..n]);
                self.1 -= n;
                Ok(n)
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut slow = Slow(Vec::new(), 3);
        let mut pending = b"HELLO".to_vec();
        assert!(write_pending(&mut slow, &mut pending).is_ok());
        assert_eq!(
            (slow.0.as_slice(), pending.as_slice()),
            (&b"HEL"[..], &b"LO"[..])
        );
        slow.1 = 10;
        assert!(write_pending(&mut slow, &mut pending).is_ok());
        assert_eq!((slow.0.as_slice(), pending.len()), (&b"HELLO"[..], 0));
    }

    /// What came back is kept in a rolling window, as what was sent is. It grew without a
    /// bound, so a peer left talking for an hour grew it for an hour.
    #[test]
    fn what_came_back_is_bounded() {
        let mut host = SerialHost::default();
        host.keep_received(&vec![b'x'; TRANSCRIPT_MAX + 10]);
        host.keep_received(b"end");
        assert_eq!(host.received().len(), TRANSCRIPT_MAX);
        assert!(host.received().ends_with(b"end"));
        assert_eq!(host.received_dropped(), 13);
    }

    /// The window saves what the card was plugged in with, so it can plug it back in. `none`
    /// is said as `none`, whatever spelling meant it; nothing at all is `None`, which a save
    /// reads as "leave what the file had".
    #[test]
    fn the_host_remembers_what_it_was_plugged_into() {
        let mut host = SerialHost::default();
        assert_eq!(host.spec(), None);
        host.connect(" loopback ").unwrap();
        assert_eq!(host.spec(), Some("loopback"));
        assert_eq!(host.endpoint().kind(), EndpointKind::Loopback);
        host.connect("").unwrap();
        assert_eq!(host.spec(), Some("none"));
        assert!(host.connect("modem").is_err());
        assert_eq!(
            host.spec(),
            Some("none"),
            "a refused spelling changes nothing"
        );
    }

    /// Only the spelling decides, so nothing is looked up to decide it.
    #[test]
    fn an_endpoint_stays_local_only_by_its_spelling() {
        for spec in [
            "none",
            "loopback",
            "listen:2323",
            "tcp:127.0.0.1:23",
            "tcp:localhost:23",
            "tcp:[::1]:23",
        ] {
            assert!(stays_local(spec), "{spec}");
        }
        for spec in [
            "tcp:192.0.2.1:23",
            "tcp:bbs.example:23",
            "tcp:10.0.0.5:2323",
        ] {
            assert!(!stays_local(spec), "{spec}");
        }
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

    /// Saving the transcript says how much went where, or why it could not, in one sentence
    /// every front end uses. It said "wrote N bytes of transcript", with no file and no
    /// "trs80:", and a failure went out bare.
    #[test]
    fn saving_the_transcript_says_what_happened() {
        let mut m = machine();
        let mut host = SerialHost::default();
        for b in b"HI" {
            send(&mut m, *b, &mut host);
        }
        let mut p = std::env::temp_dir();
        p.push(format!("trs80-serial-said-{}.txt", std::process::id()));
        let said = host.save_and_say(&p);
        assert_eq!(
            said,
            format!("wrote 2 bytes of transcript to {}", p.display())
        );
        let _ = std::fs::remove_file(&p);

        let mut nowhere = std::env::temp_dir();
        nowhere.push(format!("trs80-serial-none-{}", std::process::id()));
        nowhere.push("serial.txt");
        let said = host.save_and_say(&nowhere);
        assert!(
            said.starts_with("could not save the serial transcript"),
            "{said}"
        );
        assert_eq!(said.matches("serial.txt").count(), 1, "{said}");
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

    /// What each refusal says, pinned word for word.
    #[test]
    fn every_serial_error_says_what_it_says() {
        let io = || std::io::Error::new(std::io::ErrorKind::NotFound, "gone");
        let said = [
            SerialError::Io(io()),
            SerialError::Unknown("modem".into()),
            SerialError::Named("connecting to tcp:x:1: gone".into()),
        ]
        .map(|e| e.to_string());
        assert_eq!(
            said,
            [
                "gone",
                "unknown serial endpoint \"modem\"; use none, loopback, tcp:HOST:PORT or listen:PORT",
                "connecting to tcp:x:1: gone",
            ]
        );
    }
}
