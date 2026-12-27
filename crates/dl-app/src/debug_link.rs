//! The connection of the debug fight screen. The host's screen decides the fight; the two stay
//! connected from one fight to the next.

use dl_net::protocol::NetMessage;
use dl_net::transport::NetTransport;

use crate::config::{LauncherConfig, NetMode};
use crate::debug_fight::{DebugFight, Network};
use crate::lobby::{Arrived, Lobby, Peer};

#[derive(Default)]
pub struct DebugLink {
    lobby: Option<Lobby>,
    peer: Option<Peer>,
    /// How the screen was set when this began: changing it there drops the connection.
    made_for: Option<(Network, String)>,
    /// Fights started over this connection, which tells their packets apart.
    fights: u32,
}

/// What pressing start comes to.
pub enum Start {
    /// Fight on this machine alone.
    Alone,
    /// Fight with the other machine, which has been told.
    Together(Peer, u32),
    /// Not yet.
    Wait,
}

impl DebugLink {
    /// What is to be shown under the network settings.
    fn say(&self, setup: &mut DebugFight) {
        setup.link_status = match (&self.lobby, &self.peer) {
            (Some(lobby), _) => lobby.text().to_string(),
            (None, Some(peer)) if peer.player == 0 => "CONNECTED: START WHEN READY".to_string(),
            (None, Some(_)) => "CONNECTED: THE HOST STARTS".to_string(),
            (None, None) => String::new(),
        };
    }

    /// The start button.
    pub fn start(&mut self, setup: &mut DebugFight, cfg: &mut LauncherConfig) -> Result<Start, String> {
        if setup.network == Network::Off {
            return Ok(Start::Alone);
        }
        if let Some(peer) = self.peer.take() {
            if peer.player == 1 {
                self.peer = Some(peer);
                return Ok(Start::Wait);
            }
            let mut peer = peer;
            self.fights += 1;
            let message = NetMessage::DebugFight { fight: self.fights, setup: setup.to_wire() };
            if peer.net.send(&message).is_err() {
                self.say(setup);
                return Err("THE OTHER PLAYER HAS LEFT".to_string());
            }
            return Ok(Start::Together(peer, self.fights));
        }
        if self.lobby.is_none() {
            cfg.link_address = setup.address.clone();
            let mut linking = cfg.clone();
            linking.net_mode = match setup.network {
                Network::Host => NetMode::Host(format!("0.0.0.0:{}", cfg.link_port)),
                _ => NetMode::Join(format!("{}:{}", cfg.link_address, cfg.link_port)),
            };
            self.lobby = Some(Lobby::link(&linking)?);
            self.made_for = Some((setup.network, setup.address.clone()));
            self.say(setup);
        }
        Ok(Start::Wait)
    }

    /// Takes in what has arrived while the screen is up. Returns a fight the host has started,
    /// and whether the screen changed.
    pub fn poll(&mut self, setup: &mut DebugFight, cfg: &LauncherConfig) -> (Option<(Peer, u32)>, bool) {
        if self.made_for.as_ref().is_some_and(|(network, address)| (*network, address) != (setup.network, &setup.address)) {
            self.drop_link(setup);
            return (None, true);
        }
        if let Some(mut lobby) = self.lobby.take() {
            match lobby.poll(cfg) {
                Ok(Some(Arrived::Linked(peer))) => self.peer = Some(peer),
                Ok(_) => {
                    self.lobby = Some(lobby);
                    return (None, false);
                }
                Err(why) => {
                    self.drop_link(setup);
                    setup.link_status = why;
                    return (None, true);
                }
            }
            self.say(setup);
            return (None, true);
        }
        let Some(mut peer) = self.peer.take() else { return (None, false) };
        loop {
            match peer.net.try_recv() {
                Ok(Some(NetMessage::DebugFight { fight, setup: theirs })) if peer.player == 1 => {
                    if setup.take_wire(&theirs) {
                        self.fights = fight;
                        return (Some((peer, fight)), true);
                    }
                }
                // Left over from the last fight.
                Ok(Some(_)) => {}
                Ok(None) => break,
                Err(_) => {
                    self.lost(setup);
                    return (None, true);
                }
            }
        }
        self.peer = Some(peer);
        (None, false)
    }

    /// The connection comes back from a fight.
    pub fn give_back(&mut self, peer: Peer, setup: &mut DebugFight) {
        self.peer = Some(peer);
        self.say(setup);
    }

    pub fn lost(&mut self, setup: &mut DebugFight) {
        self.drop_link(setup);
        setup.link_status = "THE OTHER PLAYER HAS LEFT".to_string();
    }

    fn drop_link(&mut self, setup: &mut DebugFight) {
        // A joiner has been showing the host's settings.
        if self.peer.as_ref().is_some_and(|peer| peer.player == 1) || setup.borrowed() {
            setup.restore();
        }
        *self = Self::default();
        setup.link_status.clear();
    }
}
