//! The `HEX_CRAWLER_*` environment variables that screenshots and smoke tests set: reads each one,
//! and makes the encounters, attacks and camera poses they ask for. main.rs acts on them. A game
//! started without them never changes because of this file.

use crate::attack::{self, ActionDie, Outcome};
use crate::encounter::{
    Before, Encounter, Kind, Phase, Role, Side, Strike, StrikeResult, Throw, Unit, Wound, stats,
};
use crate::gear::{Gear, WARES};
use crate::hud::StatsPage;
use crate::menu::PartyPick;
use crate::roster::ROSTER;
use crate::session::{MacroRng, Session};
use crate::stats::{self, Ending, Event, Who};
use crate::table::Step;
use crate::view::{self, Framing, OrbitCamera};
use crate::{ability, board, drone, hex, negavolt, rng, roster, ur_ghul};
use macroquad::prelude::*;
use std::path::PathBuf;

/// The variables that look at a solo encounter, so setting one skips the menu.
const SOLO: [&str; 14] = [
    "HEX_CRAWLER_ATTACK",
    "HEX_CRAWLER_CARD",
    "HEX_CRAWLER_DIE",
    "HEX_CRAWLER_END",
    "HEX_CRAWLER_GEAR",
    "HEX_CRAWLER_HOVER",
    "HEX_CRAWLER_LOG_OPEN",
    "HEX_CRAWLER_LOG_SCROLL",
    "HEX_CRAWLER_PICKCHECK",
    "HEX_CRAWLER_PROBE",
    "HEX_CRAWLER_ROUND",
    "HEX_CRAWLER_SHOT",
    "HEX_CRAWLER_STACK",
    "HEX_CRAWLER_STRIKE",
];

pub fn skips_menu() -> bool {
    SOLO.iter().any(|name| std::env::var_os(name).is_some())
        || first_screen() == Some(FirstScreen::Precipice)
}

fn is_set(name: &str) -> bool {
    std::env::var(name).is_ok()
}

/// The variable's value. Quits with how to write it when it is set to something else.
fn read<T>(name: &str, format: &str, parse: impl Fn(&str) -> Option<T>) -> Option<T> {
    let value = std::env::var(name).ok()?;
    Some(parse(&value).unwrap_or_else(|| panic!("{name}={format}")))
}

fn number<T: std::str::FromStr>(s: &str) -> Option<T> {
    s.trim().parse().ok()
}

/// What to show and do at the table.
pub struct TableHooks {
    /// `HEX_CRAWLER_PICKCHECK`: print what a click on each unit's card hits, then quit.
    pub pick_check: bool,
    /// `HEX_CRAWLER_SHOT=<path.png>`: save the screen there after `SHOT_FRAME` frames, then quit.
    pub shot: Option<String>,
    /// `HEX_CRAWLER_HOVER=<n>`: the n-th initiative card shown, from 0, counts as hovered.
    pub hovered_initiative_card: Option<usize>,
    /// `HEX_CRAWLER_CARD_HOVER=<n>`: ability card n, from 0, counts as hovered.
    pub hovered_ability_card: Option<usize>,
    /// `HEX_CRAWLER_DIE=<n>`: select own die n, from 0, on the first play frame.
    pub die: Option<usize>,
    /// `HEX_CRAWLER_CARD=<n>[,target]`: choose ability card n, from 0, card first on the first
    /// play frame, and with `target` its first target too, so the pay banner opens.
    pub card: Option<(usize, bool)>,
    /// `HEX_CRAWLER_LOG_SCROLL=<n>`: scroll the log up n rows once it has been drawn.
    pub log_scroll: Option<i32>,
    /// `HEX_CRAWLER_LOG_OPEN`: start with the log drawer open.
    pub log_open: bool,
    /// `HEX_CRAWLER_STATS=total|<round>`: open a finished encounter's stats at that page on the
    /// first play frame.
    pub stats_page: Option<StatsPage>,
    /// `HEX_CRAWLER_STRIKE`: a made-up strike, and how many seconds into it the roll banner stops.
    pub strike: Option<(Strike, f64)>,
    /// `HEX_CRAWLER_ROUND=<n>`: show the banner that announces round n, at full strength.
    pub round: Option<u32>,
    /// `HEX_CRAWLER_ATTACK`: a real strike on the first play frame, with the clock stopped partway.
    pub attack: Option<AttackHook>,
}

