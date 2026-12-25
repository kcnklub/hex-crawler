//! What the table shows while strikes play: which strike's dice are rolling, its close-up, and
//! the encounter as those dice have revealed it. `StrikePlayback::moment` answers for one frame.
//! Its parts are roll_banner.rs (the dice's timing) and close_up.rs (the camera and the blow).
//! Pure: render.rs draws it.

mod close_up;
mod roll_banner;

use macroquad::math::Rect;

use crate::encounter::{Encounter, Phase, Strike, StrikeResult, Unit, UnitId};
use crate::session::Play;
use crate::table::Deal;
use crate::view::CloseLook;

pub use close_up::CloseUp;
pub use roll_banner::{Frame, Showing, faces, play_seconds};

use roll_banner::RollBanner;

/// What the player did this frame that brings back their own view of the board.
#[derive(Clone, Copy, Default)]
pub struct BoardInput {
    /// Clicked the board, not the HUD over it.
    pub clicked: bool,
    pub moved_camera: bool,
}

/// Plays a table's strikes one after another, each once.
#[derive(Default)]
pub struct StrikePlayback {
    /// The number of the deal being played.
    deal: Option<u32>,
    banner: RollBanner,
}

impl StrikePlayback {
    /// What to show at `now`, a clock in seconds. Call it once per frame: a strike starts to play
    /// at the first call that sees it. Strikes already there when a deal is first seen never
    /// play, so a window that joins mid-encounter does not replay old dice.
    pub fn moment<'a>(&mut self, play: Play<'a>, now: f64, input: BoardInput) -> Moment<'a> {
        let encounter = &play.deal.encounter;
        let strikes = &encounter.strikes;
        if self.deal != Some(play.deal.number) {
            self.deal = Some(play.deal.number);
            self.banner = RollBanner::past(strikes.len());
        }
        self.banner.update(strikes, now);
        let in_close_up = (self.banner.shown(strikes, now)).is_some_and(|frame| !frame.skipped);
        // The view was moving under the cursor, so the click only brings back the player's own.
        let took_click = input.clicked && in_close_up;
        if took_click || input.moved_camera {
            self.banner.skip_close_ups();
        }
        let landed = self.banner.landed(strikes, now);
        let finished = self.banner.finished(strikes, now);
        let roll = self.banner.shown(strikes, now);
        Moment {
            play,
            rewound: rewound(encounter, landed, finished).map(|encounter| Deal {
                number: play.deal.number,
                encounter,
                seats: play.deal.seats.clone(),
                expedition: play.deal.expedition.clone(),
            }),
            close_up: roll.as_ref().and_then(CloseUp::of),
            roll,
            took_click,
        }
    }
}

/// Everything a table shows of its strikes in one frame.
pub struct Moment<'a> {
    play: Play<'a>,
    /// The deal as the dice have revealed it, while that differs from the real one.
    rewound: Option<Deal>,
    close_up: Option<CloseUp<'a>>,
    /// The roll banner, while a strike plays.
    pub roll: Option<Frame<'a>>,
    /// Whether this frame's click on the board only skipped a close-up and must do nothing else.
    pub took_click: bool,
}

impl<'a> Moment<'a> {
    /// The table to draw: nothing a strike did shows before its dice land, and who may act is
    /// from the same moment. Only for drawing; what a player may really do comes from the real one.
    pub fn play(&self) -> Play<'_> {
        match &self.rewound {
            Some(deal) => self.play.showing(deal),
            None => self.play,
        }
    }

    /// The close-up and where its camera goes, showing the victim in `area` of the window.
    pub fn close_up(&self, area: Rect) -> Option<(&CloseUp<'a>, CloseLook)> {
        let close_up = self.close_up.as_ref()?;
        Some((close_up, close_up.look(&self.play().deal.encounter, area)))
    }

    /// The units the board leaves out because the close-up draws them.
    pub fn hidden_units(&self) -> Vec<UnitId> {
        (self.close_up.as_ref()).map_or(vec![], CloseUp::hidden_units)
    }
}

/// The roll banner `seconds` into `strike`, for a screenshot of a strike no encounter holds.
pub fn roll_of(strike: &Strike, seconds: f64) -> Option<Frame<'_>> {
    let strikes = std::slice::from_ref(strike);
    let mut banner = RollBanner::default();
    banner.update(strikes, 0.0);
    banner.shown(strikes, seconds)
}

