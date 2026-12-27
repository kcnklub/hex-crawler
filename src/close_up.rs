//! The close-up of a strike: how far the camera has pushed in on the struck unit at a given
//! moment, and what the blow does to the attacker, the victim and the picture. Worked out from
//! the roll banner's clock alone, so any moment can be shown again. Pure: render.rs draws it.

use macroquad::math::{Rect, Vec2, vec2};

use crate::effects::{Animation, VictimMove, animation};
use crate::encounter::{Encounter, Strike, StrikeResult, UnitId};
use crate::roll_banner::{Frame, land_seconds, play_seconds};
use crate::view::{CloseLook, placement_of};

/// When the camera starts and stops moving in, in seconds from the start of the strike. It is
/// close before the first die can land.
const PUSH_IN: (f32, f32) = (0.1, 0.65);
/// Seconds the camera takes to go back to the player's own view, at the end of the strike.
const PULL_BACK: f32 = 0.3;
/// Seconds from the last die landing, when the attacker moves, to the blow landing.
const BLOW: f32 = 0.1;
/// Seconds the effect over the victim lasts.
const EFFECT: f32 = 0.65;
/// How far back in time each afterimage of a dodge is, in seconds, and how solid it is.
const AFTERIMAGES: [(f32, f32); 3] = [(0.05, 0.5), (0.1, 0.34), (0.15, 0.2)];

/// A value over time: `(seconds, value)` points, eased from each to the next.
type Track = [(f32, f32)];

/// A melee attacker leans back, throws itself at the victim and returns. In heights of its card
/// toward the victim, from the last die landing.
const LUNGE: &Track = &[
    (0.0, 0.0),
    (0.04, -0.06),
    (0.1, 0.4),
    (0.18, 0.38),
    (0.5, 0.0),
];
/// A shooter is pushed back by its own shot.
const KICK: &Track = &[(0.02, 0.0), (0.06, -0.1), (0.4, 0.0)];
/// The victim gets out of the way just before the blow lands, waits, and steps back. As a part
/// of the move's distance, from the last die landing.
const SIDESTEP: &Track = &[(0.0, 0.0), (0.14, 1.0), (0.4, 1.0), (0.68, 0.0)];
/// The victim is knocked away and comes back. From the blow.
const RECOIL: &Track = &[(0.0, 0.0), (0.05, 1.0), (0.14, 0.92), (0.55, 0.0)];
/// The victim is knocked away for good. From the blow.
const KNOCKED_DOWN: &Track = &[(0.0, 0.0), (0.06, 0.8), (0.65, 1.0)];
/// How solid a unit that was destroyed still is. From the blow.
const FALLING_APART: &Track = &[(0.1, 1.0), (0.62, 0.0)];
/// How red a wounded unit turns. From the blow.
const REDDEN: &Track = &[(0.0, 0.0), (0.03, 1.0), (0.12, 0.8), (0.45, 0.0)];
/// The word's size when it slams in. From the blow.
const WORD_SCALE: &Track = &[(0.0, 1.9), (0.1, 0.94), (0.17, 1.0)];
const WORD_OPACITY: &Track = &[(0.0, 0.0), (0.04, 1.0), (0.6, 1.0), (0.75, 0.0)];

fn at(track: &Track, seconds: f32) -> f32 {
    let next = track.partition_point(|&(when, _)| when <= seconds);
    match (next.checked_sub(1).map(|i| track[i]), track.get(next)) {
        (Some((_, value)), None) => value,
        (None, Some(&(_, value))) => value,
        (Some((from, a)), Some(&(to, b))) => a + (b - a) * ease((seconds - from) / (to - from)),
        (None, None) => 0.0,
    }
}

/// 0 to 1, starting and stopping gently.
fn ease(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// When the camera leaves the victim, in seconds from the start of `strike`.
pub fn pull_back_seconds(strike: &Strike) -> f32 {
    play_seconds(strike) - PULL_BACK
}

/// A fading picture of the victim where it stood a moment ago.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Afterimage {
    /// As `CloseUp::victim_offset`.
    pub offset: f32,
    pub opacity: f32,
}

