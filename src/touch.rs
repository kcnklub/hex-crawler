//! What fingers on a touch screen mean: a tap clicks, one finger dragged pans the board, two
//! fingers pinch to zoom and move together to turn the camera. Also `Pointer`, which merges the
//! fingers with the mouse into one cursor and one click per frame. Depends on `macroquad::math`
//! types only, so every test here runs without a window.

use macroquad::math::Vec2;

/// How far a finger may move from where it landed and still tap when it lifts, in pixels.
pub const MAX_TAP_TRAVEL_PX: f32 = 14.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FingerState {
    Down,
    Lifted,
    /// The system took the touch away, such as for a notification. Never a tap.
    Cancelled,
}

/// One finger on the screen this frame, as the device reports it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Finger {
    pub id: u64,
    pub at: Vec2,
    pub state: FingerState,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Gesture {
    #[default]
    Idle,
    /// One finger, still near where it landed: a tap if it lifts here.
    Press { id: u64, start: Vec2 },
    /// One finger moved too far to tap: it pans the board, or scrolls what it landed on.
    Drag { id: u64, start: Vec2, last: Vec2 },
    /// Two fingers: the change in the gap between them zooms, and their midpoint's motion turns
    /// the camera.
    Pinch {
        a: u64,
        b: u64,
        last_mid: Vec2,
        last_gap: f32,
    },
    /// A drag or pinch ended with a finger still down. Nothing happens until every finger
    /// lifts, so lifting one finger of a pinch does not pan the board.
    Spent,
}

/// What the fingers did this frame, in the camera's and the click's terms.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TouchFrame {
    /// Where hover and aim should look: the finger, the pinch midpoint, or where a tap lifted.
    pub cursor: Option<Vec2>,
    /// Where a tap finished this frame.
    pub tap: Option<Vec2>,
    /// Whether one finger is still near where it landed, so that lifting it taps, or just did.
    pub resting: bool,
    /// Where the finger dragged this frame first landed.
    pub dragged_from: Option<Vec2>,
    pub orbit_px: Vec2,
    pub pan_px: Vec2,
    /// How much to magnify the view this frame; 1.0 leaves it as it is.
    pub zoom: f32,
}

impl Default for TouchFrame {
    fn default() -> Self {
        TouchFrame {
            cursor: None,
            tap: None,
            resting: false,
            dragged_from: None,
            orbit_px: Vec2::ZERO,
            pan_px: Vec2::ZERO,
            zoom: 1.0,
        }
    }
}

impl TouchFrame {
    fn at(cursor: Vec2) -> TouchFrame {
        TouchFrame {
            cursor: Some(cursor),
            ..TouchFrame::default()
        }
    }

    fn resting(at: Vec2) -> TouchFrame {
        TouchFrame {
            resting: true,
            ..TouchFrame::at(at)
        }
    }

    fn tap(at: Vec2) -> TouchFrame {
        TouchFrame {
            tap: Some(at),
            ..TouchFrame::resting(at)
        }
    }

    fn drag(from: Vec2, last: Vec2, to: Vec2) -> TouchFrame {
        TouchFrame {
            dragged_from: Some(from),
            pan_px: to - last,
            ..TouchFrame::at(to)
        }
    }
}

