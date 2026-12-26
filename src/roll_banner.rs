//! The roll banner's timing: which strikes are new, when each one plays, and what each of its
//! dice shows at a given moment, tumbling or landed. Strikes play one after another. Also how
//! long a strike takes to play, which encounter.rs waits out before an enemy acts. Pure: render.rs
//! draws the frame.

use std::collections::VecDeque;

use crate::encounter::{Strike, Throw};

/// Seconds the banner fades in before its first die rolls.
const INTRO: f32 = 0.2;
/// Seconds a die tumbles before it lands.
const TUMBLE: f32 = 0.8;
/// Seconds between one die landing and the next one starting to tumble.
const GAP: f32 = 0.35;
/// Seconds the banner stays after its last die lands.
const HOLD: f32 = 0.9;
/// Seconds the banner fades out.
const FADE: f32 = 0.25;
/// How many times a tumbling die changes face before it lands.
const FLICKS: f32 = 9.0;

/// When throw `k` starts to tumble, in seconds from the start of its strike.
fn tumble_start(k: usize) -> f32 {
    INTRO + k as f32 * (TUMBLE + GAP)
}

/// Seconds from the banner appearing to its last die landing.
fn land_seconds(strike: &Strike) -> f32 {
    tumble_start(strike.throws.len().max(1) - 1) + TUMBLE
}

/// Seconds from the banner appearing to it being gone.
pub fn play_seconds(strike: &Strike) -> f32 {
    land_seconds(strike) + HOLD + FADE
}

/// The number of faces the die of `throw` has.
pub fn faces(strike: &Strike, throw: Throw) -> u8 {
    match throw {
        Throw::Attack { .. } => strike.die.faces(),
        Throw::Defence { die, .. } => die.faces(),
        Throw::Save { .. } => 20,
    }
}

/// What one throw's die shows at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Showing {
    /// The first throw, not rolled yet.
    Hidden,
    /// Rolling: the faces to draw this frame. `set_aside` is the best-of-two die beside it.
    /// `progress` runs from 0 to 1 over the tumble.
    Tumbling {
        face: u8,
        set_aside: Option<u8>,
        progress: f32,
    },
    /// On its real faces. `age` is the seconds since it landed.
    Landed {
        face: u8,
        set_aside: Option<u8>,
        age: f32,
    },
}

/// One frame of the banner: the strike playing, what each of its throws shows, in order, and
/// the banner's opacity. A throw after the first is left out until it starts rolling, so the
/// banner never shows a die is coming before the one before it lands.
#[derive(Debug, PartialEq)]
pub struct Frame<'a> {
    pub strike: &'a Strike,
    pub throws: Vec<Showing>,
    pub opacity: f32,
}

#[derive(Default)]
pub struct RollBanner {
    /// The strike list's length when `update` last saw it.
    seen: usize,
    /// The strikes playing or waiting to: each one's index in the list and its start time.
    queue: VecDeque<(usize, f64)>,
}

impl RollBanner {
    /// A banner that plays only strikes after the first `strikes`, so a window that joins
    /// mid-encounter does not replay old dice.
    pub fn past(strikes: usize) -> RollBanner {
        RollBanner {
            seen: strikes,
            queue: VecDeque::new(),
        }
    }

    /// Once per frame with the encounter's strikes and the clock in seconds. A new strike starts
    /// once the one before it is gone.
    pub fn update(&mut self, strikes: &[Strike], now: f64) {
        if strikes.len() < self.seen {
            *self = RollBanner::default();
        }
        let end = |&(i, at): &(usize, f64)| at + play_seconds(&strikes[i]) as f64;
        let mut free = self.queue.back().map_or(now, end).max(now);
        for (i, strike) in strikes.iter().enumerate().skip(self.seen) {
            self.queue.push_back((i, free));
            free += play_seconds(strike) as f64;
        }
        self.seen = strikes.len();
        while self.queue.front().is_some_and(|q| end(q) <= now) {
            self.queue.pop_front();
        }
    }

