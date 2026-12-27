//! OG wire-packet definitions and modern `dl-net` protocol messages (`DD-2`).
//!
//! OG evidence from `DL.EXE`:
//! - `net_pkt_send_move` (`0x46864`): 16-byte payload `[opcode, from_x, from_y, to_x, to_y, ...0]`
//!   with opcodes `0xF0` (normal move), `0xEE` (fly/teleport special), `0xFC` (ring teleport).
//! - `sub_46B68` (`0x46B68`): 20-byte serial frame `[0xBB, seq, payload[16], checksum_le_u16]`
//!   where `seq` skips `0xBB` (`0xBB -> 0xBC`) and `checksum` is the sum of `payload[0..16]`.

use crate::rollback::InputPacket;

pub const OG_SYNC_BYTE: u8 = 0xBB;
pub const OG_ACK_BYTE: u8 = 0xAA;
pub const OG_PAYLOAD_SIZE: usize = 16;
pub const OG_FRAME_SIZE: usize = 20;

pub const OPCODE_FLY_MOVE: u8 = 0xEE;
pub const OPCODE_MOVE: u8 = 0xF0;

/// 16-byte OG strategic move payload (`net_pkt_send_move` at `0x46864`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OgMovePacket {
    pub opcode: u8,
    pub from_x: u8,
    pub from_y: u8,
    pub to_x: u8,
    pub to_y: u8,
}

impl OgMovePacket {
    pub fn to_payload(&self) -> [u8; OG_PAYLOAD_SIZE] {
        let mut buf = [0u8; OG_PAYLOAD_SIZE];
        buf[0] = self.opcode;
        buf[1] = self.from_x;
        buf[2] = self.from_y;
        buf[3] = self.to_x;
        buf[4] = self.to_y;
        buf
    }

    pub fn from_payload(buf: &[u8; OG_PAYLOAD_SIZE]) -> Self {
        Self {
            opcode: buf[0],
            from_x: buf[1],
            from_y: buf[2],
            to_x: buf[3],
            to_y: buf[4],
        }
    }
}

/// 20-byte OG serial wire frame (`sub_46B68` at `0x46B68`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OgWireFrame {
    pub seq: u8,
    pub payload: [u8; OG_PAYLOAD_SIZE],
}

impl OgWireFrame {
    /// Computes the next sequence byte, skipping `0xBB` (`0x46B86..0x46B8A`).
    pub fn next_seq(prev: u8) -> u8 {
        let next = prev.wrapping_add(1);
        if next == OG_SYNC_BYTE {
            0xBC
        } else {
            next
        }
    }

    pub fn checksum(payload: &[u8; OG_PAYLOAD_SIZE]) -> u16 {
        payload.iter().map(|&b| b as u16).sum()
    }

    pub fn encode(&self) -> [u8; OG_FRAME_SIZE] {
        let mut out = [0u8; OG_FRAME_SIZE];
        out[0] = OG_SYNC_BYTE;
        out[1] = if self.seq == OG_SYNC_BYTE { 0xBC } else { self.seq };
        out[2..18].copy_from_slice(&self.payload);
        let csum = Self::checksum(&self.payload).to_le_bytes();
        out[18] = csum[0];
        out[19] = csum[1];
        out
    }

    pub fn decode(frame: &[u8; OG_FRAME_SIZE]) -> Option<Self> {
        if frame[0] != OG_SYNC_BYTE {
            return None;
        }
        let payload: [u8; OG_PAYLOAD_SIZE] = frame[2..18].try_into().ok()?;
        let expected = Self::checksum(&payload);
        let actual = u16::from_le_bytes([frame[18], frame[19]]);
        if expected != actual {
            return None;
        }
        Some(Self {
            seq: frame[1],
            payload,
        })
    }
}

/// What a player did on the strategic board.
///
/// Carries the logic of the OG `net_send_packet_*` commands (`DD-2`) without their wire layout.
/// `slot` is the acting unit's index in the sender's army.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameAction {
    WizardFreeze { slot: u8, x: u8, y: u8 },
    TemplarHeal { slot: u8, x: u8, y: u8 },
    Summon { slot: u8, form: u8, x: u8, y: u8, cost: u8, conjure: bool },
    /// Water Elemental and flyer jumps.
    Teleport { slot: u8, x: u8, y: u8 },
    FireNova { slot: u8 },
    DemonScream { slot: u8 },
    TrollToggle { slot: u8 },
    Morph { slot: u8, form: u8 },
    /// Thief pays the HP cost of checking a tile.
    DisarmAttempt { slot: u8 },
    /// Outcome of the decryption puzzle; a failure springs the trap on the Thief.
    DisarmResult { slot: u8, x: u8, y: u8, success: bool },
    IssueOrder { unit_id: u16, order_type: u8, x: u8, y: u8, target_unit_id: u16 },
    CancelOrder { unit_id: u16 },
    Retire,
}

