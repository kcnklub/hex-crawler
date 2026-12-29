//! The roll banner's timing: which strikes are new, when each one plays, and what each of its
//! dice shows at a given moment, tumbling or landed. Strikes play one after another. Also how
//! long a strike takes to play, which encounter.rs waits out before an enemy acts, and which
//! strikes' close-ups the player skipped. Pure: render.rs draws the frame.

use std::collections::VecDeque;

use crate::close_up;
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
pub fn land_seconds(strike: &Strike) -> f32 {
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
    /// The strike's place in the encounter's list.
    pub index: usize,
    /// Seconds since the strike started playing.
    pub seconds: f32,
    /// Whether the close-up of the strike before was of this same pair and never pulled back.
    pub already_close: bool,
    /// Whether the next strike is between the same pair, so the close-up does not pull back.
    pub stays_close: bool,
    /// Whether the player skipped this strike's close-up.
    pub skipped: bool,
    pub throws: Vec<Showing>,
    pub opacity: f32,
}

/// A strike playing or waiting to.
struct Queued {
    /// Its place in the encounter's list.
    index: usize,
    /// When it starts, on the clock `update` is given.
    start: f64,
    already_close: bool,
    skipped: bool,
}

impl Queued {
    fn seconds(&self, now: f64) -> f32 {
        (now - self.start) as f32
    }
}

#[derive(Default)]
pub struct RollBanner {
    /// The strike list's length when `update` last saw it.
    seen: usize,
    /// The strikes playing or waiting to, in order.
    queue: VecDeque<Queued>,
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
        let end = |q: &Queued| q.start + play_seconds(&strikes[q.index]) as f64;
        for (index, strike) in strikes.iter().enumerate().skip(self.seen) {
            let last = self.queue.back();
            // One that comes too late to hold the camera close starts its own close-up.
            let already_close = last.is_some_and(|q| {
                same_pair(&strikes[q.index], strike)
                    && !q.skipped
                    && q.seconds(now) < close_up::pull_back_seconds(&strikes[q.index])
            });
            self.queue.push_back(Queued {
                index,
                start: last.map_or(now, end).max(now),
                already_close,
                skipped: false,
            });
        }
        self.seen = strikes.len();
        while self.queue.front().is_some_and(|q| end(q) <= now) {
            self.queue.pop_front();
        }
    }

    /// Skips the close-up of every strike playing or waiting. Their dice still roll.
    pub fn skip_close_ups(&mut self) {
        for queued in &mut self.queue {
            queued.skipped = true;
        }
    }

    /// How many strikes, from the start of `strikes`, have every die landed at `now`.
    pub fn landed(&self, strikes: &[Strike], now: f64) -> usize {
        self.past_moment(strikes, |q, strike| q.seconds(now) >= land_seconds(strike))
    }

    /// How many strikes, from the start of `strikes`, have nothing left to show on the board at
    /// `now`. One whose close-up was skipped has nothing left once its dice land.
    pub fn finished(&self, strikes: &[Strike], now: f64) -> usize {
        self.past_moment(strikes, |q, strike| {
            let end = match q.skipped {
                true => land_seconds(strike),
                false => play_seconds(strike),
            };
            q.seconds(now) >= end
        })
    }

    /// How many strikes come before the first one still queued that is not yet `past`.
    fn past_moment(&self, strikes: &[Strike], past: impl Fn(&Queued, &Strike) -> bool) -> usize {
        let first = (self.queue.iter()).find(|q| strikes.get(q.index).is_none_or(|s| !past(q, s)));
        first.map_or(self.seen, |q| q.index).min(strikes.len())
    }

    /// The banner at `now`, or `None` when no strike is playing.
    pub fn shown<'a>(&self, strikes: &'a [Strike], now: f64) -> Option<Frame<'a>> {
        let (place, queued) = self.queue.iter().enumerate().find(|(_, q)| {
            (strikes.get(q.index)).is_some_and(|s| (0.0..play_seconds(s)).contains(&q.seconds(now)))
        })?;
        let (i, t) = (queued.index, queued.seconds(now));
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
            index: i,
            seconds: t,
            already_close: queued.already_close,
            stays_close: (self.queue.get(place + 1)).is_some_and(|q| q.already_close),
            skipped: queued.skipped,
            throws,
            opacity: (t / INTRO).min(fade_out).clamp(0.0, 1.0),
        })
    }
}

/// Whether both strikes are by the same unit from the same hex at the same unit, as in a volley,
/// so one camera angle suits both.
fn same_pair(a: &Strike, b: &Strike) -> bool {
    let pair = |s: &Strike| (s.attacker.id, s.attacker.pos, s.before.victim.id);
    pair(a) == pair(b)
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
pub fn mixed(x: u64) -> u64 {
    let x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attack::{ActionDie, WeaponKind};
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
            weapon: WeaponKind::Gun,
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
    fn until_a_die_lands_nothing_shows_what_comes_after_it() {
        let whole = [three_throws()];
        for dice in 1..whole[0].throws.len() {
            let cut = [strike(whole[0].throws[..dice].to_vec())];
            let (mut a, mut b) = (started(&whole), started(&cut));
            let last_lands = f64::from(land_seconds(&cut[0]));
            for i in 0..200 {
                let now = last_lands * f64::from(i) / 200.0;
                assert_eq!(at(&mut a, &whole, now), at(&mut b, &cut, now), "{now} s in");
            }
        }
    }

    /// The pace of combat: a close-up plays inside this time and never adds to it.
    #[test]
    fn a_strike_plays_for_just_over_2_seconds_and_each_further_die_adds_just_over_1() {
        let one = play_seconds(&strike(vec![attack(5, None, false)]));
        assert!((one - 2.15).abs() < 1e-4, "{one}");
        let three = play_seconds(&three_throws());
        assert!((three - one - 2.0 * 1.15).abs() < 1e-4, "{three}");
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
    fn a_strike_finishes_when_its_banner_goes_or_once_landed_if_skipped() {
        let strikes = [strike(vec![attack(5, None, false)])];
        let mut banner = started(&strikes);
        let landed = land_seconds(&strikes[0]) as f64 + 0.01;
        let end = play_seconds(&strikes[0]) as f64;
        assert_eq!(banner.finished(&strikes, landed), 0);
        assert_eq!(banner.finished(&strikes, end + 0.01), 1);
        banner.skip_close_ups();
        assert_eq!(banner.finished(&strikes, landed - 0.1), 0);
        assert_eq!(banner.finished(&strikes, landed), 1);
    }

    #[test]
    fn a_skip_covers_the_strikes_queued_so_far_and_not_later_ones() {
        let mut strikes = vec![strike(vec![attack(5, None, false)]); 2];
        let mut banner = started(&strikes);
        banner.skip_close_ups();
        strikes.push(strikes[0].clone());
        banner.update(&strikes, 0.5);
        let one = play_seconds(&strikes[0]) as f64;
        let frame = |k: usize| banner.shown(&strikes, k as f64 * one + 0.5).unwrap();
        assert_eq!([0, 1, 2].map(|k| frame(k).skipped), [true, true, false]);
        assert!(
            !frame(2).already_close,
            "the camera is back with the player by then"
        );
        assert!(
            matches!(frame(1).throws[..], [Showing::Tumbling { .. }]),
            "the dice still roll"
        );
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