/// The word over the victim.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Word {
    /// Its size as a part of its resting size.
    pub scale: f32,
    pub opacity: f32,
}

/// One moment of a strike's close-up.
pub struct CloseUp<'a> {
    pub strike: &'a Strike,
    pub animation: &'static Animation,
    /// Makes this strike's sparks fly differently from the next one's.
    pub seed: u64,
    /// How far in the camera is: 0 is the player's own view, 1 all the way close.
    pub push: f32,
    /// How far through the effect over the victim is, 0 to 1. `None` before the blow lands and
    /// once it is over.
    pub effect: Option<f32>,
    pub word: Option<Word>,
    /// How far the victim is off its place, in heights of its card, away from the attacker.
    pub victim_offset: f32,
    /// How far off the victim's place the effect is drawn: where a blow has knocked it to, or
    /// where a dodging unit was.
    pub effect_offset: f32,
    /// How solid the victim is; one that was destroyed fades to 0.
    pub victim_opacity: f32,
    /// How red the victim is, 0 to 1.
    pub victim_redness: f32,
    pub afterimages: Vec<Afterimage>,
    /// How far the attacker is off its place, in heights of its card, toward the victim.
    pub attacker_offset: f32,
    /// How far the blow has knocked the picture off its place, in heights of the free area.
    pub jolt: Vec2,
}

impl CloseUp<'_> {
    /// The close-up behind this frame of the roll banner, or `None` if the player skipped it.
    pub fn of<'a>(frame: &Frame<'a>) -> Option<CloseUp<'a>> {
        if frame.skipped {
            return None;
        }
        let strike = frame.strike;
        let animation = animation(strike.result, strike.weapon);
        let since_landed = frame.seconds - land_seconds(strike);
        let since_blow = since_landed - BLOW;

        let pushed_in = match frame.already_close {
            true => 1.0,
            false => ease((frame.seconds - PUSH_IN.0) / (PUSH_IN.1 - PUSH_IN.0)),
        };
        let not_pulled_back = match frame.stays_close {
            true => 1.0,
            false => ease((play_seconds(strike) - frame.seconds) / PULL_BACK),
        };
        let push = pushed_in.min(not_pulled_back);

        let offset_when = |ago: f32| match animation.victim_move {
            VictimMove::Sidestep(far) => far * at(SIDESTEP, since_landed - ago),
            VictimMove::Recoil(far) => far * at(RECOIL, since_blow - ago),
            VictimMove::KnockedDown(far) => far * at(KNOCKED_DOWN, since_blow - ago),
        };
        let victim_offset = offset_when(0.0);
        let afterimages = match animation.victim_move {
            VictimMove::Sidestep(far) => AFTERIMAGES
                .iter()
                .map(|&(ago, solid)| {
                    let offset = offset_when(ago);
                    // Gone once it has caught up with the victim.
                    let behind = ((victim_offset - offset) / far).abs();
                    Afterimage {
                        offset,
                        opacity: solid * (3.0 * behind).min(1.0),
                    }
                })
                .filter(|image| image.opacity > 0.01)
                .collect(),
            VictimMove::Recoil(_) | VictimMove::KnockedDown(_) => Vec::new(),
        };
        let destroyed = strike.result == StrikeResult::Destroyed;

        Some(CloseUp {
            strike,
            animation,
            seed: frame.index as u64 + 1,
            push,
            effect: (0.0..EFFECT)
                .contains(&since_blow)
                .then_some(since_blow / EFFECT),
            word: (since_blow >= 0.0).then(|| Word {
                scale: at(WORD_SCALE, since_blow),
                opacity: at(WORD_OPACITY, since_blow),
            }),
            victim_offset,
            effect_offset: match animation.victim_move {
                VictimMove::Sidestep(_) => 0.0,
                VictimMove::Recoil(far) | VictimMove::KnockedDown(far) => 0.75 * far,
            },
            victim_opacity: match destroyed {
                true => at(FALLING_APART, since_blow),
                false => 1.0,
            },
            victim_redness: animation.redness * at(REDDEN, since_blow),
            afterimages,
            attacker_offset: match strike.weapon.is_melee() {
                true => at(LUNGE, since_landed),
                false => at(KICK, since_landed),
            },
            jolt: push * animation.jolt * shake(since_blow),
        })
    }

    /// The units the board leaves out because the close-up draws them somewhere else. While the
    /// camera moves, both are drawn in the same place, so neither pops in or out.
    pub fn hidden_units(&self) -> Vec<UnitId> {
        let victim = self.strike.before.victim.id;
        match (self.push >= 1.0, self.victim_opacity < 1.0) {
            (true, _) => vec![victim, self.strike.attacker.id],
            (false, true) => vec![victim],
            (false, false) => vec![],
        }
    }

    /// Where the camera goes for this moment, showing the victim in `area` of the window.
    pub fn look(&self, encounter: &Encounter, area: Rect) -> CloseLook {
        CloseLook {
            victim: placement_of(encounter, &self.strike.before.victim),
            attacker: placement_of(encounter, &self.strike.attacker),
            push: self.push,
            jolt: self.jolt,
            area,
        }
    }
}