impl GameAction {
    fn encode_into(self, out: &mut Vec<u8>) {
        match self {
            Self::WizardFreeze { slot, x, y } => out.extend([0, slot, x, y]),
            Self::TemplarHeal { slot, x, y } => out.extend([1, slot, x, y]),
            Self::Summon { slot, form, x, y, cost, conjure } => {
                out.extend([2, slot, form, x, y, cost, conjure as u8])
            }
            Self::Teleport { slot, x, y } => out.extend([3, slot, x, y]),
            Self::FireNova { slot } => out.extend([4, slot]),
            Self::DemonScream { slot } => out.extend([5, slot]),
            Self::TrollToggle { slot } => out.extend([6, slot]),
            Self::Morph { slot, form } => out.extend([7, slot, form]),
            Self::DisarmAttempt { slot } => out.extend([8, slot]),
            Self::DisarmResult { slot, x, y, success } => {
                out.extend([9, slot, x, y, success as u8])
            }
            Self::IssueOrder { unit_id, order_type, x, y, target_unit_id } => {
                let [u0, u1] = unit_id.to_le_bytes();
                let [t0, t1] = target_unit_id.to_le_bytes();
                out.extend([10, u0, u1, order_type, x, y, t0, t1])
            }
            Self::CancelOrder { unit_id } => {
                let [u0, u1] = unit_id.to_le_bytes();
                out.extend([11, u0, u1])
            }
            Self::Retire => out.push(12),
        }
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        Some(match *bytes {
            [0, slot, x, y] => Self::WizardFreeze { slot, x, y },
            [1, slot, x, y] => Self::TemplarHeal { slot, x, y },
            [2, slot, form, x, y, cost, conjure] => {
                Self::Summon { slot, form, x, y, cost, conjure: conjure != 0 }
            }
            [3, slot, x, y] => Self::Teleport { slot, x, y },
            [4, slot] => Self::FireNova { slot },
            [5, slot] => Self::DemonScream { slot },
            [6, slot] => Self::TrollToggle { slot },
            [7, slot, form] => Self::Morph { slot, form },
            [8, slot] => Self::DisarmAttempt { slot },
            [9, slot, x, y, success] => Self::DisarmResult { slot, x, y, success: success != 0 },
            [10, u0, u1, order_type, x, y, t0, t1] => Self::IssueOrder {
                unit_id: u16::from_le_bytes([u0, u1]),
                order_type,
                x,
                y,
                target_unit_id: u16::from_le_bytes([t0, t1]),
            },
            [11, u0, u1] => Self::CancelOrder { unit_id: u16::from_le_bytes([u0, u1]) },
            [12] => Self::Retire,
            _ => return None,
        })
    }
}

/// Modern `dl-net` message envelope replacing OG modem transport (`DD-2`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetMessage {
    /// `drawn_hitboxes` and `new_balance` count only from the host, whose rules both sides play by.
    Handshake { version: u16, role: u8, drawn_hitboxes: bool, new_balance: bool },
    StrategicMove(OgMovePacket),
    EndTurn,
    /// One tick of one fighter's input; `battle` counts fights so stale packets are dropped.
    BattleInput { battle: u32, packet: InputPacket },
    CombatResult { outcome: u8, c0_hp: u8, c1_hp: u8 },
    Ping(u64),
    Pong(u64),
    Chat(String),
    /// Full pre-game setup sync (`net_send_setup_info @ 0x4585C` / `net_recv_setup_info @ 0x45964`).
    /// `map` is the host's `.MAP` file itself, which the other side need not have. The name is only
    /// for show.
    SetupInfo { map_name: String, map: Vec<u8>, credits: i32, moves_limit: i32, fast_buy: bool },
    /// Army roster sync (`net_send_army_info @ 0x45318` / `net_recv_army_info @ 0x455C4`).
    ArmyInfo {
        player: u8,
        units_bytes: Vec<u8>,
    },
    /// Full strategic game-state snapshot (`modem_send_info @ 0x44A2C` / `modem_rcv_info @ 0x44EA0`).
    StateSnapshot(Vec<u8>),
    /// A strategic-board action other than a plain move; both peers apply it.
    Action(GameAction),
    /// The debug screen's host starts its fight number `fight`, set up as `setup` says.
    DebugFight { fight: u32, setup: Vec<u8> },
    /// Either side ends that fight early.
    DebugEnd { fight: u32 },
}