impl Gesture {
    /// Moves on by this frame's fingers and says what they did.
    pub fn step(&mut self, fingers: &[Finger]) -> TouchFrame {
        let find = |id: u64| fingers.iter().find(|f| f.id == id);
        let mut down: Vec<&Finger> = (fingers.iter())
            .filter(|f| f.state == FingerState::Down)
            .collect();
        down.sort_by_key(|f| f.id);
        let rest = if down.is_empty() {
            Gesture::Idle
        } else {
            Gesture::Spent
        };
        let (next, frame) = match *self {
            Gesture::Idle => match (down.as_slice(), fingers) {
                ([a, b, ..], _) => pinch(a, b),
                ([only], _) => (
                    Gesture::Press {
                        id: only.id,
                        start: only.at,
                    },
                    TouchFrame::resting(only.at),
                ),
                // A tap quicker than a frame is first seen already lifted.
                ([], [quick]) if quick.state == FingerState::Lifted => {
                    (Gesture::Idle, TouchFrame::tap(quick.at))
                }
                ([], _) => (Gesture::Idle, TouchFrame::default()),
            },
            Gesture::Press { id, start } => match find(id) {
                Some(f) if f.state == FingerState::Down => match others(&down, id) {
                    Some(other) => pinch(f, other),
                    None if fingers.len() > 1 => (Gesture::Spent, TouchFrame::at(f.at)),
                    None if f.at.distance(start) > MAX_TAP_TRAVEL_PX => (
                        Gesture::Drag {
                            id,
                            start,
                            last: f.at,
                        },
                        TouchFrame::drag(start, start, f.at),
                    ),
                    None => (*self, TouchFrame::resting(f.at)),
                },
                Some(f)
                    if f.state == FingerState::Lifted
                        && fingers.len() == 1
                        && f.at.distance(start) <= MAX_TAP_TRAVEL_PX =>
                {
                    (Gesture::Idle, TouchFrame::tap(f.at))
                }
                _ => (rest, TouchFrame::default()),
            },
            Gesture::Drag { id, start, last } => match find(id) {
                Some(f) if f.state == FingerState::Down => match others(&down, id) {
                    Some(other) => pinch(f, other),
                    None => (
                        Gesture::Drag {
                            id,
                            start,
                            last: f.at,
                        },
                        TouchFrame::drag(start, last, f.at),
                    ),
                },
                _ => (rest, TouchFrame::default()),
            },
            Gesture::Pinch {
                a,
                b,
                last_mid,
                last_gap,
            } => match (find(a), find(b)) {
                (Some(fa), Some(fb))
                    if fa.state == FingerState::Down && fb.state == FingerState::Down =>
                {
                    let mid = (fa.at + fb.at) / 2.0;
                    let gap = fa.at.distance(fb.at).max(MIN_PINCH_GAP_PX);
                    (
                        Gesture::Pinch {
                            a,
                            b,
                            last_mid: mid,
                            last_gap: gap,
                        },
                        TouchFrame {
                            orbit_px: mid - last_mid,
                            zoom: gap / last_gap,
                            ..TouchFrame::at(mid)
                        },
                    )
                }
                _ => (rest, TouchFrame::default()),
            },
            Gesture::Spent => (rest, TouchFrame::default()),
        };
        *self = next;
        frame
    }
}

/// The first finger down that is not `id`.
fn others<'a>(down: &[&'a Finger], id: u64) -> Option<&'a Finger> {
    down.iter().copied().find(|f| f.id != id)
}

/// Fingers closer than this are treated as this far apart, so a pinch never divides by zero.
const MIN_PINCH_GAP_PX: f32 = 1.0;

fn pinch(a: &Finger, b: &Finger) -> (Gesture, TouchFrame) {
    let mid = (a.at + b.at) / 2.0;
    (
        Gesture::Pinch {
            a: a.id,
            b: b.id,
            last_mid: mid,
            last_gap: a.at.distance(b.at).max(MIN_PINCH_GAP_PX),
        },
        TouchFrame::at(mid),
    )
}

/// The one cursor and click the game reads each frame, from the mouse or the fingers,
/// whichever was used last.
#[derive(Clone, Copy, Debug)]
pub struct Pointer {
    gesture: Gesture,
    mouse: Vec2,
    /// Where the last finger was, while touch is the input in use.
    touched: Option<Vec2>,
}

/// This frame's pointer: where it is, whether it clicked, and what the fingers did.
#[derive(Clone, Copy, Debug)]
pub struct PointerFrame {
    pub cursor: Vec2,
    pub clicked: bool,
    pub touch: TouchFrame,
}

impl Pointer {
    pub fn new(mouse: Vec2) -> Pointer {
        Pointer {
            gesture: Gesture::Idle,
            mouse,
            touched: None,
        }
    }

    /// Starts as if a finger had been used, for screenshots of the touch HUD.
    pub fn touched(at: Vec2) -> Pointer {
        Pointer {
            touched: Some(at),
            ..Pointer::new(at)
        }
    }

    /// Whether a finger was the last input used. Moving the mouse ends it.
    pub fn touching(&self) -> bool {
        self.touched.is_some()
    }