/// `encounter` as the board shows it while strikes still play. The first `landed` strikes
/// have every die down, so what they did shows; the later ones have not changed anything yet.
/// The first `finished` have played to the end. A strike between the two keeps a unit it
/// destroyed standing, with every wound taken, and keeps the encounter from showing as over.
/// `None` when every strike has finished.
fn rewound(encounter: &Encounter, landed: usize, finished: usize) -> Option<Encounter> {
    let unfinished = (encounter.strikes.get(finished..)).filter(|s| !s.is_empty())?;
    let (falling, rolling) = unfinished.split_at(landed.saturating_sub(finished));
    let mut shown = encounter.clone();
    if let Some(Strike { before, .. }) = rolling.first() {
        shown.log.truncate(before.log);
        shown.threat = before.threat;
    }
    if matches!(encounter.phase, Phase::Over(_))
        && let Some(Strike { before, .. }) = rolling.first().or(falling.last())
    {
        shown.phase = before.phase.clone();
    }
    let mut restored = Vec::new();
    for Strike { before, .. } in rolling {
        for unit in std::iter::once(&before.victim).chain(&before.others) {
            if !restored.contains(&unit.id) {
                restored.push(unit.id);
                stand(&mut shown.units, unit.clone());
            }
        }
    }
    for Strike { before, result, .. } in falling {
        if *result == StrikeResult::Destroyed && !restored.contains(&before.victim.id) {
            stand(&mut shown.units, before.victim.with_every_wound());
        }
        for unit in &before.others {
            if encounter.unit(unit.id).is_none() && !restored.contains(&unit.id) {
                stand(&mut shown.units, unit.with_every_wound());
            }
        }
    }
    Some(shown)
}