    /// How many strikes, from the start of `strikes`, have every die landed at `now`.
    pub fn landed(&self, strikes: &[Strike], now: f64) -> usize {
        let rolling = self.queue.iter().find(|&&(i, at)| {
            strikes
                .get(i)
                .is_none_or(|s| now < at + land_seconds(s) as f64)
        });
        rolling.map_or(self.seen, |&(i, _)| i).min(strikes.len())
    }

    /// The banner at `now`, or `None` when no strike is playing.
    pub fn shown<'a>(&self, strikes: &'a [Strike], now: f64) -> Option<Frame<'a>> {
        let (i, t) = self.queue.iter().find_map(|&(i, at)| {
            let t = (now - at) as f32;
            let strike = strikes.get(i)?;
            (0.0..play_seconds(strike)).contains(&t).then_some((i, t))
        })?;
        let strike = &strikes[i];
        let fade_out = (play_seconds(strike) - t) / FADE;
        let throws = (strike.throws.iter().enumerate())
            .map(|(k, &throw)| showing(strike, i, k, throw, t))
            .enumerate()
            .take_while(|&(k, shown)| k == 0 || shown != Showing::Hidden)
            .map(|(_, shown)| shown)
            .collect();
        Some(Frame {
            strike,
            throws,
            opacity: (t / INTRO).min(fade_out).clamp(0.0, 1.0),
        })
    }
}

/// What throw `k` of strike `i` shows `t` seconds into the strike.
fn showing(strike: &Strike, i: usize, k: usize, throw: Throw, t: f32) -> Showing {
    let (face, set_aside) = match throw {
        Throw::Attack {
            face, set_aside, ..
        }
        | Throw::Defence {
            face, set_aside, ..
        } => (face, set_aside),
        Throw::Save { face, .. } => (face, None),
    };
    let rolling = t - tumble_start(k);
    if rolling < 0.0 {
        return Showing::Hidden;
    }
    if rolling >= TUMBLE {
        return Showing::Landed {
            face,
            set_aside,
            age: rolling - TUMBLE,
        };
    }
    let faces = faces(strike, throw);
    let seed = ((i as u64) << 8) | ((k as u64) << 1);
    let progress = rolling / TUMBLE;
    Showing::Tumbling {
        face: flicker(faces, seed, progress),
        set_aside: set_aside.map(|_| flicker(faces, seed | 1, progress)),
        progress,
    }
}

/// The face a tumbling die shows `progress` (0 to 1) of the way through its tumble. It changes
/// fast at first and slower toward the end, never to the face it just showed. The same `seed`
/// always flicks through the same faces.
fn flicker(faces: u8, seed: u64, progress: f32) -> u8 {
    let eased = 1.0 - (1.0 - progress).powi(2);
    let flicks = (FLICKS * eased) as u64;
    let mut face = mixed(seed) % faces as u64;
    for n in 1..=flicks {
        face = (face + 1 + mixed(seed ^ (n << 16)) % (faces as u64 - 1)) % faces as u64;
    }
    face as u8 + 1
}

