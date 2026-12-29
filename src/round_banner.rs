//! The banner that announces each round: when it appears, how long it stays and how it fades.
//! `RoundBanner::frame` answers for one frame. It waits for a strike's dice to finish and gives
//! way to them, because the roll banner uses the same place. Pure: render.rs draws it.

/// Seconds the banner fades in.
const FADE_IN: f32 = 0.25;
/// Seconds it stays at full strength.
const HOLD: f32 = 1.6;
/// Seconds it fades out.
const FADE_OUT: f32 = 0.35;
/// Seconds from the banner appearing to it being gone.
pub const SECONDS: f32 = FADE_IN + HOLD + FADE_OUT;

/// The banner as one frame shows it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// The round that is starting.
    pub round: u32,
    pub opacity: f32,
}

/// Announces each round of a table's encounters once.
#[derive(Default)]
pub struct RoundBanner {
    /// The deal number and the round last seen.
    seen: Option<(u32, u32)>,
    state: State,
}

#[derive(Clone, Copy, Default)]
enum State {
    /// The round seen last needs no banner, or has had it.
    #[default]
    Idle,
    /// The round seen last gets its banner once no strike is playing.
    Waiting,
    /// On screen since this time, on the clock `frame` is given.
    Showing { since: f64 },
}

impl RoundBanner {
    /// What to show at `now`, a clock in seconds. Call it once per frame. A window that joins a
    /// deal after round 1 announces nothing until the next round starts.
    pub fn frame(
        &mut self,
        deal: u32,
        round: u32,
        strike_playing: bool,
        now: f64,
    ) -> Option<Frame> {
        let before = self.seen.replace((deal, round));
        if before != self.seen {
            let saw_this_deal = before.is_some_and(|(seen_deal, _)| seen_deal == deal);
            self.state = match saw_this_deal || round == 1 {
                true => State::Waiting,
                false => State::Idle,
            };
        }
        self.state = match self.state {
            State::Waiting if !strike_playing => State::Showing { since: now },
            State::Showing { since } if strike_playing || age(since, now) >= SECONDS => State::Idle,
            state => state,
        };
        let State::Showing { since } = self.state else {
            return None;
        };
        let age = age(since, now);
        let opacity = (age / FADE_IN).min((SECONDS - age) / FADE_OUT);
        Some(Frame {
            round,
            opacity: opacity.clamp(0.0, 1.0),
        })
    }
}

fn age(since: f64, now: f64) -> f32 {
    (now - since) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEAL: u32 = 1;
    /// Long enough after a banner starts for it to be at full strength.
    const FADED_IN: f64 = 1.0;
    const GONE: f64 = SECONDS as f64 + 0.01;

    fn round(frame: Option<Frame>) -> Option<u32> {
        frame.map(|f| f.round)
    }

    /// A banner that has finished announcing round 1 before the clock reads 10.
    fn after_round_1() -> RoundBanner {
        let mut banner = RoundBanner::default();
        banner.frame(DEAL, 1, false, 0.0);
        assert_eq!(banner.frame(DEAL, 1, false, GONE), None);
        banner
    }

    #[test]
    fn a_new_round_fades_in_holds_and_is_gone_until_the_next_one() {
        let mut banner = after_round_1();
        let mut opacity_at = |now| {
            let frame = banner.frame(DEAL, 2, false, now)?;
            assert_eq!(frame.round, 2);
            Some(frame.opacity)
        };
        assert_eq!(opacity_at(10.0), Some(0.0));
        let fading_in = opacity_at(10.1).unwrap();
        assert!(fading_in > 0.0 && fading_in < 1.0);
        assert_eq!(opacity_at(10.0 + FADED_IN), Some(1.0));
        let fading_out = opacity_at(9.9 + SECONDS as f64).unwrap();
        assert!(fading_out > 0.0 && fading_out < 1.0);
        assert_eq!(opacity_at(10.0 + GONE), None);
        assert_eq!(opacity_at(60.0), None);
        assert_eq!(round(banner.frame(DEAL, 3, false, 61.0)), Some(3));
    }

    #[test]
    fn it_waits_for_the_strike_that_is_playing_and_then_shows_in_full() {
        let mut banner = after_round_1();
        assert_eq!(banner.frame(DEAL, 2, true, 10.0), None);
        assert_eq!(banner.frame(DEAL, 2, true, 15.0), None);
        assert_eq!(round(banner.frame(DEAL, 2, false, 16.0)), Some(2));
        let full = banner.frame(DEAL, 2, false, 16.0 + FADED_IN).unwrap();
        assert_eq!(full.opacity, 1.0);
        assert_eq!(banner.frame(DEAL, 2, false, 16.0 + GONE), None);
    }

    #[test]
    fn a_strike_that_starts_while_it_shows_sends_it_away_for_good() {
        let mut banner = after_round_1();
        assert!(banner.frame(DEAL, 2, false, 10.0).is_some());
        assert_eq!(banner.frame(DEAL, 2, true, 10.5), None);
        assert_eq!(banner.frame(DEAL, 2, false, 11.0), None);
        assert_eq!(round(banner.frame(DEAL, 3, false, 30.0)), Some(3));
    }

    #[test]
    fn a_window_that_joins_after_round_1_announces_only_the_next_round() {
        let mut banner = RoundBanner::default();
        assert_eq!(banner.frame(DEAL, 4, false, 0.0), None);
        assert_eq!(banner.frame(DEAL, 4, false, 1.0), None);
        assert_eq!(round(banner.frame(DEAL, 5, false, 2.0)), Some(5));
    }

    #[test]
    fn every_new_deal_announces_round_1() {
        let mut banner = RoundBanner::default();
        assert_eq!(round(banner.frame(DEAL, 1, false, 0.0)), Some(1));
        assert_eq!(banner.frame(DEAL, 1, false, GONE), None);
        assert_eq!(round(banner.frame(DEAL + 1, 1, false, 10.0)), Some(1));
    }
}
