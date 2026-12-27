//! Gamepads, for the fights. The first pad connected is player 1's, the second player 2's.
//!
//! The d-pad or the left stick moves. A and B are the original's two fire buttons, X is both
//! at once, Y and the right bumper are the added attacks, and Start pauses. A held button
//! repeats as a held key does.

use std::time::{Duration, Instant};

use gilrs::{Axis, Button, EventType, GamepadId, Gilrs};

const REPEAT_AFTER: Duration = Duration::from_millis(500);
const REPEAT_EVERY: Duration = Duration::from_millis(33);
/// How far the stick has to be pushed to count.
const DEAD_ZONE: f32 = 0.4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    /// An attack, counted from 0 as the keys are.
    Attack(usize),
    Pause,
}

/// What a button does in a fight.
pub fn press(button: Button) -> Option<Press> {
    Some(match button {
        Button::South => Press::Attack(0),
        Button::East => Press::Attack(1),
        Button::West => Press::Attack(2),
        Button::North => Press::Attack(3),
        Button::RightTrigger => Press::Attack(4),
        Button::Start => Press::Pause,
        _ => return None,
    })
}

/// The eight ways of a stick, as `(-1..=1, -1..=1)`, down and right positive. `up` is positive,
/// as pads report it.
fn stick_direction(right: f32, up: f32) -> (i32, i32) {
    let length = right.hypot(up);
    if length < DEAD_ZONE {
        return (0, 0);
    }
    // Each way takes an eighth of the circle: an axis counts beyond 22.5 degrees off the other.
    let part = |v: f32| if v.abs() > length * 0.383 { v.signum() as i32 } else { 0 };
    (part(right), -part(up))
}

pub struct Pads {
    /// None if this system has no way to read pads.
    gilrs: Option<Gilrs>,
    players: [Option<GamepadId>; 2],
    /// Buttons being held, and when each next repeats.
    held: Vec<(GamepadId, Button, Instant)>,
}

impl Pads {
    pub fn new() -> Self {
        let gilrs = Gilrs::new().map_err(|e| eprintln!("No gamepads: {e}")).ok();
        let mut pads = Self { gilrs, players: [None; 2], held: Vec::new() };
        let ids: Vec<GamepadId> = pads.gilrs.iter().flat_map(|g| g.gamepads().map(|(id, _)| id)).collect();
        ids.into_iter().for_each(|id| pads.seat(id));
        pads
    }

    fn seat(&mut self, id: GamepadId) {
        if self.players.contains(&Some(id)) {
            return;
        }
        if let Some(free) = self.players.iter_mut().find(|p| p.is_none()) {
            *free = Some(id);
        }
    }

    /// The buttons pressed since the last call, and by which player, held ones repeating.
    pub fn poll(&mut self) -> Vec<(usize, Press)> {
        let now = Instant::now();
        let mut pressed = Vec::new();
        while let Some(event) = self.gilrs.as_mut().and_then(Gilrs::next_event) {
            let id = event.id;
            match event.event {
                EventType::Connected => self.seat(id),
                EventType::Disconnected => {
                    self.players.iter_mut().filter(|p| **p == Some(id)).for_each(|p| *p = None);
                    self.held.retain(|h| h.0 != id);
                }
                EventType::ButtonPressed(button, _) => {
                    self.seat(id);
                    pressed.push((id, button));
                    // Held, Start would pause and unpause without end.
                    if press(button) != Some(Press::Pause) {
                        self.held.push((id, button, now + REPEAT_AFTER));
                    }
                }
                EventType::ButtonReleased(button, _) => self.held.retain(|h| (h.0, h.1) != (id, button)),
                _ => {}
            }
        }
        for (id, button, due) in &mut self.held {
            if now >= *due {
                *due = now + REPEAT_EVERY;
                pressed.push((*id, *button));
            }
        }
        pressed
            .into_iter()
            .filter_map(|(id, button)| {
                let player = self.players.iter().position(|&p| p == Some(id))?;
                Some((player, press(button)?))
            })
            .collect()
    }

    /// Lets go of everything, so that nothing held repeats later.
    pub fn release(&mut self) {
        self.held.clear();
    }

    /// Which way a player's pad points: the d-pad, or else the left stick.
    pub fn direction(&self, player: usize) -> (i32, i32) {
        let Some((gilrs, id)) = self.gilrs.as_ref().zip(self.players[player]) else {
            return (0, 0);
        };
        let pad = gilrs.gamepad(id);
        let way = |positive, negative| i32::from(pad.is_pressed(positive)) - i32::from(pad.is_pressed(negative));
        let cross = (way(Button::DPadRight, Button::DPadLeft), way(Button::DPadDown, Button::DPadUp));
        if cross != (0, 0) {
            return cross;
        }
        stick_direction(pad.value(Axis::LeftStickX), pad.value(Axis::LeftStickY))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stick_gives_eight_ways() {
        assert_eq!(stick_direction(0.1, -0.2), (0, 0));
        assert_eq!(stick_direction(1.0, 0.0), (1, 0));
        assert_eq!(stick_direction(0.0, 1.0), (0, -1));
        assert_eq!(stick_direction(0.7, -0.7), (1, 1));
        assert_eq!(stick_direction(-0.9, 0.2), (-1, 0));
        assert_eq!(stick_direction(-0.6, 0.6), (-1, -1));
    }
}
