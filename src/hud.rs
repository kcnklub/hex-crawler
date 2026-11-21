//! HUD geometry and click resolution. Pure: no drawing, no device reads.

use macroquad::math::{Rect, Vec2, vec2};

use crate::game::{Game, Phase, Rng, UnitId};
use crate::hex::Hex;
use crate::view::{Canvas, Pick, View};

/// Everything the HUD occupies, derived from the live window size. Drawing and hit-testing
/// both read these rects, so they cannot disagree. Design size is 1280x800 (`scale == 1`).
#[derive(Clone, Copy, Debug)]
pub struct HudLayout {
    pub screen: Vec2,
    pub scale: f32,
    pub top_bar: Rect,
    pub side_panel: Rect,
    /// Bottom strip holding the dice, End button and help lines.
    pub tray: Rect,
    pub dice: [Rect; 4],
    pub end_button: Rect,
    /// Baselines of the two help lines (game controls, camera controls), under the dice.
    pub help: [Vec2; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HudHit {
    Die(usize),
    EndButton,
    /// Bars and panel: swallow the click so it never reaches the board.
    Chrome,
}

impl HudLayout {
    pub fn new(screen: Vec2) -> HudLayout {
        let s = (screen.x / 1280.0).min(screen.y / 800.0).clamp(0.6, 1.6);
        let m = 10.0 * s;
        let top_bar = Rect::new(0.0, 0.0, screen.x, 70.0 * s);
        let die = 64.0 * s;
        let dice_y = screen.y - 118.0 * s;
        let dice = std::array::from_fn(|i| Rect::new(30.0 * s + i as f32 * (die + 12.0 * s), dice_y, die, die));
        let end_x = dice[3].right() + 24.0 * s;
        let panel_w = (365.0 * s).min(0.4 * screen.x);
        let panel_top = top_bar.h + m;
        let tray = Rect::new(0.0, dice_y - m, screen.x, screen.y - dice_y + m);
        HudLayout {
            screen,
            scale: s,
            top_bar,
            side_panel: Rect::new(screen.x - panel_w - m, panel_top, panel_w, tray.y - m - panel_top),
            tray,
            dice,
            end_button: Rect::new(end_x, dice_y + 10.0 * s, 190.0 * s, 44.0 * s),
            help: [vec2(20.0 * s, screen.y - 30.0 * s), vec2(20.0 * s, screen.y - 10.0 * s)],
        }
    }

    /// The part of the window left for the 3D picture: between the bars, left of the panel.
    pub fn canvas(&self) -> Canvas {
        let top = self.top_bar.bottom();
        let bottom = self.tray.y;
        Canvas {
            size: self.screen,
            stage: Rect::new(0.0, top, self.side_panel.x, (bottom - top).max(1.0)),
        }
    }

    /// `dice_live` is false outside the explorer's activation, when dice and button are not drawn.
    pub fn hit(&self, mouse: Vec2, dice_live: bool) -> Option<HudHit> {
        if dice_live {
            if let Some(i) = self.dice.iter().position(|r| r.contains(mouse)) {
                return Some(HudHit::Die(i));
            }
            if self.end_button.contains(mouse) {
                return Some(HudHit::EndButton);
            }
        }
        [self.top_bar, self.side_panel, self.tray].iter().any(|r| r.contains(mouse)).then_some(HudHit::Chrome)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    SelectDie(usize),
    EndActivation,
    Move(Hex),
    Attack(UnitId),
}

impl Command {
    pub fn apply(self, game: &mut Game, rng: &mut impl Rng) {
        // Invalid commands are ignored; the highlights already show what is legal.
        match self {
            Command::SelectDie(i) => game.select_die(i),
            Command::EndActivation => game.end_activation(rng),
            Command::Move(h) => drop(game.try_move(h)),
            Command::Attack(id) => drop(game.try_attack(id)),
        }
    }
}

/// What the cursor means this frame. Resolved once, used for both hover feedback and clicks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aim {
    Nothing,
    Hud(HudHit),
    Board(Pick),
}

impl Aim {
    /// HUD first (it is drawn on top), then spheres, then ground. Only meaningful on the
    /// explorer's activation; in any other phase every click is ignored.
    pub fn resolve(mouse: Vec2, hud: &HudLayout, view: &View, game: &Game) -> Aim {
        if !matches!(game.phase, Phase::ExplorerActivation { .. }) {
            return Aim::Nothing;
        }
        if let Some(hit) = hud.hit(mouse, true) {
            return Aim::Hud(hit);
        }
        view.pick(mouse, game).map_or(Aim::Nothing, Aim::Board)
    }

    pub fn click(self) -> Option<Command> {
        match self {
            Aim::Hud(HudHit::Die(i)) => Some(Command::SelectDie(i)),
            Aim::Hud(HudHit::EndButton) => Some(Command::EndActivation),
            Aim::Board(Pick::Unit(id)) => Some(Command::Attack(id)),
            Aim::Board(Pick::Hex(h)) => Some(Command::Move(h)),
            Aim::Hud(HudHit::Chrome) | Aim::Nothing => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{Die, Kind, Unit, stats};
    use macroquad::math::vec3;
    use crate::hex::Board;
    use crate::view::{CameraInput, Framing, OrbitCamera, unit_sphere, world_of};

    struct Zero;
    impl Rng for Zero {
        fn below(&mut self, _: u32) -> u32 {
            0
        }
    }

    const SIZES: [(f32, f32); 6] = [
        (1280.0, 800.0),
        (1920.0, 1000.0),
        (1000.0, 700.0),
        (800.0, 600.0),
        (700.0, 500.0),
        (2560.0, 1440.0),
    ];

    /// Explorer id 2 acts first under the all-zero rng (shuffle swaps it to the front); every die is a 1.
    fn explorer_turn() -> Game {
        let units = vec![
            Unit::new(1, Kind::Drone, Hex::from_offset(12, 1)),
            Unit::new(2, Kind::Explorer, Hex::from_offset(1, 1)),
        ];
        let game = Game::with_units(Board::dungeon(), units, &mut Zero);
        assert!(matches!(game.phase, Phase::ExplorerActivation { unit: 2, .. }));
        game
    }

    #[test]
    fn layout_is_inside_the_window_and_non_overlapping_at_every_size() {
        for (w, h) in SIZES {
            let l = HudLayout::new(vec2(w, h));
            let screen = Rect::new(0.0, 0.0, w, h);
            let mut rects = vec![l.side_panel, l.end_button];
            rects.extend(l.dice);
            for r in &rects {
                assert!(screen.contains(r.point()) && screen.contains(vec2(r.right(), r.bottom())), "{w}x{h} {r:?}");
            }
            for (i, a) in rects.iter().enumerate() {
                for b in &rects[i + 1..] {
                    assert!(a.intersect(*b).is_none(), "{w}x{h}: {a:?} overlaps {b:?}");
                }
            }
            for p in l.help {
                assert!(p.y > l.dice[0].bottom() + 12.0 * l.scale && p.y < h, "{w}x{h} help {p:?}");
            }
            let c = l.canvas();
            assert!(c.stage.right() <= l.side_panel.x && c.stage.y >= l.top_bar.bottom());
            assert!(c.stage.bottom() <= l.tray.y && l.side_panel.bottom() <= l.tray.y);
            for r in l.dice.iter().chain([&l.end_button]) {
                assert!(l.tray.contains(r.point()) && l.tray.contains(vec2(r.right(), r.bottom())), "{w}x{h} {r:?}");
            }
            assert!(c.stage.w > 0.35 * w && c.stage.h > 0.35 * h, "{w}x{h} stage {:?}", c.stage);
        }
    }

    #[test]
    fn clicks_on_hud_never_reach_the_board() {
        let mut game = explorer_turn();
        let f = Framing::of(&game.board);
        for (w, h) in SIZES {
            let hud = HudLayout::new(vec2(w, h));
            let view = OrbitCamera::framed(&f, &game.board.floor, hud.canvas()).view(&f, hud.canvas());
            let d2 = hud.dice[2].center();
            assert_eq!(Aim::resolve(d2, &hud, &view, &game).click(), Some(Command::SelectDie(2)));
            let e = hud.end_button.center();
            assert_eq!(Aim::resolve(e, &hud, &view, &game).click(), Some(Command::EndActivation));
            assert_eq!(Aim::resolve(hud.side_panel.center(), &hud, &view, &game).click(), None);
            let tray_gap = vec2(hud.end_button.right() + 20.0, hud.tray.center().y);
            assert_eq!(Aim::resolve(tray_gap, &hud, &view, &game), Aim::Hud(HudHit::Chrome));
        }
        game.phase = Phase::Victory;
        let hud = HudLayout::new(vec2(1280.0, 800.0));
        let view = OrbitCamera::default().view(&f, hud.canvas());
        assert_eq!(Aim::resolve(hud.dice[0].center(), &hud, &view, &game), Aim::Nothing);
    }

    /// The whole input path minus the window: pixel -> Aim -> Command -> Game.
    #[test]
    fn click_path_moves_through_an_orbited_camera() {
        let f = Framing::of(&Board::dungeon());
        for (w, h) in [(1280.0, 800.0), (1900.0, 1000.0), (800.0, 600.0)] {
            for yaw in [0.0, 1.0, 2.5, 4.0, 5.5] {
                let mut game = explorer_turn();
                let hud = HudLayout::new(vec2(w, h));
                let mut cam = OrbitCamera::default(); // zoom 1 keeps the whole board on stage at any yaw
                let orbit = CameraInput { orbit_drag_px: vec2(-yaw / 0.006, 0.0), ..Default::default() };
                cam.apply(&orbit, 0.0, &f, hud.canvas());
                let view = cam.view(&f, hud.canvas());

                let click = |game: &mut Game, p: Vec2| {
                    let cmd = Aim::resolve(p, &hud, &view, game).click();
                    if let Some(c) = cmd {
                        c.apply(game, &mut Zero);
                    }
                    cmd
                };
                // Select die 0, click a hex two steps east of the explorer.
                click(&mut game, hud.dice[0].center());
                let dest = Hex::from_offset(3, 1);
                let p = view.project(world_of(dest)).unwrap();
                assert_eq!(click(&mut game, p), Some(Command::Move(dest)), "{w}x{h} yaw {yaw}");
                assert_eq!(game.unit(2).unwrap().pos, dest);
            }
        }
    }

    #[test]
    fn click_path_attacks_a_drone_through_a_zoomed_and_panned_camera() {
        let mut game = explorer_turn();
        let target = Hex::from_offset(2, 1);
        game.units[0].pos = target;
        game.phase = Phase::ExplorerActivation { unit: 2, dice: vec![Die { value: 6, spent: false }], selected_die: None };
        let f = Framing::of(&game.board);
        let hud = HudLayout::new(vec2(1280.0, 800.0));
        let c = hud.canvas();
        let mut cam = OrbitCamera::framed(&f, &game.board.floor, c);
        let toward = cam.view(&f, c).project(world_of(target)).unwrap();
        for _ in 0..12 {
            cam.apply(&CameraInput { cursor: toward, wheel: 1.0, ..Default::default() }, 0.016, &f, c);
        }
        let mid = c.stage.center();
        cam.apply(&CameraInput { cursor: mid, pan_drag_px: vec2(80.0, 40.0), ..Default::default() }, 0.016, &f, c);
        let view = cam.view(&f, c);

        for p in [hud.dice[0].center(), view.project(unit_sphere(target).0 + vec3(0.0, 0.5, 0.0)).unwrap()] {
            if let Some(cmd) = Aim::resolve(p, &hud, &view, &game).click() {
                cmd.apply(&mut game, &mut Zero);
            }
        }
        assert!(game.unit(1).is_none_or(|u| u.hp < stats(Kind::Drone).max_hp), "drone took the hit");
    }
}
