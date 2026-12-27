//! Getting two machines into one game (`DD-2`): the call, the terms of a new game, and each side's
//! army. Nothing here blocks, so the window stays alive while it waits.
//!
//! The host chooses the map and the money and sends them over. Each side buys and places its own
//! army; the joiner sends theirs to the host, which puts the two on one board and sends back the
//! game that both then play.

use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use dl_net::protocol::NetMessage;
use dl_net::transport::{NetTransport, TcpTransport};
use dl_sim::board::StrategicBoard;

use crate::config::{LauncherConfig, NetMode};
use crate::font::draw_og_paragraph;
use crate::session::{take_army, GameSession};
use crate::shop::{answer, draw_notice};
use crate::viewport::Framebuffer;

/// What two builds must share to play together.
const VERSION: u16 = 15;
/// Marks, in the greeting, a side that is on the debug fight screen.
const DEBUG: u8 = 0x80;

/// The other side of a game, once greeted.
pub struct Peer {
    pub net: TcpTransport,
    /// Which player this side is: the host is the first.
    pub player: usize,
    /// The host's rules, which both sides play by.
    pub drawn_hitboxes: bool,
    pub new_balance: bool,
}

/// What the host chose for a new game.
#[derive(Debug, Clone)]
pub struct Terms {
    pub map_name: String,
    /// The host's map file, which goes to the other side.
    pub map: Vec<u8>,
    pub credits: i32,
    pub moves_limit: i32,
    /// Armies are bought on the board.
    pub fast_buy: bool,
}

/// What the host waits for someone to join.
pub enum Offer {
    New(Terms),
    /// Nothing: the debug screen's host.
    Linking,
    /// A saved game, carried on with.
    Saved(Box<GameSession>, [bool; 2]),
}

/// A game whose armies are being bought: the peer, and their army if it has come first.
pub struct Building {
    pub peer: Peer,
    pub theirs: Option<Vec<u8>>,
}

impl Building {
    /// Takes in what has arrived. An error means that the peer is gone.
    pub fn poll(&mut self) -> Result<(), String> {
        while let Some(message) = receive(&mut self.peer.net)? {
            if let NetMessage::ArmyInfo { units_bytes, .. } = message {
                self.theirs = Some(units_bytes);
            }
        }
        Ok(())
    }
}

enum Stage {
    Listening(TcpListener, Option<Offer>),
    Dialling(Receiver<std::io::Result<TcpStream>>),
    /// Connected; the other side has yet to greet.
    Greeting(Peer, Option<Offer>),
    /// The joiner, waiting to hear what is to be played.
    AwaitingTerms(Peer),
    /// The host, its army placed, waiting for the other one.
    AwaitingArmy(Building, Box<GameSession>),
    /// The joiner, its army sent, waiting for the game.
    AwaitingGame(Peer),
    Over,
}

/// What comes of waiting.
pub enum Arrived {
    /// Two debug fight screens have met.
    Linked(Peer),
    /// Both buy an army under these terms.
    Build(Peer, Terms),
    /// The game begins.
    Play { peer: Peer, session: Box<GameSession>, player_human: [bool; 2], begun: bool },
}

pub struct Lobby {
    stage: Stage,
    text: String,
    debug: bool,
}

fn receive(net: &mut TcpTransport) -> Result<Option<NetMessage>, String> {
    net.try_recv().map_err(|_| "THE OTHER PLAYER HAS LEFT".to_string())
}

fn send(net: &mut TcpTransport, message: &NetMessage) -> Result<(), String> {
    net.send(message).map_err(|_| "THE OTHER PLAYER HAS LEFT".to_string())
}

fn greet(stream: TcpStream, player: usize, cfg: &LauncherConfig, debug: bool) -> Result<Peer, String> {
    let mut net = stream
        .set_nonblocking(false)
        .and_then(|()| TcpTransport::from_stream(stream))
        .map_err(|e| format!("CONNECTION: {e}"))?;
    let (drawn_hitboxes, new_balance) = (cfg.drawn_hitboxes, cfg.new_balance);
    let role = player as u8 | if debug { DEBUG } else { 0 };
    send(&mut net, &NetMessage::Handshake { version: VERSION, role, drawn_hitboxes, new_balance })?;
    Ok(Peer { net, player, drawn_hitboxes, new_balance })
}

/// This machine's address on its own network. Nothing is sent to find it.
pub fn own_address() -> Option<String> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("10.254.254.254:1").ok()?;
    Some(socket.local_addr().ok()?.ip().to_string())
}

/// Calls until someone answers, or until the lobby is left.
fn dial(address: String) -> Receiver<std::io::Result<TcpStream>> {
    let (tell, told) = mpsc::channel();
    std::thread::spawn(move || loop {
        let call = TcpStream::connect(address.as_str());
        let answered = call.is_ok();
        if tell.send(call).is_err() || answered {
            return;
        }
        std::thread::sleep(Duration::from_millis(500));
    });
    told
}