impl NetMessage {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        match *self {
            Self::Handshake { version, role, drawn_hitboxes, new_balance } => {
                out.push(0x01);
                out.extend_from_slice(&version.to_le_bytes());
                out.push(role);
                out.push(u8::from(drawn_hitboxes));
                out.push(u8::from(new_balance));
            }
            Self::StrategicMove(p) => {
                out.push(0x02);
                out.extend_from_slice(&p.to_payload());
            }
            Self::EndTurn => {
                out.push(0x03);
            }
            Self::BattleInput { battle, packet } => {
                out.push(0x04);
                out.extend_from_slice(&battle.to_le_bytes());
                out.extend_from_slice(&packet.frame.to_le_bytes());
                out.push(packet.input);
                out.push(packet.lead as u8);
            }
            Self::CombatResult { outcome, c0_hp, c1_hp } => {
                out.push(0x05);
                out.push(outcome);
                out.push(c0_hp);
                out.push(c1_hp);
            }
            Self::Ping(n) => {
                out.push(0x06);
                out.extend_from_slice(&n.to_le_bytes());
            }
            Self::Pong(n) => {
                out.push(0x07);
                out.extend_from_slice(&n.to_le_bytes());
            }
            Self::Chat(ref msg) => {
                out.push(0x08);
                out.extend_from_slice(msg.as_bytes());
            }
            Self::SetupInfo { ref map_name, ref map, credits, moves_limit, fast_buy } => {
                out.push(0x09);
                out.extend_from_slice(&credits.to_le_bytes());
                out.extend_from_slice(&moves_limit.to_le_bytes());
                out.push(u8::from(fast_buy));
                let name = &map_name.as_bytes()[..map_name.len().min(u8::MAX.into())];
                out.push(name.len() as u8);
                out.extend_from_slice(name);
                out.extend_from_slice(map);
            }
            Self::ArmyInfo { player, ref units_bytes } => {
                out.push(0x0A);
                out.push(player);
                out.extend_from_slice(units_bytes);
            }
            Self::StateSnapshot(ref bytes) => {
                out.push(0x0B);
                out.extend_from_slice(bytes);
            }
            Self::DebugFight { fight, ref setup } => {
                out.push(0x0D);
                out.extend_from_slice(&fight.to_le_bytes());
                out.extend_from_slice(setup);
            }
            Self::DebugEnd { fight } => {
                out.push(0x0E);
                out.extend_from_slice(&fight.to_le_bytes());
            }
            Self::Action(action) => {
                out.push(0x0C);
                action.encode_into(&mut out);
            }
        }
        out
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let (&tag, rest) = bytes.split_first()?;
        match tag {
            0x01 if rest.len() == 5 => Some(Self::Handshake {
                version: u16::from_le_bytes([rest[0], rest[1]]),
                role: rest[2],
                drawn_hitboxes: rest[3] != 0,
                new_balance: rest[4] != 0,
            }),
            0x02 if rest.len() == OG_PAYLOAD_SIZE => {
                let payload: [u8; OG_PAYLOAD_SIZE] = rest.try_into().ok()?;
                Some(Self::StrategicMove(OgMovePacket::from_payload(&payload)))
            }
            0x03 if rest.is_empty() => Some(Self::EndTurn),
            0x04 if rest.len() == 10 => Some(Self::BattleInput {
                battle: u32::from_le_bytes(rest[0..4].try_into().ok()?),
                packet: InputPacket {
                    frame: u32::from_le_bytes(rest[4..8].try_into().ok()?),
                    input: rest[8],
                    lead: rest[9] as i8,
                },
            }),
            0x05 if rest.len() == 3 => Some(Self::CombatResult {
                outcome: rest[0],
                c0_hp: rest[1],
                c1_hp: rest[2],
            }),
            0x06 if rest.len() == 8 => {
                Some(Self::Ping(u64::from_le_bytes(rest.try_into().ok()?)))
            }
            0x07 if rest.len() == 8 => {
                Some(Self::Pong(u64::from_le_bytes(rest.try_into().ok()?)))
            }
            0x08 => Some(Self::Chat(String::from_utf8_lossy(rest).into_owned())),
            0x09 if rest.len() >= 10 => {
                let (name, map) = rest[10..].split_at_checked(rest[9].into())?;
                Some(Self::SetupInfo {
                    credits: i32::from_le_bytes(rest[0..4].try_into().ok()?),
                    moves_limit: i32::from_le_bytes(rest[4..8].try_into().ok()?),
                    fast_buy: rest[8] != 0,
                    map_name: String::from_utf8_lossy(name).into_owned(),
                    map: map.to_vec(),
                })
            }
            0x0A if !rest.is_empty() => Some(Self::ArmyInfo {
                player: rest[0],
                units_bytes: rest[1..].to_vec(),
            }),
            0x0B => Some(Self::StateSnapshot(rest.to_vec())),
            0x0D if rest.len() >= 4 => Some(Self::DebugFight {
                fight: u32::from_le_bytes(rest[..4].try_into().ok()?),
                setup: rest[4..].to_vec(),
            }),
            0x0E if rest.len() >= 4 => Some(Self::DebugEnd { fight: u32::from_le_bytes(rest[..4].try_into().ok()?) }),
            0x0C => GameAction::decode(rest).map(Self::Action),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn og_wire_frame_roundtrip_and_seq_skip() {
        assert_eq!(OgWireFrame::next_seq(0xBA), 0xBC);
        let pkt = OgMovePacket {
            opcode: OPCODE_MOVE,
            from_x: 5,
            from_y: 6,
            to_x: 7,
            to_y: 6,
        };
        let frame = OgWireFrame {
            seq: 1,
            payload: pkt.to_payload(),
        };
        let encoded = frame.encode();
        assert_eq!(encoded[0], OG_SYNC_BYTE);
        let decoded = OgWireFrame::decode(&encoded).expect("valid checksum");
        assert_eq!(OgMovePacket::from_payload(&decoded.payload), pkt);

        let mut corrupted = encoded;
        corrupted[18] ^= 0xFF;
        assert!(OgWireFrame::decode(&corrupted).is_none());
    }

    #[test]
    fn net_message_roundtrip_all_variants() {
        let msgs = vec![
            NetMessage::Handshake { version: 2, role: 2, drawn_hitboxes: true, new_balance: true },
            NetMessage::StrategicMove(OgMovePacket {
                opcode: OPCODE_FLY_MOVE,
                from_x: 3,
                from_y: 4,
                to_x: 8,
                to_y: 9,
            }),
            NetMessage::EndTurn,
            NetMessage::BattleInput { battle: 2, packet: InputPacket { frame: 42, input: 0x43, lead: -3 } },
            NetMessage::CombatResult { outcome: 2, c0_hp: 15, c1_hp: 0 },
            NetMessage::Ping(123456),
            NetMessage::Pong(123456),
            NetMessage::SetupInfo { map_name: "SMALL01.MAP".to_string(), map: vec![3; 16012], credits: 1000, moves_limit: 5, fast_buy: true },
            NetMessage::DebugFight { fight: 3, setup: vec![1, 2, 3] },
            NetMessage::DebugEnd { fight: 3 },
            NetMessage::ArmyInfo { player: 1, units_bytes: vec![4, 5, 6, 7] },
            NetMessage::StateSnapshot(vec![9, 8, 7]),
            NetMessage::Action(GameAction::WizardFreeze { slot: 0, x: 10, y: 12 }),
            NetMessage::Action(GameAction::TemplarHeal { slot: 3, x: 9, y: 10 }),
            NetMessage::Action(GameAction::Summon { slot: 1, form: 6, x: 4, y: 5, cost: 15, conjure: true }),
            NetMessage::Action(GameAction::Teleport { slot: 2, x: 7, y: 8 }),
            NetMessage::Action(GameAction::FireNova { slot: 4 }),
            NetMessage::Action(GameAction::DemonScream { slot: 2 }),
            NetMessage::Action(GameAction::TrollToggle { slot: 1 }),
            NetMessage::Action(GameAction::Morph { slot: 0, form: 5 }),
            NetMessage::Action(GameAction::DisarmAttempt { slot: 6 }),
            NetMessage::Action(GameAction::DisarmResult { slot: 6, x: 7, y: 8, success: true }),
            NetMessage::Action(GameAction::IssueOrder { unit_id: 103, order_type: 16, x: 20, y: 21, target_unit_id: 101 }),
            NetMessage::Action(GameAction::CancelOrder { unit_id: 103 }),
            NetMessage::Action(GameAction::Retire),
        ];
        for m in msgs {
            let enc = m.encode();
            assert_eq!(NetMessage::decode(&enc), Some(m));
        }
    }
}
