//! Length-prefixed TCP and in-memory transports for `NetMessage` (`DD-2`).

use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crate::protocol::NetMessage;

/// How often each side lets the other know that it is still there.
const HEARTBEAT: Duration = Duration::from_secs(2);
/// After how long a silence the other side counts as gone.
const SILENCE: Duration = Duration::from_secs(15);

/// Maximum single frame length (64 KiB) to prevent unbounded allocations.
/// Room for a full saved game (89 KB), which the host sends when a peer joins.
const MAX_FRAME_LEN: usize = 128 * 1024;

/// Bidirectional message transport trait.
pub trait NetTransport {
    fn send(&mut self, msg: &NetMessage) -> io::Result<()>;
    fn recv(&mut self) -> io::Result<NetMessage>;
}

/// Length-prefixed TCP transport (`u32` big-endian length + `NetMessage` bytes).
///
/// Threads of its own read what comes and send a heartbeat, so that neither a game that is busy
/// drawing nor one that is waiting for a player looks as if it were gone.
pub struct TcpTransport {
    stream: Arc<Mutex<TcpStream>>,
    heard: Receiver<NetMessage>,
    last_heard: Arc<Mutex<Instant>>,
    silence: Duration,
}

fn write_frame(stream: &Mutex<TcpStream>, msg: &NetMessage) -> io::Result<()> {
    let payload = msg.encode();
    let mut frame = (payload.len() as u32).to_be_bytes().to_vec();
    frame.extend(payload);
    let mut stream = stream.lock().unwrap_or_else(PoisonError::into_inner);
    stream.write_all(&frame)?;
    stream.flush()
}

fn read_frame(stream: &mut TcpStream) -> io::Result<NetMessage> {
    let mut len_buf = [0u8; 4];
    stream.read_exact(&mut len_buf)?;
    let len = u32::from_be_bytes(len_buf) as usize;
    if len == 0 || len > MAX_FRAME_LEN {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid frame length"));
    }
    let mut buf = vec![0u8; len];
    stream.read_exact(&mut buf)?;
    NetMessage::decode(&buf).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "malformed NetMessage"))
}

impl TcpTransport {
    pub fn from_stream(stream: TcpStream) -> io::Result<Self> {
        Self::with_times(stream, HEARTBEAT, SILENCE)
    }

    fn with_times(stream: TcpStream, heartbeat: Duration, silence: Duration) -> io::Result<Self> {
        stream.set_nodelay(true)?;
        // A peer that takes nothing in must not hold the game up for ever.
        stream.set_write_timeout(Some(silence))?;
        let mut reader = stream.try_clone()?;
        let stream = Arc::new(Mutex::new(stream));
        let last_heard = Arc::new(Mutex::new(Instant::now()));
        let (tell, heard) = mpsc::channel();
        let clock = Arc::clone(&last_heard);
        thread::spawn(move || {
            while let Ok(msg) = read_frame(&mut reader) {
                *clock.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now();
                if !matches!(msg, NetMessage::Ping(_)) && tell.send(msg).is_err() {
                    break;
                }
            }
        });
        let writer = Arc::downgrade(&stream);
        thread::spawn(move || {
            // Until the game drops the connection, or it breaks.
            while let Some(stream) = writer.upgrade() {
                if write_frame(&stream, &NetMessage::Ping(0)).is_err() {
                    break;
                }
                drop(stream);
                thread::sleep(heartbeat);
            }
        });
        Ok(Self { stream, heard, last_heard, silence })
    }

    pub fn connect<A: ToSocketAddrs>(addr: A) -> io::Result<Self> {
        Self::from_stream(TcpStream::connect(addr)?)
    }

    pub fn listen_one<A: ToSocketAddrs>(addr: A) -> io::Result<Self> {
        let listener = TcpListener::bind(addr)?;
        let (stream, _) = listener.accept()?;
        Self::from_stream(stream)
    }

    fn silent_for(&self) -> Duration {
        self.last_heard.lock().unwrap_or_else(PoisonError::into_inner).elapsed()
    }

    /// The next message, if one has come. An error means that the other side is gone; everything
    /// it said before that is given out first.
    pub fn try_recv(&mut self) -> io::Result<Option<NetMessage>> {
        match self.heard.try_recv() {
            Ok(msg) => Ok(Some(msg)),
            Err(TryRecvError::Disconnected) => Err(io::ErrorKind::ConnectionAborted.into()),
            Err(TryRecvError::Empty) if self.silent_for() > self.silence => Err(io::ErrorKind::TimedOut.into()),
            Err(TryRecvError::Empty) => Ok(None),
        }
    }
}