impl Lobby {
    /// Waits for someone to join.
    pub fn host(cfg: &LauncherConfig, offer: Offer) -> Result<Self, String> {
        let NetMode::Host(address) = &cfg.net_mode else {
            return Err("NOT HOSTING".to_string());
        };
        let listener = TcpListener::bind(address.as_str())
            .and_then(|l| l.set_nonblocking(true).map(|()| l))
            .map_err(|e| format!("HOST {address}: {e}"))?;
        let port = address.rsplit(':').next().unwrap_or_default();
        Ok(Self {
            debug: false,
            stage: Stage::Listening(listener, Some(offer)),
            text: format!(
                "WAITING FOR THE OTHER PLAYER AT {} PORT {port}",
                own_address().unwrap_or_default()
            ),
        })
    }

    pub fn join(cfg: &LauncherConfig) -> Result<Self, String> {
        let NetMode::Join(address) = &cfg.net_mode else {
            return Err("NOT JOINING".to_string());
        };
        Ok(Self { stage: Stage::Dialling(dial(address.clone())), text: format!("CALLING {address}"), debug: false })
    }

    /// Meets another debug fight screen, waiting or calling as the settings say.
    pub fn link(cfg: &LauncherConfig) -> Result<Self, String> {
        let mut lobby = match cfg.net_mode {
            NetMode::Host(_) => Self::host(cfg, Offer::Linking)?,
            _ => Self::join(cfg)?,
        };
        lobby.debug = true;
        Ok(lobby)
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// The host has placed its army and waits for the other.
    pub fn awaiting_army(building: Building, session: GameSession) -> Self {
        Self {
            stage: Stage::AwaitingArmy(building, Box::new(session)),
            text: "WAITING FOR THE OTHER ARMY".to_string(),
            debug: false,
        }
    }

    /// The joiner sends its army and waits for the game.
    pub fn send_army(mut peer: Peer, army: Vec<u8>) -> Result<Self, String> {
        send(&mut peer.net, &NetMessage::ArmyInfo { player: peer.player as u8, units_bytes: army })?;
        let text = "WAITING FOR THE HOST'S ARMY".to_string();
        Ok(Self { stage: Stage::AwaitingGame(peer), text, debug: false })
    }

    /// Moves on as far as what has arrived allows. An error ends the wait.
    pub fn poll(&mut self, cfg: &LauncherConfig) -> Result<Option<Arrived>, String> {
        match std::mem::replace(&mut self.stage, Stage::Over) {
            Stage::Listening(listener, offer) => match listener.accept() {
                Ok((stream, _)) => self.stage = Stage::Greeting(greet(stream, 0, cfg, self.debug)?, offer),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    self.stage = Stage::Listening(listener, offer);
                }
                Err(e) => return Err(format!("HOST: {e}")),
            },
            Stage::Dialling(told) => match told.try_recv() {
                Ok(Ok(stream)) => self.stage = Stage::Greeting(greet(stream, 1, cfg, self.debug)?, None),
                // Nobody there yet.
                _ => self.stage = Stage::Dialling(told),
            },
            Stage::Greeting(mut peer, mut offer) => match receive(&mut peer.net)? {
                Some(NetMessage::Handshake { version: VERSION, role, drawn_hitboxes, new_balance }) => {
                    if (role & DEBUG != 0) != self.debug {
                        return Err("THE OTHER SIDE IS NOT ON THE SAME SCREEN".to_string());
                    }
                    if peer.player == 1 {
                        (peer.drawn_hitboxes, peer.new_balance) = (drawn_hitboxes, new_balance);
                    }
                    if self.debug {
                        return Ok(Some(Arrived::Linked(peer)));
                    }
                    if peer.player == 1 {
                        self.stage = Stage::AwaitingTerms(peer);
                        return Ok(None);
                    }
                    return Ok(match offer.take() {
                        Some(Offer::New(terms)) => {
                            let Terms { map_name, map, credits, moves_limit, fast_buy } = terms.clone();
                            send(&mut peer.net, &NetMessage::SetupInfo { map_name, map, credits, moves_limit, fast_buy })?;
                            Some(Arrived::Build(peer, terms))
                        }
                        Some(Offer::Saved(session, player_human)) => {
                            Some(Arrived::Play { peer, session, player_human, begun: true })
                        }
                        Some(Offer::Linking) | None => None,
                    });
                }
                Some(_) => return Err("THE OTHER SIDE RUNS ANOTHER VERSION".to_string()),
                None => self.stage = Stage::Greeting(peer, offer),
            },
            Stage::AwaitingTerms(mut peer) => match receive(&mut peer.net)? {
                Some(NetMessage::SetupInfo { map_name, map, credits, moves_limit, fast_buy }) => {
                    return Ok(Some(Arrived::Build(peer, Terms { map_name, map, credits, moves_limit, fast_buy })));
                }
                // The host carries on with a saved game.
                Some(NetMessage::StateSnapshot(bytes)) => return joined(peer, &bytes).map(Some),
                _ => self.stage = Stage::AwaitingTerms(peer),
            },
            Stage::AwaitingArmy(mut building, mut session) => {
                building.poll()?;
                let Some(army) = building.theirs.take() else {
                    self.stage = Stage::AwaitingArmy(building, session);
                    return Ok(None);
                };
                session = Box::new(with_army(session, &army)?);
                return Ok(Some(Arrived::Play {
                    peer: building.peer,
                    session,
                    player_human: [true, true],
                    begun: false,
                }));
            }
            Stage::AwaitingGame(mut peer) => match receive(&mut peer.net)? {
                Some(NetMessage::StateSnapshot(bytes)) => return joined(peer, &bytes).map(Some),
                _ => self.stage = Stage::AwaitingGame(peer),
            },
            Stage::Over => {}
        }
        Ok(None)
    }

