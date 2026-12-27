//! Rollback netcode for real-time battles (`DD-2`).
//!
//! Each peer applies its own input at once and guesses the other's. When the real input
//! arrives, the simulation is re-run from the last tick for which both were known.

/// How many ticks a peer may run past the other's last input before it waits.
pub const MAX_PREDICTION: usize = 8;

/// One tick of input, as sent to the peer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputPacket {
    pub frame: u32,
    pub input: u8,
    /// How far the sender was running ahead of what it had received.
    pub lead: i8,
}

#[derive(Debug, Clone)]
pub struct Rollback<S> {
    local_side: usize,
    /// Input bits assumed to continue while the peer's input is unknown.
    held_mask: u8,
    confirmed: S,
    confirmed_frames: usize,
    predicted: S,
    local: Vec<u8>,
    remote: Vec<u8>,
    peer_lead: i8,
    waited_for_clock: bool,
}

impl<S: Clone> Rollback<S> {
    pub fn new(start: S, local_side: usize, held_mask: u8) -> Self {
        Self {
            local_side,
            held_mask,
            confirmed: start.clone(),
            confirmed_frames: 0,
            predicted: start,
            local: Vec::new(),
            remote: Vec::new(),
            peer_lead: 0,
            waited_for_clock: false,
        }
    }

    pub fn local_side(&self) -> usize {
        self.local_side
    }

    /// The state to draw: every local input applied, the peer's guessed where missing.
    pub fn predicted(&self) -> &S {
        &self.predicted
    }

    /// The state both peers agree on. Decide results from this, never from the guess.
    pub fn confirmed(&self) -> &S {
        &self.confirmed
    }

    /// Whether the peer is too far behind to keep guessing.
    pub fn is_stalled(&self) -> bool {
        self.local.len() >= self.remote.len() + MAX_PREDICTION
    }

    /// Runs one tick with `input`. Returns the packet to send, or `None` if this peer must
    /// wait, in which case the input was not used and should be offered again.
    pub fn advance(&mut self, input: u8, mut step: impl FnMut(&mut S, [u8; 2])) -> Option<InputPacket> {
        if self.is_stalled() {
            return None;
        }
        let lead = (self.local.len() as i64 - self.remote.len() as i64).clamp(-127, 127) as i8;
        // Running well ahead of the peer: sit out every other tick until the clocks level.
        if lead as i16 - self.peer_lead as i16 >= 2 && !self.waited_for_clock {
            self.waited_for_clock = true;
            return None;
        }
        self.waited_for_clock = false;
        let frame = self.local.len();
        self.local.push(input);
        let inputs = self.inputs(frame);
        step(&mut self.predicted, inputs);
        self.confirm(&mut step);
        Some(InputPacket { frame: frame as u32, input, lead })
    }

    /// Takes the peer's next input and re-runs the guessed ticks. The transport is ordered,
    /// so anything but the next frame is ignored.
    pub fn receive(&mut self, packet: InputPacket, mut step: impl FnMut(&mut S, [u8; 2])) {
        if packet.frame as usize != self.remote.len() {
            return;
        }
        self.remote.push(packet.input);
        self.peer_lead = packet.lead;
        self.confirm(&mut step);
        self.predicted = self.confirmed.clone();
        for frame in self.confirmed_frames..self.local.len() {
            let inputs = self.inputs(frame);
            step(&mut self.predicted, inputs);
        }
    }

    fn confirm(&mut self, step: &mut impl FnMut(&mut S, [u8; 2])) {
        while self.confirmed_frames < self.local.len().min(self.remote.len()) {
            let inputs = self.inputs(self.confirmed_frames);
            step(&mut self.confirmed, inputs);
            self.confirmed_frames += 1;
        }
    }

    fn inputs(&self, frame: usize) -> [u8; 2] {
        let remote = self
            .remote
            .get(frame)
            .copied()
            .unwrap_or_else(|| self.remote.last().map_or(0, |&i| i & self.held_mask));
        let mut inputs = [remote; 2];
        inputs[self.local_side] = self.local[frame];
        inputs
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    /// Order-sensitive toy simulation: any wrong or misplaced input changes the result.
    fn step(state: &mut u64, inputs: [u8; 2]) {
        *state = state
            .wrapping_mul(31)
            .wrapping_add(inputs[0] as u64 * 257 + inputs[1] as u64);
    }

    #[test]
    fn peers_converge_under_uneven_latency() {
        let mut peers = [Rollback::new(0u64, 0, 0x1F), Rollback::new(0u64, 1, 0x1F)];
        let mut wires: [VecDeque<(usize, InputPacket)>; 2] = Default::default();
        for now in 0..600usize {
            for side in 0..2 {
                while wires[side].front().is_some_and(|&(due, _)| due <= now) {
                    let (_, packet) = wires[side].pop_front().unwrap();
                    peers[side].receive(packet, step);
                }
                // The second peer starts late, and latency wobbles.
                if now < 500 && (side == 0 || now >= 6) {
                    let input = ((now / (7 + side)) % 9) as u8 | if now % 11 == 0 { 0x40 } else { 0 };
                    if let Some(packet) = peers[side].advance(input, step) {
                        let due = now + 3 + (now / 40) % 4;
                        wires[1 - side].push_back((due, packet));
                    }
                }
            }
        }
        let [a, b] = peers;
        let frames = a.local.len().min(b.local.len());
        assert!(frames > 300, "only {frames} frames ran");
        assert!(a.local.len().abs_diff(b.local.len()) <= MAX_PREDICTION);
        assert_eq!(a.confirmed_frames, frames);
        assert_eq!(b.confirmed_frames, frames);
        assert_eq!(a.confirmed(), b.confirmed());
    }

    #[test]
    fn stalls_instead_of_guessing_forever() {
        let mut solo = Rollback::new(0u64, 0, 0x1F);
        for _ in 0..50 {
            solo.advance(3, step);
        }
        assert!(solo.is_stalled());
        assert_eq!(solo.local.len(), MAX_PREDICTION);
    }
}