    pub fn step(&mut self, fingers: &[Finger], mouse: Vec2, mouse_clicked: bool) -> PointerFrame {
        let touch = self.gesture.step(fingers);
        if mouse != self.mouse || mouse_clicked {
            self.touched = None;
        }
        self.mouse = mouse;
        if touch.cursor.is_some() {
            self.touched = touch.cursor;
        }
        PointerFrame {
            cursor: self.touched.unwrap_or(mouse),
            clicked: mouse_clicked || touch.tap.is_some(),
            touch,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use macroquad::math::vec2;

    fn down(id: u64, at: Vec2) -> Finger {
        Finger {
            id,
            at,
            state: FingerState::Down,
        }
    }

    fn lifted(id: u64, at: Vec2) -> Finger {
        Finger {
            id,
            at,
            state: FingerState::Lifted,
        }
    }

    fn cancelled(id: u64, at: Vec2) -> Finger {
        Finger {
            id,
            at,
            state: FingerState::Cancelled,
        }
    }

    /// Steps through `frames` and returns every frame's result.
    fn run(frames: &[&[Finger]]) -> Vec<TouchFrame> {
        let mut g = Gesture::default();
        frames.iter().map(|f| g.step(f)).collect()
    }

    fn taps(out: &[TouchFrame]) -> Vec<Vec2> {
        out.iter().filter_map(|f| f.tap).collect()
    }

    fn orbit(out: &[TouchFrame]) -> Vec2 {
        out.iter().map(|f| f.orbit_px).sum()
    }

    fn pan(out: &[TouchFrame]) -> Vec2 {
        out.iter().map(|f| f.pan_px).sum()
    }

    #[test]
    fn a_finger_lifted_where_it_landed_taps_there_once() {
        let p = vec2(200.0, 150.0);
        let wobble = p + vec2(3.0, -2.0);
        let out = run(&[&[down(1, p)], &[down(1, wobble)], &[lifted(1, wobble)], &[]]);
        assert_eq!(taps(&out), vec![wobble]);
        assert_eq!(out[0].cursor, Some(p), "the finger aims while it is down");
        assert_eq!(out[2].cursor, Some(wobble), "the tap aims where it lifted");
        assert_eq!(pan(&out), Vec2::ZERO);
    }

    #[test]
    fn a_drag_past_the_slop_pans_by_the_finger_s_travel_and_never_taps() {
        let p = vec2(100.0, 100.0);
        let out = run(&[
            &[down(1, p)],
            &[down(1, p + vec2(30.0, 0.0))],
            &[down(1, p + vec2(50.0, 10.0))],
            &[lifted(1, p)],
        ]);
        assert!(taps(&out).is_empty());
        assert_eq!(pan(&out), vec2(50.0, 10.0));
        assert_eq!(orbit(&out), Vec2::ZERO);
        assert_eq!(
            out[2].dragged_from,
            Some(p),
            "the drag knows what it began on"
        );
        let resting: Vec<bool> = out.iter().map(|f| f.resting).collect();
        assert_eq!(
            resting,
            [true, false, false, false],
            "lifting no longer taps"
        );
    }

    #[test]
    fn dragging_away_and_back_before_lifting_does_not_tap() {
        let p = vec2(100.0, 100.0);
        let out = run(&[
            &[down(1, p)],
            &[down(1, p + vec2(40.0, 0.0))],
            &[down(1, p)],
            &[lifted(1, p)],
        ]);
        assert!(taps(&out).is_empty());
    }

    #[test]
    fn a_tap_first_seen_already_lifted_still_taps() {
        let p = vec2(50.0, 60.0);
        assert_eq!(taps(&run(&[&[lifted(7, p)]])), vec![p]);
    }

    #[test]
    fn a_cancelled_touch_never_taps() {
        let p = vec2(50.0, 60.0);
        assert!(taps(&run(&[&[down(1, p)], &[cancelled(1, p)]])).is_empty());
        assert!(taps(&run(&[&[cancelled(1, p)]])).is_empty());
    }

    #[test]
    fn spreading_two_fingers_zooms_in_around_their_midpoint() {
        let c = vec2(400.0, 300.0);
        let out = run(&[
            &[down(1, c - vec2(50.0, 0.0)), down(2, c + vec2(50.0, 0.0))],
            &[down(1, c - vec2(100.0, 0.0)), down(2, c + vec2(100.0, 0.0))],
        ]);
        assert!((out[1].zoom - 2.0).abs() < 1e-5, "{:?}", out[1]);
        assert_eq!(out[1].cursor, Some(c));
        assert_eq!(out[1].orbit_px, Vec2::ZERO);

        let out = run(&[
            &[down(1, c - vec2(100.0, 0.0)), down(2, c + vec2(100.0, 0.0))],
            &[down(1, c - vec2(50.0, 0.0)), down(2, c + vec2(50.0, 0.0))],
        ]);
        assert!(out[1].zoom < 1.0, "pinching closer zooms out");
    }

    #[test]
    fn two_fingers_moving_together_orbit_without_zooming_or_panning() {
        let (a, b) = (vec2(100.0, 100.0), vec2(200.0, 100.0));
        let step = vec2(15.0, -20.0);
        let out = run(&[
            &[down(1, a), down(2, b)],
            &[down(1, a + step), down(2, b + step)],
        ]);
        assert_eq!(orbit(&out), step);
        assert!((out[1].zoom - 1.0).abs() < 1e-5);
        assert_eq!(pan(&out), Vec2::ZERO);
        assert!(taps(&out).is_empty());
    }

    #[test]
    fn a_second_finger_turns_a_press_into_a_pinch_that_never_taps() {
        let (a, b) = (vec2(100.0, 100.0), vec2(200.0, 100.0));
        let out = run(&[
            &[down(1, a)],
            &[down(1, a), down(2, b)],
            &[down(1, a), down(2, b + vec2(100.0, 0.0))],
            &[lifted(1, a), lifted(2, b)],
        ]);
        assert!(out[2].zoom > 1.0);
        assert!(taps(&out).is_empty());
        assert_eq!(pan(&out), Vec2::ZERO);
    }

    #[test]
    fn a_second_finger_during_a_drag_stops_the_pan_and_pinches() {
        let a = vec2(100.0, 100.0);
        let b = vec2(300.0, 100.0);
        let out = run(&[
            &[down(1, a)],
            &[down(1, a + vec2(40.0, 0.0))],
            &[down(1, a + vec2(40.0, 0.0)), down(2, b)],
            &[down(1, a + vec2(60.0, 0.0)), down(2, b + vec2(20.0, 0.0))],
        ]);
        assert_eq!(pan(&out), vec2(40.0, 0.0), "only the one-finger part pans");
        assert_eq!(orbit(&out), vec2(20.0, 0.0));
    }

    #[test]
    fn lifting_one_pinch_finger_does_nothing_until_all_lift() {
        let (a, b) = (vec2(100.0, 100.0), vec2(200.0, 100.0));
        let far = b + vec2(200.0, 80.0);
        let out = run(&[
            &[down(1, a), down(2, b)],
            &[lifted(1, a), down(2, b)],
            &[down(2, far)],
            &[lifted(2, far)],
        ]);
        assert_eq!(pan(&out), Vec2::ZERO);
        assert_eq!(orbit(&out), Vec2::ZERO);
        assert!(taps(&out).is_empty());
        assert!(out.iter().all(|f| f.zoom == 1.0));
    }

    #[test]
    fn after_every_finger_lifts_the_next_touch_taps_again() {
        let (a, b) = (vec2(100.0, 100.0), vec2(200.0, 100.0));
        let p = vec2(500.0, 400.0);
        let out = run(&[
            &[down(1, a), down(2, b)],
            &[lifted(1, a), down(2, b)],
            &[lifted(2, b)],
            &[down(3, p)],
            &[lifted(3, p)],
        ]);
        assert_eq!(taps(&out), vec![p]);
    }

    #[test]
    fn two_fingers_tapped_together_do_not_click() {
        let (a, b) = (vec2(100.0, 100.0), vec2(200.0, 100.0));
        assert!(
            taps(&run(&[
                &[down(1, a), down(2, b)],
                &[lifted(1, a), lifted(2, b)]
            ]))
            .is_empty()
        );
        assert!(taps(&run(&[&[lifted(1, a), lifted(2, b)]])).is_empty());
    }

    #[test]
    fn the_pointer_clicks_on_a_tap_and_follows_whichever_device_moved_last() {
        let mouse = vec2(10.0, 10.0);
        let p = vec2(300.0, 200.0);
        let mut pointer = Pointer::new(mouse);
        let first = pointer.step(&[], mouse, false);
        assert_eq!((first.cursor, first.clicked), (mouse, false));

        assert!(!pointer.step(&[down(1, p)], mouse, false).clicked);
        let tap = pointer.step(&[lifted(1, p)], mouse, false);
        assert_eq!((tap.cursor, tap.clicked), (p, true));
        let after = pointer.step(&[], mouse, false);
        assert_eq!(
            (after.cursor, after.clicked),
            (p, false),
            "a still mouse does not take over"
        );

        let moved = mouse + vec2(1.0, 0.0);
        assert_eq!(pointer.step(&[], moved, false).cursor, moved);
        let click = pointer.step(&[], moved, true);
        assert_eq!((click.cursor, click.clicked), (moved, true));
    }
}