/// How a blow shakes the picture: hardest at first, gone within half a second.
fn shake(since_blow: f32) -> Vec2 {
    if since_blow < 0.0 {
        return Vec2::ZERO;
    }
    let t = since_blow;
    (-9.0 * t).exp() * vec2((62.0 * t).sin(), 0.7 * (47.0 * t).sin())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attack::{ActionDie, Outcome, WeaponKind};
    use crate::drone::Threat;
    use crate::encounter::{Before, Kind, Phase, Throw, Unit, UnitId};
    use crate::hex::Hex;
    use crate::roll_banner::RollBanner;

    /// Explorer 1 strikes the drone `victim` with one die.
    fn strike(victim: UnitId, result: StrikeResult) -> Strike {
        Strike {
            attacker: Unit::new(1, Kind::Explorer, Hex::new(0, 0)),
            victim: format!("Spindle Drone {victim}"),
            die: ActionDie::D6,
            throws: vec![Throw::Attack {
                face: 5,
                set_aside: None,
                outcome: Outcome::Hit,
                reroll: false,
            }],
            weapon: WeaponKind::Blade,
            result,
            before: Before {
                victim: Unit::new(victim, Kind::DRONE, Hex::new(1, 0)),
                log: 0,
                phase: Phase::ExplorerActivation {
                    unit: 1,
                    dice: vec![],
                    selected_die: None,
                    destiny_spent: 0,
                },
                threat: Threat::default(),
            },
        }
    }

    const RESULTS: [StrikeResult; 6] = [
        StrikeResult::Missed,
        StrikeResult::Blocked,
        StrikeResult::Saved,
        StrikeResult::Wounded,
        StrikeResult::Crit,
        StrikeResult::Destroyed,
    ];

    fn started(strikes: &[Strike]) -> RollBanner {
        let mut banner = RollBanner::default();
        banner.update(strikes, 0.0);
        banner
    }

    /// Shows the close-up `seconds` after the banner starts.
    fn at_second<'a>(banner: &RollBanner, strikes: &'a [Strike], seconds: f32) -> CloseUp<'a> {
        let frame = banner.shown(strikes, seconds as f64).unwrap();
        CloseUp::of(&frame).unwrap()
    }

    #[test]
    fn the_camera_starts_and_ends_with_the_player_and_is_close_while_the_die_lands() {
        let strikes = [strike(2, StrikeResult::Wounded)];
        let banner = started(&strikes);
        let push = |seconds| at_second(&banner, &strikes, seconds).push;
        let (landed, end) = (land_seconds(&strikes[0]), play_seconds(&strikes[0]));
        assert_eq!(push(0.0), 0.0);
        assert_eq!(push(landed - 0.2), 1.0, "before the die lands");
        assert_eq!(
            push(landed + BLOW + EFFECT),
            1.0,
            "until the effect is over"
        );
        assert!(push(end - 0.002) < 0.001);
    }

    #[test]
    fn the_camera_stays_in_for_a_volley_and_goes_back_between_two_victims() {
        let between = |second_victim| {
            let strikes = [
                strike(2, StrikeResult::Wounded),
                strike(second_victim, StrikeResult::Wounded),
            ];
            let banner = started(&strikes);
            let end = play_seconds(&strikes[0]);
            [end - 0.01, end + 0.01, end + 0.3]
                .map(|seconds| at_second(&banner, &strikes, seconds).push)
        };
        assert_eq!(between(2), [1.0; 3]);
        assert!(between(3).iter().take(2).all(|&push| push < 0.01));
    }

    #[test]
    fn a_strike_that_comes_too_late_to_hold_the_camera_starts_its_own_close_up() {
        let mut strikes = vec![strike(2, StrikeResult::Wounded)];
        let mut banner = started(&strikes);
        let end = play_seconds(&strikes[0]);
        let late = end - PULL_BACK / 2.0;
        let before = at_second(&banner, &strikes, late).push;
        strikes.push(strike(2, StrikeResult::Wounded));
        banner.update(&strikes, late as f64);
        assert_eq!(
            at_second(&banner, &strikes, late).push,
            before,
            "the camera does not jump"
        );
        assert_eq!(at_second(&banner, &strikes, end + 0.01).push, 0.0);
    }

    #[test]
    fn a_skipped_strike_has_no_close_up() {
        let strikes = [strike(2, StrikeResult::Wounded)];
        let mut banner = started(&strikes);
        banner.skip_close_ups();
        assert!(CloseUp::of(&banner.shown(&strikes, 1.0).unwrap()).is_none());
    }

    #[test]
    fn nothing_moves_before_the_last_die_lands_and_all_is_back_before_the_camera_leaves() {
        for result in RESULTS {
            let strikes = [strike(2, result)];
            let banner = started(&strikes);
            let landed = land_seconds(&strikes[0]) - 0.01;
            for seconds in [landed, pull_back_seconds(&strikes[0])] {
                let now = at_second(&banner, &strikes, seconds);
                assert_eq!(now.effect, None, "{result:?} at {seconds}");
                assert_eq!(now.attacker_offset, 0.0, "{result:?} at {seconds}");
                assert!(now.jolt.length() < 1e-3, "{result:?} at {seconds}");
                assert!(now.afterimages.is_empty(), "{result:?} at {seconds}");
                assert!(now.word.is_none_or(|w| w.opacity == 0.0));
                if result != StrikeResult::Destroyed {
                    assert_eq!(now.victim_offset, 0.0, "{result:?} at {seconds}");
                }
            }
        }
    }

    #[test]
    fn the_victim_shows_what_the_blow_did_to_it() {
        let struck = |result, since_blow: f32| {
            let strikes = [strike(2, result)];
            let seconds = land_seconds(&strikes[0]) + BLOW + since_blow;
            let now = at_second(&started(&strikes), &strikes, seconds);
            assert!(now.effect.is_some(), "{result:?}");
            (
                now.victim_offset,
                now.victim_opacity,
                now.victim_redness,
                now.afterimages.len(),
            )
        };
        let (dodge, solid, red, afterimages) = struck(StrikeResult::Missed, 0.02);
        assert!(dodge > 0.3 && solid == 1.0 && red == 0.0 && afterimages >= 2);
        let (blocked, _, red, _) = struck(StrikeResult::Blocked, 0.05);
        assert!(blocked < 0.1 && red == 0.0);
        let (wounded, solid, red, _) = struck(StrikeResult::Wounded, 0.05);
        assert!(wounded > blocked && solid == 1.0 && red > 0.0);
        let (crit, _, _, _) = struck(StrikeResult::Crit, 0.05);
        assert!(crit > wounded, "a crit hits harder");
        let (_, solid, _, _) = struck(StrikeResult::Destroyed, 0.64);
        assert_eq!(solid, 0.0, "gone by the end of the effect");
    }

    #[test]
    fn the_board_leaves_out_a_unit_the_close_up_has_moved_or_destroyed() {
        let strikes = [strike(2, StrikeResult::Destroyed)];
        let banner = started(&strikes);
        let hidden = |seconds| at_second(&banner, &strikes, seconds).hidden_units();
        assert_eq!(hidden(0.3), [] as [UnitId; 0], "both still in their places");
        assert_eq!(hidden(1.2), [2, 1]);
        assert_eq!(hidden(play_seconds(&strikes[0]) - 0.1), [2]);
    }
}