impl Drop for TcpTransport {
    fn drop(&mut self) {
        // The reading thread holds the connection open otherwise.
        let stream = self.stream.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = stream.shutdown(std::net::Shutdown::Both);
    }
}

impl NetTransport for TcpTransport {
    fn send(&mut self, msg: &NetMessage) -> io::Result<()> {
        write_frame(&self.stream, msg)
    }

    fn recv(&mut self) -> io::Result<NetMessage> {
        loop {
            match self.heard.recv_timeout(self.silence) {
                Ok(msg) => return Ok(msg),
                Err(RecvTimeoutError::Disconnected) => return Err(io::ErrorKind::ConnectionAborted.into()),
                Err(RecvTimeoutError::Timeout) if self.silent_for() > self.silence => {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }
}

/// Deterministic in-memory transport pair for local multiplayer and tests.
pub struct MemoryTransport {
    tx: Sender<Vec<u8>>,
    rx: Receiver<Vec<u8>>,
}

impl MemoryTransport {
    pub fn pair() -> (Self, Self) {
        let (tx_a, rx_b) = mpsc::channel();
        let (tx_b, rx_a) = mpsc::channel();
        (Self { tx: tx_a, rx: rx_a }, Self { tx: tx_b, rx: rx_b })
    }
}

impl NetTransport for MemoryTransport {
    fn send(&mut self, msg: &NetMessage) -> io::Result<()> {
        self.tx
            .send(msg.encode())
            .map_err(|e| io::Error::new(io::ErrorKind::BrokenPipe, e.to_string()))
    }

    fn recv(&mut self) -> io::Result<NetMessage> {
        let bytes = self
            .rx
            .recv()
            .map_err(|e| io::Error::new(io::ErrorKind::UnexpectedEof, e.to_string()))?;
        NetMessage::decode(&bytes)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "malformed NetMessage"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{OgMovePacket, OPCODE_MOVE};

    #[test]
    fn memory_transport_exchanges_messages() {
        let (mut a, mut b) = MemoryTransport::pair();
        let msg = NetMessage::StrategicMove(OgMovePacket {
            opcode: OPCODE_MOVE,
            from_x: 4,
            from_y: 5,
            to_x: 6,
            to_y: 5,
        });
        a.send(&msg).unwrap();
        assert_eq!(b.recv().unwrap(), msg);
    }

    #[test]
    fn tcp_transport_loopback_roundtrip() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut server = TcpTransport::from_stream(stream).unwrap();
            let msg = server.recv().unwrap();
            server.send(&msg).unwrap();
        });

        let mut client = TcpTransport::connect(addr).unwrap();
        let ping = NetMessage::Chat("ECHO".into());
        client.send(&ping).unwrap();
        assert_eq!(client.recv().unwrap(), ping);
        handle.join().unwrap();
    }

    fn linked() -> (TcpTransport, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let there = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let short = Duration::from_millis(40);
        (TcpTransport::with_times(listener.accept().unwrap().0, short, 10 * short).unwrap(), there)
    }

    /// Polls until something comes, or the other side is gone.
    fn next(transport: &mut TcpTransport) -> io::Result<NetMessage> {
        loop {
            if let Some(msg) = transport.try_recv()? {
                return Ok(msg);
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_peer_that_leaves_is_noticed_after_its_last_words() {
        let (mut here, there) = linked();
        let mut there = TcpTransport::from_stream(there).unwrap();
        there.send(&NetMessage::Chat("BYE".into())).unwrap();
        there.send(&NetMessage::EndTurn).unwrap();
        drop(there);
        assert_eq!(next(&mut here).unwrap(), NetMessage::Chat("BYE".into()));
        assert_eq!(next(&mut here).unwrap(), NetMessage::EndTurn);
        assert_eq!(next(&mut here).unwrap_err().kind(), io::ErrorKind::ConnectionAborted);
    }

    #[test]
    fn a_silent_peer_is_gone_and_a_quiet_one_is_not() {
        let (mut here, silent) = linked();
        assert_eq!(next(&mut here).unwrap_err().kind(), io::ErrorKind::TimedOut);
        drop(silent);
        let (mut here, quiet) = linked();
        let quiet = TcpTransport::with_times(quiet, Duration::from_millis(40), SILENCE).unwrap();
        let since = Instant::now();
        while since.elapsed() < Duration::from_millis(900) {
            assert!(here.try_recv().unwrap().is_none());
            thread::sleep(Duration::from_millis(10));
        }
        drop(quiet);
    }
}