impl TableHooks {
    pub fn read() -> Self {
        Self {
            pick_check: is_set("HEX_CRAWLER_PICKCHECK"),
            shot: shot_path(),
            hovered_initiative_card: read("HEX_CRAWLER_HOVER", "<n>", number),
            hovered_ability_card: read("HEX_CRAWLER_CARD_HOVER", "<n>", number),
            die: read("HEX_CRAWLER_DIE", "<n>", number),
            card: read("HEX_CRAWLER_CARD", "<n>[,target]", parse_card_hook),
            log_scroll: read("HEX_CRAWLER_LOG_SCROLL", "<n>", number),
            log_open: is_set("HEX_CRAWLER_LOG_OPEN"),
            stats_page: read(
                "HEX_CRAWLER_STATS",
                "total|<round from 1>",
                parse_stats_page,
            ),
            strike: sample_strike(),
            round: read("HEX_CRAWLER_ROUND", "<n>", number),
            attack: read(
                "HEX_CRAWLER_ATTACK",
                "<seconds>[,<face>[:<face>...][,enemy]]",
                parse_attack_hook,
            ),
        }
    }
}

/// `HEX_CRAWLER_SHOT=<path.png>`, which saves whichever screen is open.
pub fn shot_path() -> Option<String> {
    std::env::var("HEX_CRAWLER_SHOT").ok()
}

/// `HEX_CRAWLER_SIZE=<w>x<h>` opens the window at that size.
pub fn window_size() -> Option<(i32, i32)> {
    read("HEX_CRAWLER_SIZE", "<w>x<h>", parse_size)
}

/// `HEX_CRAWLER_TOUCH=1` starts as if a finger had been used, so a phone-sized window shows the
/// phone HUD.
pub fn starts_touched() -> bool {
    is_set("HEX_CRAWLER_TOUCH")
}

/// `HEX_CRAWLER_SEED=<u64>` fixes the board and dice.
pub fn seed() -> Option<u64> {
    read("HEX_CRAWLER_SEED", "<u64>", parse_seed)
}

/// `HEX_CRAWLER_STATS_DIR=<dir>` is where finished encounters' stats are saved.
pub fn stats_dir() -> Option<PathBuf> {
    std::env::var_os("HEX_CRAWLER_STATS_DIR").map(PathBuf::from)
}

/// `HEX_CRAWLER_PROBE=<yaw>,<pitch>,<zoom>` pins the camera to that pose.
pub fn probe() -> Option<OrbitCamera> {
    read("HEX_CRAWLER_PROBE", "yaw,pitch,zoom", parse_probe)
}

/// The screen `HEX_CRAWLER_SCREEN` opens instead of a solo encounter.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FirstScreen {
    Menu,
    Join,
    Select,
    Lobby,
    Precipice,
}

pub fn first_screen() -> Option<FirstScreen> {
    read(
        "HEX_CRAWLER_SCREEN",
        "menu|join|select|lobby|precipice",
        |s| {
            Some(match s {
                "menu" => FirstScreen::Menu,
                "join" => FirstScreen::Join,
                "select" => FirstScreen::Select,
                "lobby" => FirstScreen::Lobby,
                "precipice" => FirstScreen::Precipice,
                _ => return None,
            })
        },
    )
}

/// `HEX_CRAWLER_STACK` puts the second explorer on the first one's hex.
/// `HEX_CRAWLER_GEAR` gives every explorer everything the market sells.
/// `HEX_CRAWLER_END=victory|defeat` starts the encounter already over, to see the banner.
pub fn set_up_encounter(encounter: &mut Encounter) {
    if is_set("HEX_CRAWLER_GEAR") {
        let packs = encounter.packs.values_mut();
        packs.for_each(|pack| pack.gear = WARES.to_vec());
    }
    if is_set("HEX_CRAWLER_STACK") {
        stack_first_two(encounter);
    }
    let ending = read("HEX_CRAWLER_END", "victory|defeat", |s| match s {
        "victory" => Some(Ending::Victory),
        "defeat" => Some(Ending::Defeat),
        _ => None,
    });
    if let Some(ending) = ending {
        play_sample_rounds(encounter, ending);
    }
}

