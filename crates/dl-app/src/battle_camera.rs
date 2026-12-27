//! What part of the arena the battle view shows (`0x209AC`, `0x22C44`): all of it at half size,
//! or a window at full size that follows the fighters.

use dl_sim::combat::Combatant;
use dl_sim::fighter::body_box;

/// The battle view, and the arena at full size.
pub const VIEW: (i32, i32) = (320, 168);
pub const ARENA: (i32, i32) = (640, 368);

/// Steps of a zoom; the last is where it settles.
const ZOOM_STEPS: i32 = 5;

/// A rectangle of the arena that fills the battle view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Window {
    pub const WHOLE: Window = Window { x: 0, y: 0, w: 2 * VIEW.0, h: 2 * VIEW.1 };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BattleCamera {
    zoomed_in: bool,
    /// Top left corner of the full-size window.
    x: i32,
    y: i32,
    /// Step of the zoom under way. The original stops the fight for it; here it goes on.
    step: i32,
}

impl Default for BattleCamera {
    /// A fight starts with the whole arena in view.
    fn default() -> Self {
        Self { zoomed_in: false, x: 0, y: 0, step: ZOOM_STEPS + 1 }
    }
}

impl BattleCamera {
    /// Moves on one frame.
    pub fn update(&mut self, fighters: [&Combatant; 2]) {
        self.step = (self.step + 1).min(ZOOM_STEPS + 1);
        if self.zoomed_in {
            self.pan(fighters);
        }
        let [a, b] = fighters;
        let (far_x, far_y) = if self.zoomed_in { (249, 101) } else { (239, 91) };
        let near = (a.center_x() - b.center_x()).abs() <= far_x
            && (a.center_y() - b.center_y()).abs() <= far_y;
        if near == self.zoomed_in {
            return;
        }
        self.zoomed_in = near;
        if near {
            // A body's breadth beyond whoever is further left, and further up.
            let corner = fighters.map(|c| {
                let (x, y, w, h) = body_box(c);
                (x - w, y - h)
            });
            self.x = corner[0].0.min(corner[1].0).clamp(0, 320);
            self.y = corner[0].1.min(corner[1].1).clamp(0, 165);
            self.step = 1;
        } else {
            self.step = 0;
        }
    }

    /// Follows a fighter near the edge at that fighter's own speed.
    fn pan(&mut self, fighters: [&Combatant; 2]) {
        let at = fighters.map(|c| (c.center_x() - self.x, c.center_y() - self.y));
        let outside = |(x, y): (i32, i32)| !(30..=290).contains(&x) || !(30..=140).contains(&y);
        for (i, c) in fighters.into_iter().enumerate() {
            // A charge or a wave throws its victim twice this far.
            if outside(at[1 - i]) {
                self.x += 2 * c.act.shove.0;
                self.y += 2 * c.act.shove.1;
            }
            self.x += c.speed * (i32::from(at[i].0 > 290) - i32::from(at[i].0 < 30));
            self.y += c.speed * (i32::from(at[i].1 > 140) - i32::from(at[i].1 < 30));
        }
        self.x = self.x.clamp(0, 320);
        self.y = self.y.clamp(0, 200);
    }

    pub fn window(&self) -> Window {
        if self.step > ZOOM_STEPS && !self.zoomed_in {
            return Window::WHOLE;
        }
        let near = if self.zoomed_in { self.step.min(ZOOM_STEPS) } else { ZOOM_STEPS - self.step };
        let wider = ZOOM_STEPS - near;
        Window {
            x: self.x * near / ZOOM_STEPS,
            y: self.y * near / ZOOM_STEPS,
            w: VIEW.0 + 64 * wider,
            h: VIEW.1 + 40 * wider,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: i32, y: i32) -> Combatant {
        Combatant {
            new_balance: false,
            tune: [None; 3],
            walk_start: None,
            loosed: Default::default(),
            char_type: 3,
            x: x - 40,
            y: y - 40,
            center_off_x: 40,
            center_off_y: 40,
            hp: 10,
            max_hp: 10,
            stamina: 10,
            max_stamina: 10,
            stamina_regen_delay: 1,
            strength: 4,
            speed: 3,
            facing: 3,
            is_illusion: false,
            zombie: false,
            act: Default::default(),
        }
    }

    fn settled(fighters: [&Combatant; 2]) -> BattleCamera {
        let mut camera = BattleCamera::default();
        for _ in 0..8 {
            camera.update(fighters);
        }
        camera
    }

    #[test]
    fn it_zooms_in_on_fighters_who_are_near() {
        let mut camera = BattleCamera::default();
        assert_eq!(camera.window(), Window::WHOLE);
        camera.update([&at(200, 200), &at(440, 200)]);
        assert_eq!(camera.window(), Window::WHOLE);
        let near = [&at(200, 200), &at(439, 200)];
        camera.update(near);
        assert_eq!((camera.window().w, camera.window().h), (576, 328));
        let camera = settled(near);
        assert_eq!((camera.window().w, camera.window().h), VIEW);
        // It stays until they are a little further apart.
        assert!(settled([&at(200, 200), &at(439, 200)]).zoomed_in);
        let mut camera = camera;
        camera.update([&at(200, 200), &at(449, 200)]);
        assert!(camera.zoomed_in);
        camera.update([&at(200, 200), &at(450, 200)]);
        assert!(!camera.zoomed_in);
        for _ in 0..5 {
            camera.update([&at(200, 200), &at(450, 200)]);
            let w = camera.window();
            assert!(w.x + w.w <= ARENA.0 && w.y + w.h <= ARENA.1);
        }
        camera.update([&at(200, 200), &at(450, 200)]);
        assert_eq!(camera.window(), Window::WHOLE);
    }

    #[test]
    fn it_follows_a_fighter_near_the_edge_at_their_speed() {
        let mut camera = BattleCamera { zoomed_in: true, x: 100, y: 100, step: 6 };
        camera.update([&at(250, 180), &at(300, 180)]);
        assert_eq!((camera.x, camera.y), (100, 100));
        camera.update([&at(250, 180), &at(391, 241)]);
        assert_eq!((camera.x, camera.y), (103, 103));
    }

    #[test]
    fn it_jumps_after_a_victim_thrown_out_of_view() {
        let mut camera = BattleCamera { zoomed_in: true, x: 100, y: 100, step: 6 };
        let mut orc = at(350, 180);
        orc.act.shove = (11, 0);
        camera.update([&orc, &at(395, 180)]);
        assert_eq!(camera.x, 100 + 22 + 3);
    }
}
