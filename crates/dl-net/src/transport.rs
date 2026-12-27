//! Length-prefixed TCP and in-memory transports for `NetMessage` (`DD-2`).

use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::sync::mpsc::{self, Receiver, Sender};

use crate::protocol::NetMessage;

/// Maximum single frame length (64 KiB) to prevent unbounded allocations.
/// Room for a full saved game (89 KB), which the host sends when a peer joins.
const MAX_FRAME_LEN: usize = 128 * 1024;

/// Bidirectional message transport trait.
pub trait NetTransport {
    fn send(&mut self, msg: &NetMessage) -> io::Result<()>;
    fn recv(&mut self) -> io::Result<NetMessage>;
}

/// Length-prefixed TCP transport (`u32` big-endian length + `NetMessage` bytes).
pub struct TcpTransport {
    stream: TcpStream,
}

impl TcpTransport {
    pub fn from_stream(stream: TcpStream) -> io::Result<Self> {
        stream.set_nodelay(true)?;
        Ok(Self { stream })
    }

    pub fn connect<A: ToSocketAddrs>(addr: A) -> io::Result<Self> {
        Self::from_stream(TcpStream::connect(addr)?)
    }

    pub fn listen_one<A: ToSocketAddrs>(addr: A) -> io::Result<Self> {
        let listener = TcpListener::bind(addr)?;
        let (stream, _) = listener.accept()?;
        Self::from_stream(stream)
    }

    /// Non-blocking poll for one incoming `NetMessage`.
    pub fn try_recv(&mut self) -> io::Result<Option<NetMessage>> {
        self.stream.set_nonblocking(true)?;
        let mut len_buf = [0u8; 4];
        let res = match self.stream.peek(&mut len_buf) {
            Ok(4) => {
                let _ = self.stream.set_nonblocking(false);
                self.recv().map(Some)
            }
            // Nothing to read, ever: the other side has closed.
            Ok(0) => Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(_) => Ok(None),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(None),
            Err(e) => Err(e),
        };
        let _ = self.stream.set_nonblocking(false);
        res
    }
}

impl NetTransport for TcpTransport {
    fn send(&mut self, msg: &NetMessage) -> io::Result<()> {
        let payload = msg.encode();
        let len = (payload.len() as u32).to_be_bytes();
        self.stream.write_all(&len)?;
        self.stream.write_all(&payload)?;
        self.stream.flush()
    }

    fn recv(&mut self) -> io::Result<NetMessage> {
        let mut len_buf = [0u8; 4];
        self.stream.read_exact(&mut len_buf)?;
        let len = u32::from_be_bytes(len_buf) as usize;
        if len == 0 || len > MAX_FRAME_LEN {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid frame length",
            ));
        }
        let mut buf = vec![0u8; len];
        self.stream.read_exact(&mut buf)?;
        NetMessage::decode(&buf)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "malformed NetMessage"))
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
        let ping = NetMessage::Ping(99);
        client.send(&ping).unwrap();
        assert_eq!(client.recv().unwrap(), ping);
        handle.join().unwrap();
    }
}