/// A well-scrambled number from `x`, the same every time (SplitMix64's finaliser).
fn mixed(x: u64) -> u64 {
    let x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attack::ActionDie;
    use crate::drone::Threat;
    use crate::encounter::{Before, Kind, Phase, StrikeResult, Unit};
    use crate::hex::Hex;
    use crate::negavolt;

    fn attack(face: u8, set_aside: Option<u8>, reroll: bool) -> Throw {
        let outcome = ActionDie::D8.outcome(face);
        Throw::Attack {
            face,
            set_aside,
            outcome,
            reroll,
        }
    }

    fn strike(throws: Vec<Throw>) -> Strike {
        Strike {
            attacker: Unit::new(1, Kind::Explorer, Hex::new(0, 0)),
            victim: "Negavolt Cultist 2".to_string(),
            die: ActionDie::D8,
            throws,
            melee: false,
            result: StrikeResult::Wounded,
            before: Before {
                victim: Unit::new(2, Kind::Enemy(&negavolt::CARD), Hex::new(1, 0)),
                log: 0,
                phase: Phase::Over(crate::stats::Finished::new(
                    crate::stats::Ending::Defeat,
                    &[],
                )),
                threat: Threat::default(),
            },
        }
    }

    /// A miss, its re-roll that hits, and a wound save that fails.
    fn three_throws() -> Strike {
        strike(vec![
            attack(2, None, false),
            attack(6, None, true),
            Throw::Save {
                face: 11,
                bonus: 2,
                min_total: 20,
                negated: false,
            },
        ])
    }

    fn started(strikes: &[Strike]) -> RollBanner {
        let mut banner = RollBanner::default();
        banner.update(strikes, 0.0);
        banner
    }

    fn at(banner: &mut RollBanner, strikes: &[Strike], now: f64) -> Option<Vec<Showing>> {
        banner.update(strikes, now);
        banner.shown(strikes, now).map(|f| f.throws)
    }

    #[test]
    fn each_die_lands_on_its_real_faces() {
        let strikes = [strike(vec![attack(7, Some(3), false)])];
        let mut banner = started(&strikes);
        let end = play_seconds(&strikes[0]) as f64;
        let landed = at(&mut banner, &strikes, end - 0.01).unwrap();
        assert!(matches!(
            landed[..],
            [Showing::Landed {
                face: 7,
                set_aside: Some(3),
                ..
            }]
        ));
    }

    #[test]
    fn a_tumbling_die_shows_faces_it_has_and_keeps_changing() {
        let strikes = [strike(vec![attack(7, Some(3), false)])];
        let mut banner = started(&strikes);
        let mut seen = Vec::new();
        for step in 1..100 {
            let now = tumble_start(0) as f64 + step as f64 * 0.008;
            if let Some(Showing::Tumbling {
                face, set_aside, ..
            }) = at(&mut banner, &strikes, now).unwrap().first().copied()
            {
                assert!((1..=8).contains(&face), "face {face} on a d8");
                assert!(set_aside.is_some(), "both best-of-two dice tumble");
                seen.push(face);
            }
        }
        seen.dedup();
        assert!(seen.len() > 4, "it flicked through {seen:?}");
    }

    #[test]
    fn throws_land_in_the_order_they_were_rolled() {
        let strikes = [three_throws()];
        let mut banner = started(&strikes);
        let kinds = |shown: Vec<Showing>| -> Vec<&str> {
            (shown.iter())
                .map(|s| match s {
                    Showing::Hidden => "hidden",
                    Showing::Tumbling { .. } => "tumbling",
                    Showing::Landed { .. } => "landed",
                })
                .collect()
        };
        let mut kinds_at = |now| kinds(at(&mut banner, &strikes, now).unwrap());
        assert_eq!(kinds_at(0.1), ["hidden"]);
        assert_eq!(kinds_at(0.5), ["tumbling"]);
        assert_eq!(
            kinds_at(1.1),
            ["landed"],
            "the next die is not shown before it rolls"
        );
        assert_eq!(kinds_at(1.6), ["landed", "tumbling"]);
        assert_eq!(kinds_at(2.6), ["landed", "landed", "tumbling"]);
        assert_eq!(kinds_at(3.5), ["landed", "landed", "landed"]);
    }

    #[test]
    fn the_banner_is_gone_after_play_seconds() {
        let strikes = [three_throws()];
        let mut banner = started(&strikes);
        let end = play_seconds(&strikes[0]) as f64;
        assert!(at(&mut banner, &strikes, end - 0.01).is_some());
        assert_eq!(at(&mut banner, &strikes, end + 0.01), None);
    }

    #[test]
    fn the_banner_fades_in_and_out() {
        let strikes = [three_throws()];
        let banner = started(&strikes);
        let opacity = |now| banner.shown(&strikes, now).unwrap().opacity;
        let end = play_seconds(&strikes[0]) as f64;
        assert!(opacity(0.0) < 0.1);
        assert_eq!(opacity(1.0), 1.0);
        assert!(opacity(end - 0.01) < 0.1);
    }

    #[test]
    fn strikes_that_arrive_together_play_one_after_another() {
        let strikes = [
            strike(vec![attack(5, None, false)]),
            strike(vec![attack(8, None, false)]),
        ];
        let mut banner = started(&strikes);
        let first = play_seconds(&strikes[0]) as f64;
        banner.update(&strikes, first - 0.01);
        let playing = banner.shown(&strikes, first - 0.01).unwrap();
        assert_eq!(playing.strike, &strikes[0]);
        banner.update(&strikes, first + 0.01);
        let playing = banner.shown(&strikes, first + 0.01).unwrap();
        assert_eq!(playing.strike, &strikes[1]);
        assert_eq!(playing.throws, [Showing::Hidden], "the second starts fresh");
    }

    #[test]
    fn a_strike_that_comes_while_one_plays_waits_its_turn() {
        let mut strikes = vec![strike(vec![attack(5, None, false)])];
        let mut banner = started(&strikes);
        strikes.push(strike(vec![attack(8, None, false)]));
        banner.update(&strikes, 1.0);
        assert_eq!(banner.shown(&strikes, 1.0).unwrap().strike, &strikes[0]);
        let first = play_seconds(&strikes[0]) as f64;
        let both = first + play_seconds(&strikes[1]) as f64;
        banner.update(&strikes, both - 0.01);
        let playing = banner.shown(&strikes, both - 0.01).unwrap();
        assert_eq!(playing.strike, &strikes[1]);
        assert_eq!(at(&mut banner, &strikes, both + 0.01), None);
    }

    #[test]
    fn a_banner_made_past_the_old_strikes_plays_only_new_ones() {
        let mut strikes = vec![three_throws()];
        let mut banner = RollBanner::past(strikes.len());
        assert_eq!(at(&mut banner, &strikes, 0.5), None);
        strikes.push(strike(vec![attack(5, None, false)]));
        banner.update(&strikes, 1.0);
        assert_eq!(banner.shown(&strikes, 1.5).unwrap().strike, &strikes[1]);
    }

    #[test]
    fn a_strike_has_landed_once_its_last_die_lands() {
        let strikes = [three_throws()];
        let mut banner = started(&strikes);
        let landed_at = |banner: &mut RollBanner, now| {
            banner.update(&strikes, now);
            banner.landed(&strikes, now)
        };
        assert_eq!(landed_at(&mut banner, 2.6), 0, "the save is still tumbling");
        assert_eq!(landed_at(&mut banner, 3.5), 1, "before the banner fades");
        let end = play_seconds(&strikes[0]) as f64;
        assert_eq!(landed_at(&mut banner, end + 1.0), 1);
    }

    #[test]
    fn strikes_land_one_after_another() {
        let strikes = [
            strike(vec![attack(5, None, false)]),
            strike(vec![attack(8, None, false)]),
        ];
        let mut banner = started(&strikes);
        assert_eq!(banner.landed(&strikes, 0.5), 0);
        let first = play_seconds(&strikes[0]) as f64;
        banner.update(&strikes, first - 0.01);
        assert_eq!(banner.landed(&strikes, first - 0.01), 1);
        banner.update(&strikes, first + 0.5);
        assert_eq!(banner.landed(&strikes, first + 0.5), 1);
        banner.update(&strikes, first + 1.1);
        assert_eq!(banner.landed(&strikes, first + 1.1), 2);
    }

    #[test]
    fn strikes_from_before_the_banner_count_as_landed() {
        let mut strikes = vec![three_throws(), three_throws()];
        let mut banner = RollBanner::past(strikes.len());
        assert_eq!(banner.landed(&strikes, 0.0), 2);
        strikes.push(strike(vec![attack(5, None, false)]));
        assert_eq!(banner.landed(&strikes, 0.0), 2, "a strike not seen yet");
        banner.update(&strikes, 0.0);
        assert_eq!(banner.landed(&strikes, 0.5), 2);
    }

    #[test]
    fn a_shorter_strike_list_starts_over() {
        let old = [three_throws(), three_throws(), three_throws()];
        let mut banner = started(&old);
        let new = [strike(vec![attack(8, None, false)])];
        banner.update(&new, 1.0);
        let frame = banner.shown(&new, 1.0).unwrap();
        assert_eq!(
            frame.strike, &new[0],
            "the new encounter's strike plays at once"
        );
    }
}