/// Puts `unit` in place of the one with its id, or back in id order if that one is gone.
fn stand(units: &mut Vec<Unit>, unit: Unit) {
    match units.iter_mut().find(|u| u.id == unit.id) {
        Some(standing) => *standing = unit,
        None => {
            let at = units.partition_point(|u| u.id < unit.id);
            units.insert(at, unit);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encounter::{AbilityUse, Bonus, Die, DieRef, Health, Kind, stats};
    use crate::enemy_turn::testing::{h, line_board, table as encounter_of};
    use crate::gear::Gear;
    use crate::rng::doubles::{Script, Zero};
    use crate::roster::Party;
    use crate::stats::Ending;
    use crate::table::{Control, Table};

    /// Kyle hosts and plays explorer 1; Alice plays explorer 2.
    const ALICES: UnitId = 2;
    const DRONE: UnitId = 5;
    /// When a strike of one die has just landed, and when it is just over, from its start.
    const LANDED: f64 = 1.05;
    const OVER: f64 = 2.2;

    /// A two-player table where `explorer` is active, with a drone `distance` hexes away.
    fn table_with_drone_at(distance: i32, explorer: UnitId) -> Table {
        let mut table = Table::new("Kyle".to_string());
        table.seat("Alice").unwrap();
        deal(&mut table, distance, explorer);
        table
    }

    fn deal(table: &mut Table, distance: i32, explorer: UnitId) {
        if let Some(encounter) = table.encounter_mut() {
            encounter.end(Ending::Victory);
        }
        table.take(table.steps()[0], Party::Random, &mut Zero);
        let units = vec![
            Unit::new(explorer, Kind::Explorer, h(0)),
            Unit::new(DRONE, Kind::DRONE, h(distance)),
        ];
        let mut encounter = encounter_of(line_board(12), units);
        let die = Die {
            value: 6,
            spent: false,
        };
        encounter.phase = Phase::ExplorerActivation {
            unit: explorer,
            dice: vec![die; 4],
            selected_die: None,
            destiny_spent: 0,
            bonus: Bonus::default(),
        };
        *table.encounter_mut().unwrap() = encounter;
    }

    /// The active explorer attacks the drone with its own die `die`, and the attack rolls `face`.
    fn attack(table: &mut Table, die: usize, face: u32) {
        let encounter = table.encounter_mut().unwrap();
        encounter.select_die(DieRef::Own(die));
        let attack = AbilityUse {
            ability: 1,
            target: crate::ability::Target::Unit(DRONE),
        };
        (encounter.use_ability(attack, &mut Script(vec![face - 1]))).unwrap();
    }

    fn play<'a>(table: &'a Table, me: &'a str) -> Play<'a> {
        Play {
            table,
            me,
            deal: table.deal().unwrap(),
            control: table.control_for(me),
        }
    }

    /// A playback that has seen `table` before anyone struck.
    fn watching(table: &Table) -> StrikePlayback {
        let mut playback = StrikePlayback::default();
        playback.moment(play(table, "Kyle"), 0.0, BoardInput::default());
        playback
    }

    fn at<'a>(playback: &mut StrikePlayback, table: &'a Table, now: f64) -> Moment<'a> {
        playback.moment(play(table, "Kyle"), now, BoardInput::default())
    }

    fn drone_wounds(moment: &Moment) -> Option<usize> {
        moment.play().deal.encounter.unit(DRONE)?.enemy_wounds()
    }

    fn log_len(moment: &Moment) -> usize {
        moment.play().deal.encounter.log.len()
    }

    const CLICK: BoardInput = BoardInput {
        clicked: true,
        moved_camera: false,
    };
    const CAMERA: BoardInput = BoardInput {
        clicked: false,
        moved_camera: true,
    };

    #[test]
    fn a_hit_shows_only_once_its_dice_have_landed() {
        let mut table = table_with_drone_at(3, 1);
        let mut playback = watching(&table);
        let lines_before = table.deal().unwrap().encounter.log.len();
        attack(&mut table, 0, 5);
        let rolling = at(&mut playback, &table, 0.0);
        assert_eq!(drone_wounds(&rolling), Some(0));
        assert_eq!(log_len(&rolling), lines_before, "no line about the hit yet");
        let landed = at(&mut playback, &table, LANDED);
        assert_eq!(drone_wounds(&landed), Some(1));
        assert!(log_len(&landed) > lines_before);
        assert!(landed.roll.is_some(), "the banner still shows the die");
        let over = at(&mut playback, &table, OVER);
        assert_eq!(drone_wounds(&over), Some(1));
        assert!(over.roll.is_none() && over.close_up(Rect::default()).is_none());
    }

    #[test]
    fn a_destroyed_unit_stands_and_the_encounter_goes_on_until_the_strike_is_over() {
        let mut table = table_with_drone_at(1, 1);
        let mut playback = watching(&table);
        attack(&mut table, 0, 9);
        let real = &table.deal().unwrap().encounter;
        assert_eq!(real.outcome(), Some(Ending::Victory));
        for (now, wounds, ending) in [
            (0.0, Some(0), None),
            (LANDED, Some(3), None),
            (OVER, None, Some(Ending::Victory)),
        ] {
            let moment = at(&mut playback, &table, now);
            assert_eq!(drone_wounds(&moment), wounds, "at {now}");
            assert_eq!(moment.play().deal.encounter.outcome(), ending, "at {now}");
        }
    }

    #[test]
    fn every_unit_the_gear_destroys_stands_until_the_strike_is_over() {
        let mut table = table_with_drone_at(2, 1);
        let encounter = table.encounter_mut().unwrap();
        let stacked = [DRONE + 1, DRONE + 2];
        (encounter.units).extend(stacked.map(|id| Unit::new(id, Kind::DRONE, h(2))));
        let max = stats(Kind::DRONE).max_wounds();
        for drone in encounter.units.iter_mut().filter(|u| u.id >= DRONE) {
            drone.health = Health::Enemy(max - 2);
        }
        let gear = [Gear::CondemnorRound, Gear::FocusingIris];
        encounter.packs.get_mut(&1).unwrap().gear = gear.to_vec();
        for g in gear {
            encounter.play_gear(g, None).unwrap();
        }
        let mut playback = watching(&table);
        attack(&mut table, 0, 5);
        for (now, wounds) in [(0.0, Some(max - 2)), (LANDED, Some(max)), (OVER, None)] {
            let moment = at(&mut playback, &table, now);
            let shown = &moment.play().deal.encounter;
            for id in [DRONE, stacked[0], stacked[1]] {
                let unit = shown.unit(id);
                assert_eq!(unit.and_then(Unit::enemy_wounds), wounds, "{id} at {now}");
            }
        }
    }

    #[test]
    fn a_restored_unit_is_back_in_its_place_and_the_log_tells_of_the_kill_once_it_lands() {
        let mut table = table_with_drone_at(1, 1);
        let mut playback = watching(&table);
        attack(&mut table, 0, 9);
        let real = &table.deal().unwrap().encounter;
        let rolling = at(&mut playback, &table, 0.0);
        let ids: Vec<UnitId> = (rolling.play().deal.encounter.units.iter())
            .map(|u| u.id)
            .collect();
        assert_eq!(ids, [1, DRONE]);
        let landed = at(&mut playback, &table, LANDED);
        let shown = &landed.play().deal.encounter;
        assert_eq!(shown.log, real.log);
        assert_eq!(shown.threat, real.threat);
    }

    #[test]
    fn each_strike_shows_once_its_own_dice_have_landed() {
        let mut table = table_with_drone_at(3, 1);
        let mut playback = watching(&table);
        attack(&mut table, 0, 5);
        let after_first = table.deal().unwrap().encounter.log.len();
        attack(&mut table, 1, 5);
        let second = play_seconds(&table.deal().unwrap().encounter.strikes[0]) as f64;
        for (now, wounds) in [
            (0.0, 0),
            (LANDED, 1),
            (second + 0.5, 1),
            (second + LANDED, 2),
            (second + OVER, 2),
        ] {
            let moment = at(&mut playback, &table, now);
            assert_eq!(drone_wounds(&moment), Some(wounds), "at {now}");
            if wounds == 1 {
                assert_eq!(log_len(&moment), after_first, "at {now}");
            }
        }
    }

    #[test]
    fn who_may_act_comes_from_the_same_moment_as_the_phase() {
        let mut table = table_with_drone_at(1, ALICES);
        let mut playback = watching(&table);
        attack(&mut table, 0, 9);
        assert_eq!(table.control_for("Kyle"), Control::You, "it is over");
        for (now, alice, kyle) in [
            (0.0, Control::You, Control::Waiting("Alice")),
            (LANDED, Control::You, Control::Waiting("Alice")),
            (OVER, Control::Waiting("Kyle"), Control::You),
        ] {
            for (me, control) in [("Alice", alice), ("Kyle", kyle)] {
                let moment = playback.moment(play(&table, me), now, BoardInput::default());
                assert_eq!(moment.play().control, control, "{me} at {now}");
            }
        }
    }

    #[test]
    fn a_click_during_a_close_up_only_skips_it() {
        let mut table = table_with_drone_at(3, 1);
        let mut playback = watching(&table);
        attack(&mut table, 0, 5);
        assert!(
            at(&mut playback, &table, 0.0)
                .close_up(Rect::default())
                .is_some()
        );
        let clicked = playback.moment(play(&table, "Kyle"), 0.5, CLICK);
        assert!(clicked.took_click);
        assert!(clicked.close_up(Rect::default()).is_none(), "at once");
        assert!(clicked.roll.is_some(), "the dice still roll");
        let again = playback.moment(play(&table, "Kyle"), 0.6, CLICK);
        assert!(!again.took_click, "the next click reaches the board");
    }

    #[test]
    fn a_skipped_kill_is_over_the_frame_it_is_skipped_once_its_dice_have_landed() {
        for input in [CLICK, CAMERA] {
            let mut table = table_with_drone_at(1, 1);
            let mut playback = watching(&table);
            attack(&mut table, 0, 9);
            assert_eq!(drone_wounds(&at(&mut playback, &table, 0.0)), Some(0));
            let moment = playback.moment(play(&table, "Kyle"), LANDED, input);
            assert_eq!(moment.took_click, input.clicked);
            assert_eq!(drone_wounds(&moment), None);
            assert!(moment.hidden_units().is_empty());
        }
    }

    #[test]
    fn a_click_with_no_close_up_reaches_the_board() {
        let table = table_with_drone_at(3, 1);
        let mut playback = watching(&table);
        assert!(!playback.moment(play(&table, "Kyle"), 1.0, CLICK).took_click);
    }

    #[test]
    fn strikes_from_before_a_deal_was_first_seen_never_play() {
        let mut table = table_with_drone_at(3, 1);
        attack(&mut table, 0, 5);
        let mut playback = StrikePlayback::default();
        let joined = at(&mut playback, &table, 0.0);
        assert!(joined.roll.is_none());
        assert_eq!(drone_wounds(&joined), Some(1));
        attack(&mut table, 1, 5);
        assert!(at(&mut playback, &table, 1.0).roll.is_some());
    }

    #[test]
    fn a_new_deal_drops_the_strikes_still_playing() {
        let mut table = table_with_drone_at(3, 1);
        let mut playback = watching(&table);
        attack(&mut table, 0, 5);
        assert!(at(&mut playback, &table, 0.0).roll.is_some());
        deal(&mut table, 3, 1);
        assert!(at(&mut playback, &table, 0.5).roll.is_none());
        attack(&mut table, 0, 5);
        let moment = at(&mut playback, &table, 0.6);
        assert_eq!(moment.roll.as_ref().map(|roll| roll.seconds), Some(0.0));
    }
}