fn parse_size(s: &str) -> Option<(i32, i32)> {
    let (w, h) = s.trim().split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

fn parse_stats_page(s: &str) -> Option<StatsPage> {
    match s.trim() {
        "total" => Some(StatsPage::Total),
        n => n
            .parse::<usize>()
            .ok()?
            .checked_sub(1)
            .map(StatsPage::Round),
    }
}

/// `HEX_CRAWLER_PROBE="yaw,pitch,zoom"` (degrees, degrees, magnification) pins the camera so a
/// screenshot shows a known pose; synthetic input cannot reach the window to orbit it.
fn parse_probe(s: &str) -> Option<OrbitCamera> {
    let v: Vec<f32> = s
        .split(',')
        .map(|p| p.trim().parse().ok())
        .collect::<Option<_>>()?;
    let [yaw, pitch, zoom] = v[..] else {
        return None;
    };
    Some(OrbitCamera::posed(
        yaw.to_radians(),
        pitch.to_radians(),
        zoom,
    ))
}

fn parse_seed(s: &str) -> Option<u64> {
    s.trim().parse().ok()
}

/// `<n>` or `<n>,target`, as `HEX_CRAWLER_CARD` takes.
fn parse_card_hook(s: &str) -> Option<(usize, bool)> {
    let (n, target) = match s.trim().split_once(',') {
        Some((n, "target")) => (n, true),
        Some(_) => return None,
        None => (s.trim(), false),
    };
    Some((n.parse().ok()?, target))
}

/// The party `HEX_CRAWLER_SCREEN=select` shows: two explorers picked and the second shown, so the seats, the
/// numbers and the detail all show.
pub fn sample_pick() -> PartyPick {
    let mut pick = PartyPick::default();
    for c in &ROSTER.characters()[..2] {
        pick.toggle(c);
    }
    pick
}

fn stack_first_two(encounter: &mut Encounter) {
    let explorers: Vec<usize> = (0..encounter.units.len())
        .filter(|&i| view::is_explorer(encounter, encounter.units[i].id))
        .collect();
    encounter.units[explorers[1]].pos = encounter.units[explorers[0]].pos;
}

/// Three rounds of made-up attacks, wounds and a heal by the units on the
/// board, recorded as events, then the end, so the stats card has counts to show.
fn play_sample_rounds(encounter: &mut Encounter, outcome: Ending) {
    let side = |side| -> Vec<(Who, &'static str)> {
        (encounter.units.iter())
            .filter(|u| stats(u.kind).side() == side)
            .map(|u| {
                let first = stats(u.kind).loadout().map(|l| l.abilities()[0].name);
                (encounter.who(u.id), first.unwrap_or(""))
            })
            .collect()
    };
    let (explorers, enemies) = (side(Side::Explorers), side(Side::Enemies));
    let mut events = Vec::new();
    for round in 1..=3 {
        if round > 1 {
            events.push(Event::RoundStarted {
                number: round,
                destiny: vec![2, 5, 6][..round as usize].to_vec(),
            });
        }
        for (i, (explorer, ability)) in explorers.iter().enumerate() {
            events.push(Event::Activated {
                unit: explorer.clone(),
                dice: vec![4; 4],
            });
            for k in 0..2 {
                let n = 2 * i + k + round as usize;
                events.push(Event::AbilityUsed {
                    unit: explorer.clone(),
                    ability: ability.to_string(),
                    die: Some(4),
                    destiny: n.is_multiple_of(5),
                });
                sample_attack(&mut events, explorer, &enemies[n % enemies.len()].0, n);
            }
        }
        for (j, (enemy, _)) in enemies.iter().enumerate() {
            events.push(Event::Activated {
                unit: enemy.clone(),
                dice: Vec::new(),
            });
            let n = j + round as usize;
            sample_attack(&mut events, enemy, &explorers[n % explorers.len()].0, n);
        }
        if round == 2 {
            let (healer, hurt) = (&explorers[0].0, &explorers[explorers.len() - 1].0);
            events.push(Event::Healed {
                unit: hurt.clone(),
                by: healer.clone(),
                wounds: 1,
            });
            events.push(Event::ThreatRaised { level: 1 });
        }
    }
    let (fallen, winners) = match outcome {
        Ending::Victory => (&enemies, &explorers),
        Ending::Defeat => (&explorers, &enemies),
    };
    for (k, (unit, _)) in fallen.iter().enumerate() {
        events.push(Event::Destroyed {
            unit: unit.clone(),
            by: winners[k % winners.len()].0.clone(),
        });
    }
    encounter.events.extend(events);
    if outcome == Ending::Victory {
        encounter.find_archeotech(&mut MacroRng);
    }
    encounter.end(outcome);
}

/// For `HEX_CRAWLER_SCREEN=precipice`: the solo party wins its encounter, with the first
/// explorer wounded and the second removed by grievous wounds, and goes to Precipice with
/// archeotech to spend.
pub fn come_home(session: &mut Session) {
    let Some(encounter) = session.solo_encounter_mut() else {
        return;
    };
    let (wounded, hurt) = (encounter.explorers()[0], encounter.explorers()[1]);
    let enemy = |u: &&Unit| stats(u.kind).side() == Side::Enemies;
    let by = encounter.units.iter().find(enemy).expect("an enemy").id;
    for wound in [Wound::Normal, Wound::Normal, Wound::Grievous] {
        encounter.wound(wounded, wound, by);
    }
    while encounter.unit(hurt).is_some() {
        encounter.wound(hurt, Wound::Grievous, by);
    }
    encounter.find_archeotech(&mut MacroRng);
    encounter.end(Ending::Victory);
    for (pack, archeotech) in encounter.packs.values_mut().zip([12, 4, 2, 3]) {
        pack.archeotech = archeotech;
    }
    session.take(Step::Return);
    session.buy(1, Gear::ShurikenDiscs);
}

/// One made-up attack for `play_sample_rounds`: the n-th of a fixed run of hits, misses and
/// crits, with the wound it gives.
fn sample_attack(events: &mut Vec<Event>, by: &Who, at: &Who, n: usize) {
    let rolls = [
        Outcome::Hit,
        Outcome::Miss,
        Outcome::Crit,
        Outcome::Hit,
        Outcome::Miss,
    ];
    let outcome = rolls[n % rolls.len()];
    events.push(Event::Attacked {
        attacker: by.clone(),
        victim: at.clone(),
        outcome,
        rerolled: false,
        distance: 2,
    });
    if outcome != Outcome::Miss {
        events.push(Event::Wounded {
            unit: at.clone(),
            by: by.clone(),
            wounds: 1,
            grievous: outcome == Outcome::Crit,
        });
    }
}

/// The camera a new deal starts with: the probe pose, aimed at the explorers when
/// `HEX_CRAWLER_FOCUS` is set. `None` frames the board on the first frame, when the live size
/// is known.
pub fn probe_camera(probe: Option<OrbitCamera>, encounter: &Encounter) -> Option<OrbitCamera> {
    let mut cam = probe?;
    if std::env::var("HEX_CRAWLER_FOCUS").is_ok() {
        let at = view::placements(encounter)
            .iter()
            .filter(|p| view::is_explorer(encounter, p.id))
            .map(|p| p.base)
            .fold((Vec3::ZERO, 0.0), |(sum, n), b| (sum + b, n + 1.0));
        cam.focus(&Framing::of(&encounter.board), at.0 / at.1);
    }
    Some(cam)
}

/// Smoke test for release builds: print what a click on each unit's card hits, then quit.
pub fn pick_check(encounter: &Encounter, view: &view::View) -> ! {
    for p in view::placements(encounter) {
        let at = p.base + vec3(0.0, 0.6 * view::card_height(p.radius), 0.0);
        let hit = view.project(at).and_then(|px| view.pick(px, encounter));
        eprintln!("pickcheck unit {} -> {:?}", p.id, hit);
    }
    std::process::exit(0);
}

/// Play frames drawn before `HEX_CRAWLER_SHOT` saves one, so the capture is not the start-up
/// frame.
pub const SHOT_FRAME: u32 = 10;

/// `HEX_CRAWLER_SHOT=<path.png>`: save the screen as drawn so far, HUD included, then quit.
pub fn save_shot(path: &str) -> ! {
    let mut screen = get_screen_data();
    // Drawing see-through shapes lowers the screen's own alpha, which the window ignores but an
    // image viewer would not.
    for pixel in screen.get_image_data_mut() {
        pixel[3] = 255;
    }
    screen.export_png(path);
    std::process::exit(0);
}

/// `HEX_CRAWLER_STRIKE=<seconds>[,hit|best|save|reroll|defence]`: a made-up strike shown in the roll
/// banner with its clock stopped `seconds` in, for screenshots. It changes nothing in the encounter.
fn sample_strike() -> Option<(Strike, f64)> {
    let hook = std::env::var("HEX_CRAWLER_STRIKE").ok()?;
    let usage = "HEX_CRAWLER_STRIKE=<seconds>[,hit|best|save|reroll|defence]";
    let (seconds, kind) = hook.split_once(',').unwrap_or((&hook, "hit"));
    let seconds: f64 = seconds.trim().parse().expect(usage);
    let attack = |die: ActionDie, face, set_aside, reroll| Throw::Attack {
        face,
        set_aside,
        outcome: die.outcome(face),
        reroll,
    };
    let at = hex::Hex::new(0, 0);
    let strike = |attacker, victim: &str, die, throws| Strike {
        attacker: Unit::new(1, attacker, at),
        victim: victim.to_string(),
        die,
        throws,
        weapon: attack::WeaponKind::Gun,
        result: StrikeResult::Missed,
        before: Before {
            victim: Unit::new(0, Kind::Enemy(&drone::CARD), at),
            others: Vec::new(),
            log: 0,
            phase: Phase::Over(stats::Finished::new(Ending::Defeat, &[])),
            threat: drone::Threat::default(),
        },
    };
    let (d6, d8, d12) = (ActionDie::D6, ActionDie::D8, ActionDie::D12);
    let sample = match kind.trim() {
        "hit" => strike(
            Kind::Character(&roster::JANUS_DRAIK),
            "Spindle Drone 2",
            d6,
            vec![attack(d6, 5, None, false)],
        ),
        "best" => strike(
            Kind::Character(&roster::TADDEUS_THE_PURIFIER),
            "Ur-Ghul 3",
            d8,
            vec![attack(d8, 7, Some(3), false)],
        ),
        "save" => strike(
            Kind::Character(&roster::JANUS_DRAIK),
            "Negavolt Cultist 4",
            d12,
            vec![
                attack(d12, 10, None, false),
                Throw::Save {
                    face: 17,
                    bonus: 4,
                    min_total: 20,
                    negated: true,
                },
            ],
        ),
        "defence" => strike(
            Kind::Enemy(&ur_ghul::CARD),
            "Espern Locarno",
            d8,
            vec![
                attack(d8, 8, None, false),
                Throw::Defence {
                    die: d8,
                    face: 6,
                    set_aside: None,
                    attack: attack::Outcome::Crit,
                    left: attack::Outcome::Hit,
                },
            ],
        ),
        "reroll" => strike(
            Kind::Enemy(&negavolt::CARD),
            "Espern Locarno",
            d8,
            vec![attack(d8, 2, None, false), attack(d8, 8, None, true)],
        ),
        _ => panic!("{usage}"),
    };
    Some((sample, seconds))
}

/// What `HEX_CRAWLER_ATTACK` asks for.
#[derive(Clone, Debug, PartialEq)]
pub struct AttackHook {
    /// How far into the strike the clock stops.
    pub seconds: f64,
    /// What each die shows, in the order they are rolled. The last one repeats.
    faces: Vec<u8>,
    /// Whether the enemy strikes the explorer and not the other way round.
    by_enemy: bool,
}

/// `<seconds>[,<faces>[,enemy]]`, faces split by `:`, as `HEX_CRAWLER_ATTACK` takes.
fn parse_attack_hook(s: &str) -> Option<AttackHook> {
    let mut parts = s.split(',').map(str::trim);
    let seconds = parts.next()?.parse().ok()?;
    let faces = (parts.next().unwrap_or("6").split(':'))
        .map(|face| face.trim().parse().ok())
        .collect::<Option<_>>()?;
    let by_enemy = match parts.next() {
        None => false,
        Some("enemy") => true,
        Some(_) => return None,
    };
    parts.next().is_none().then_some(AttackHook {
        seconds,
        faces,
        by_enemy,
    })
}

/// Rolls these faces in order, then the last one for ever.
struct Faces(std::collections::VecDeque<u8>);

impl rng::Rng for Faces {
    fn below(&mut self, n: u32) -> u32 {
        let face = match self.0.len() {
            0 | 1 => self.0.front().copied(),
            _ => self.0.pop_front(),
        };
        (face.unwrap_or(1) as u32).clamp(1, n) - 1
    }
}

/// `HEX_CRAWLER_ATTACK`, for screenshots of a strike: the active explorer, else the first one,
/// strikes the closest enemy with its first attack, or with `enemy` that enemy strikes it. The
/// attack is made in reach or not, but a melee attacker is first put next to its victim, so with
/// `enemy` an explorer with no free hex beside them is passed over.
pub fn strike_for_hook(encounter: &mut Encounter, hook: &AttackHook) {
    let is_explorer = |u: &&Unit| view::is_explorer(encounter, u.id);
    let room_beside = |hex: hex::Hex| {
        (hex.neighbors().into_iter())
            .filter(|&h| encounter.board.terrain(h) == Some(board::Terrain::Open))
            .find(|&h| encounter.units.iter().all(|u| u.pos != h))
    };
    let active = encounter.active_unit().and_then(|id| encounter.unit(id));
    let explorer = (active.into_iter().chain(&encounter.units))
        .filter(is_explorer)
        .find(|u| !hook.by_enemy || room_beside(u.pos).is_some())
        .expect("an explorer to strike or be struck");
    let enemy = (encounter.units.iter())
        .filter(|u| !is_explorer(u))
        .min_by_key(|u| (u.pos.distance(explorer.pos), u.id))
        .expect("an enemy");
    let (by, at) = match hook.by_enemy {
        true => (enemy, explorer),
        false => (explorer, enemy),
    };
    let attack = match stats(by.kind).role {
        Role::Enemy(card) => card.weapon.attack(encounter.threat),
        Role::Explorer { loadout, .. } => (loadout.abilities().iter())
            .find_map(|a| match a.effect {
                ability::Effect::Attack(attack) => Some(attack),
                _ => None,
            })
            .expect("an explorer with an attack"),
    };
    let (attacker, victim, victim_hex) = (by.id, at.id, at.pos);
    let mut from = by.pos;
    if attack.table.max_distance() == attack::Reach::Hexes(1) && from.distance(victim_hex) != 1 {
        from = room_beside(victim_hex).expect("room next to the victim");
    }
    let moved = encounter.units.iter_mut().find(|u| u.id == attacker);
    moved.expect("the attacker").pos = from;
    let dice = (0..=from.distance(victim_hex))
        .rev()
        .find_map(|d| attack.table.dice_at(d))
        .expect("dice at some distance");
    let mut faces = Faces(hook.faces.iter().copied().collect());
    encounter.strike(attacker, victim, attack, dice, false, &mut faces);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_parses_degrees_and_rejects_malformed_input() {
        let cam = parse_probe("120, 25, 3").unwrap();
        assert_eq!(
            cam,
            OrbitCamera::posed(120f32.to_radians(), 25f32.to_radians(), 3.0)
        );
        assert_ne!(cam, OrbitCamera::posed(120.0, 25.0, 3.0));
        for bad in ["", "1,2", "1,2,3,4", "a,b,c"] {
            assert_eq!(parse_probe(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn stats_page_parses_total_or_a_round_from_1() {
        assert_eq!(parse_stats_page("total"), Some(StatsPage::Total));
        assert_eq!(parse_stats_page(" 2 "), Some(StatsPage::Round(1)));
        for bad in ["", "0", "-1", "all"] {
            assert_eq!(parse_stats_page(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn card_hook_parses_a_slot_and_an_optional_target() {
        assert_eq!(parse_card_hook("0"), Some((0, false)));
        assert_eq!(parse_card_hook(" 2,target"), Some((2, true)));
        for bad in ["", "x", "1,hex", "1,"] {
            assert_eq!(parse_card_hook(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn attack_hook_parses_seconds_then_faces_then_the_enemy_striking() {
        let hook = |seconds, faces: &[u8], by_enemy| {
            Some(AttackHook {
                seconds,
                faces: faces.to_vec(),
                by_enemy,
            })
        };
        assert_eq!(parse_attack_hook("1.5"), hook(1.5, &[6], false));
        assert_eq!(parse_attack_hook("0.6,2"), hook(0.6, &[2], false));
        assert_eq!(
            parse_attack_hook(" 2, 5:1 ,enemy"),
            hook(2.0, &[5, 1], true)
        );
        for bad in ["", "x", "1,", "1,6:", "1,6,foe", "1,6,enemy,1", "1,enemy"] {
            assert_eq!(parse_attack_hook(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn size_parses_width_x_height() {
        assert_eq!(parse_size(" 800x600 "), Some((800, 600)));
        for bad in ["", "800", "800x", "ax600", "800*600"] {
            assert_eq!(parse_size(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn seed_parses_a_u64_and_rejects_anything_else() {
        assert_eq!(parse_seed(" 42 "), Some(42));
        assert_eq!(parse_seed("18446744073709551615"), Some(u64::MAX));
        for bad in ["", "-1", "4.2", "0x10", "18446744073709551616"] {
            assert_eq!(parse_seed(bad), None, "{bad:?}");
        }
    }
}