    pub fn render(&self, fb: &mut Framebuffer) {
        fb.clear(0);
        draw_notice(fb, &self.text, false);
        draw_og_paragraph(fb, 96, 180, 260, "OK GIVES UP");
    }

    /// Whether a click there gives the wait up.
    pub fn gives_up(x: i32, y: i32) -> bool {
        answer(false, x, y).is_some()
    }
}

/// The host's board with the joiner's army put on it.
pub fn with_army(mine: Box<GameSession>, theirs: &[u8]) -> Result<GameSession, String> {
    let mut board: StrategicBoard = mine.board.clone();
    take_army(&mut board, 1, theirs)?;
    let mut session = GameSession::from_board(board);
    session.moves_per_turn_limit = mine.moves_per_turn_limit;
    session.moves_remaining = mine.moves_remaining;
    Ok(session)
}

/// The game as the host sent it.
fn joined(peer: Peer, bytes: &[u8]) -> Result<Arrived, String> {
    let session = dl_assets::save::SavedGame::parse(bytes)
        .and_then(|saved| GameSession::from_saved_game(&saved))
        .map_err(|e| format!("HOST GAME: {e}"))?;
    Ok(Arrived::Play { peer, session: Box::new(session), player_human: [true, true], begun: true })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(mode: NetMode) -> LauncherConfig {
        let args = ["dl-app", "--game-dir", concat!(env!("CARGO_MANIFEST_DIR"), "/../../../game")].map(String::from);
        let mut cfg = LauncherConfig::load(&args, &std::env::temp_dir().join("dl-app-lobby.cfg")).unwrap();
        cfg.net_mode = mode;
        cfg
    }

    fn until(lobby: &mut Lobby, cfg: &LauncherConfig) -> Option<Arrived> {
        for _ in 0..400 {
            if let Some(arrived) = lobby.poll(cfg).unwrap() {
                return Some(arrived);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }

    #[test]
    fn a_joiner_gets_the_hosts_terms_and_rules() {
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let mut hosting = config(NetMode::Host(format!("127.0.0.1:{port}")));
        hosting.new_balance = true;
        let joining = config(NetMode::Join(format!("127.0.0.1:{port}")));
        let terms = Terms { map_name: "SMALL01.MAP".to_string(), map: vec![7; 16012], credits: 700, moves_limit: 5, fast_buy: true };
        let mut host = Lobby::host(&hosting, Offer::New(terms)).unwrap();
        let mut join = Lobby::join(&joining).unwrap();
        let other = std::thread::spawn(move || until(&mut join, &joining));
        let Some(Arrived::Build(hosts_peer, _)) = until(&mut host, &hosting) else { panic!("no joiner") };
        let Some(Arrived::Build(peer, terms)) = other.join().unwrap() else { panic!("no terms") };
        assert_eq!((terms.map_name.as_str(), terms.credits, terms.moves_limit), ("SMALL01.MAP", 700, 5));
        assert_eq!(terms.map, vec![7; 16012]);
        assert_eq!((hosts_peer.player, peer.player, peer.new_balance), (0, 1, true));

        // A lost peer is noticed.
        drop(hosts_peer);
        let mut waiting = Lobby::send_army(peer, vec![1, 2, 3]);
        let lost = (0..400).any(|_| {
            std::thread::sleep(Duration::from_millis(5));
            waiting.as_mut().map_or(true, |lobby| lobby.poll(&hosting).is_err())
        });
        assert!(lost);
    }
}
