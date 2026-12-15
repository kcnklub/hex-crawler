//! The menu before a table: the title screen, then, when the player chooses their party, the
//! character select screen. Also the lobby's layout. Pure, like hud.rs: render.rs draws from
//! these rects and main.rs feeds keys and clicks in, so drawing and clicking agree.

use macroquad::math::{Rect, Vec2, vec2};

use crate::hud::scale;
use crate::rng::Rng;
use crate::roster::{Character, PARTY_SIZE, Party, ROSTER};

pub const MAX_NAME_LEN: usize = 16;
pub const MAX_ADDRESS_LEN: usize = 64;

/// What the menu hands main.rs, which turns it into a `Session`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    Alone(String, Party),
    Host(String, Party),
    /// The name, then the address as typed.
    Join(String, String),
}

/// The title screen's party toggle: deal a random party, or pick one on the select screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PartyMode {
    #[default]
    Random,
    Choose,
}

/// The table the select screen opens once the party is picked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickFor {
    Alone,
    Host,
}

/// Which menu screen shows.
pub enum MenuScreen {
    Title,
    Select { pick: PartyPick, pick_for: PickFor },
}

/// The explorers picked so far on the select screen: distinct, at most `PARTY_SIZE`, in pick
/// order, and the one whose details show when no tile is hovered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartyPick {
    picked: Vec<&'static Character>,
    shown: &'static Character,
}

impl Default for PartyPick {
    fn default() -> PartyPick {
        PartyPick {
            picked: Vec::new(),
            shown: &ROSTER.characters()[0],
        }
    }
}

impl PartyPick {
    pub fn picked(&self) -> &[&'static Character] {
        &self.picked
    }

    /// The explorer to show in detail: the hovered one, else the last one clicked.
    pub fn detail(&self, hovered: Option<&'static Character>) -> &'static Character {
        hovered.unwrap_or(self.shown)
    }

    /// Picks `c`, or drops it when already picked. A full party picks nobody more. Either way
    /// `c` is the one shown.
    pub fn toggle(&mut self, c: &'static Character) {
        self.shown = c;
        if let Some(i) = self.picked.iter().position(|p| *p == c) {
            self.picked.remove(i);
        } else if self.picked.len() < PARTY_SIZE {
            self.picked.push(c);
        }
    }

    /// Fills the empty seats with random explorers not picked yet.
    pub fn fill_random(&mut self, rng: &mut impl Rng) {
        let mut rest: Vec<&'static Character> = (ROSTER.characters().iter())
            .filter(|c| !self.picked.contains(c))
            .collect();
        rng.shuffle(&mut rest);
        let empty = PARTY_SIZE - self.picked.len();
        self.picked.extend(rest.into_iter().take(empty));
    }

    pub fn clear(&mut self) {
        self.picked.clear();
    }

    /// The party, once every seat is picked.
    pub fn party(&self) -> Option<Party> {
        let picked: [&'static Character; PARTY_SIZE] = self.picked.clone().try_into().ok()?;
        Some(Party::Picked(picked))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Name,
    Address,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuHit {
    Field(Field),
    Party(PartyMode),
    Alone,
    Host,
    Join,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectHit {
    /// The explorer at this index of `ROSTER`.
    Explorer(usize),
    RandomFill,
    Clear,
    Back,
    Begin,
}

/// Kept for the whole run, so the name and the last address survive a return to the menu.
pub struct Menu {
    name: String,
    address: String,
    focus: Field,
    /// Why we came back to the menu, or what is missing.
    notice: Option<String>,
    party_mode: PartyMode,
    screen: MenuScreen,
    /// The explorer the title screen shows off, picked anew each visit.
    teaser: &'static Character,
}

/// The name a fresh menu offers: the login name, else "Player".
pub fn default_name(login: Option<String>) -> String {
    login
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "Player".to_string())
}

impl Menu {
    /// Focus starts on the address, since a friend joining is the common case.
    pub fn new(name: &str) -> Menu {
        let mut menu = Menu {
            name: String::new(),
            address: String::new(),
            focus: Field::Name,
            notice: None,
            party_mode: PartyMode::default(),
            screen: MenuScreen::Title,
            teaser: &ROSTER.characters()[0],
        };
        menu.paste(name);
        menu.focus = Field::Address;
        menu
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    pub fn focus(&self) -> Field {
        self.focus
    }

    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    pub fn set_notice(&mut self, text: String) {
        self.notice = Some(text);
    }

    pub fn party_mode(&self) -> PartyMode {
        self.party_mode
    }

    pub fn screen(&self) -> &MenuScreen {
        &self.screen
    }

    pub fn teaser(&self) -> &'static Character {
        self.teaser
    }

    /// A new explorer for the title screen to show off.
    pub fn pick_teaser(&mut self, rng: &mut impl Rng) {
        self.teaser = rng.choose(ROSTER.characters()).unwrap_or(self.teaser);
    }

    /// Opens the select screen with `pick` already made, for the screenshot hooks.
    pub fn open_select(&mut self, pick: PartyPick, pick_for: PickFor) {
        self.screen = MenuScreen::Select { pick, pick_for };
    }

    /// Esc: the select screen goes back to the title screen.
    pub fn back(&mut self) {
        self.screen = MenuScreen::Title;
        self.notice = None;
    }

    /// A click on the select screen. Begin hands back the table to open once the party is
    /// full, and the menu returns to the title screen for next time.
    pub fn select_click(&mut self, hit: SelectHit, rng: &mut impl Rng) -> Option<Choice> {
        let MenuScreen::Select { pick, pick_for } = &mut self.screen else {
            return None;
        };
        match hit {
            SelectHit::Explorer(i) => pick.toggle(ROSTER.characters().get(i)?),
            SelectHit::RandomFill => pick.fill_random(rng),
            SelectHit::Clear => pick.clear(),
            SelectHit::Back => self.back(),
            SelectHit::Begin => {
                let Some(party) = pick.party() else {
                    let notice = format!("Pick {PARTY_SIZE} explorers first.");
                    self.notice = Some(notice);
                    return None;
                };
                let name = self.name.trim().to_string();
                let choice = match pick_for {
                    PickFor::Alone => Choice::Alone(name, party),
                    PickFor::Host => Choice::Host(name, party),
                };
                self.back();
                return Some(choice);
            }
        }
        self.notice = None;
        None
    }

    fn focused(&mut self) -> (&mut String, usize) {
        match self.focus {
            Field::Name => (&mut self.name, MAX_NAME_LEN),
            Field::Address => (&mut self.address, MAX_ADDRESS_LEN),
        }
    }

    pub fn type_char(&mut self, c: char) {
        if c.is_control() {
            return;
        }
        let (text, max_len) = self.focused();
        if text.chars().count() < max_len {
            text.push(c);
        }
    }

    pub fn backspace(&mut self) {
        self.focused().0.pop();
    }

    /// The first line of `text`, trimmed, typed into the focused box.
    pub fn paste(&mut self, text: &str) {
        for c in text.lines().next().unwrap_or("").trim().chars() {
            self.type_char(c);
        }
    }

    /// In the name box Enter moves on to the address; in the address box it joins.
    pub fn enter(&mut self) -> Option<Choice> {
        match self.focus {
            Field::Name => {
                self.focus = Field::Address;
                None
            }
            Field::Address => self.click(MenuHit::Join),
        }
    }

    /// A click on the title screen. Play alone and Host with a chosen party open the select
    /// screen instead of a table.
    pub fn click(&mut self, hit: MenuHit) -> Option<Choice> {
        match hit {
            MenuHit::Field(field) => {
                self.focus = field;
                return None;
            }
            MenuHit::Party(mode) => {
                self.party_mode = mode;
                return None;
            }
            _ => {}
        }
        let name = self.name.trim().to_string();
        if name.is_empty() {
            self.notice = Some("Type a name first.".to_string());
            self.focus = Field::Name;
            return None;
        }
        let address = self.address.trim().to_string();
        let pick_for = match hit {
            MenuHit::Alone => Some(PickFor::Alone),
            MenuHit::Host => Some(PickFor::Host),
            _ => None,
        };
        if let (Some(pick_for), PartyMode::Choose) = (pick_for, self.party_mode) {
            self.notice = None;
            self.open_select(PartyPick::default(), pick_for);
            return None;
        }
        let choice = match hit {
            MenuHit::Alone => Choice::Alone(name, Party::Random),
            MenuHit::Host => Choice::Host(name, Party::Random),
            MenuHit::Join if address.is_empty() => {
                self.notice = Some("Type the host's address, such as 192.168.1.20.".to_string());
                self.focus = Field::Address;
                return None;
            }
            MenuHit::Join => Choice::Join(name, address),
            MenuHit::Field(_) | MenuHit::Party(_) => return None,
        };
        self.notice = None;
        Some(choice)
    }
}

/// The 1280x800 design area, scaled and centred in `screen`, as a function from design
/// coordinates to rects.
fn design_area(screen: Vec2) -> (f32, impl Fn(f32, f32, f32, f32) -> Rect) {
    let s = scale(screen);
    let origin = (screen - vec2(1280.0, 800.0) * s) / 2.0;
    let rect = move |x: f32, y: f32, w: f32, h: f32| {
        Rect::new(origin.x + x * s, origin.y + y * s, w * s, h * s)
    };
    (s, rect)
}

/// The title screen: the game's name and a list of what to do on the left, the party toggle
/// and the name and address fields under it, and a portrait of an explorer on the right.
pub struct MenuLayout {
    pub scale: f32,
    /// Text baselines.
    pub title: Vec2,
    pub party_label: Vec2,
    pub name_label: Vec2,
    pub address_label: Vec2,
    pub notice: Vec2,
    pub help: Vec2,
    pub alone: Rect,
    pub host: Rect,
    pub join: Rect,
    /// The party toggle's two halves, side by side.
    pub random_party: Rect,
    pub choose_party: Rect,
    pub name_box: Rect,
    pub address_box: Rect,
    /// The teaser explorer's portrait; its name goes under it.
    pub teaser: Rect,
}

impl MenuLayout {
    pub fn new(screen: Vec2) -> MenuLayout {
        let (s, rect) = design_area(screen);
        let at = |x: f32, y: f32| rect(x, y, 0.0, 0.0).point();
        let left = 96.0;
        MenuLayout {
            scale: s,
            title: at(left, 188.0),
            alone: rect(left, 252.0, 320.0, 50.0),
            host: rect(left, 306.0, 320.0, 50.0),
            join: rect(left, 360.0, 320.0, 50.0),
            party_label: at(left, 452.0),
            random_party: rect(left, 464.0, 130.0, 34.0),
            choose_party: rect(left + 132.0, 464.0, 128.0, 34.0),
            name_label: at(left, 538.0),
            name_box: rect(left, 546.0, 320.0, 40.0),
            address_label: at(left, 614.0),
            address_box: rect(left, 622.0, 320.0, 40.0),
            notice: at(left, 700.0),
            help: at(left, 740.0),
            teaser: rect(1280.0 - 96.0 - 300.0, 150.0, 300.0, 300.0),
        }
    }

    pub fn hit(&self, mouse: Vec2) -> Option<MenuHit> {
        [
            (self.name_box, MenuHit::Field(Field::Name)),
            (self.address_box, MenuHit::Field(Field::Address)),
            (self.random_party, MenuHit::Party(PartyMode::Random)),
            (self.choose_party, MenuHit::Party(PartyMode::Choose)),
            (self.alone, MenuHit::Alone),
            (self.host, MenuHit::Host),
            (self.join, MenuHit::Join),
        ]
        .into_iter()
        .find(|(rect, _)| rect.contains(mouse))
        .map(|(_, hit)| hit)
    }
}

/// The character select screen: a 4 by 2 grid of portrait tiles, one per `ROSTER` explorer,
/// the party's seats and the buttons under it, and the shown explorer's sheet on the right.
pub struct SelectLayout {
    pub scale: f32,
    /// Text baselines.
    pub title: Vec2,
    pub hint: Vec2,
    pub party_label: Vec2,
    pub notice: Vec2,
    /// One per `ROSTER` explorer, in roster order.
    pub tiles: Vec<Rect>,
    /// The picked explorers in pick order.
    pub seats: [Rect; PARTY_SIZE],
    pub back: Rect,
    pub clear: Rect,
    pub random_fill: Rect,
    pub begin: Rect,
    /// The shown explorer's sheet, and on it the portrait and the ability rows.
    pub detail: Rect,
    pub portrait: Rect,
    pub abilities: Rect,
}

/// Select screen columns and gaps at scale 1.
const TILE: f32 = 150.0;
const GAP: f32 = 12.0;
const GRID_COLUMNS: usize = 4;

impl SelectLayout {
    pub fn new(screen: Vec2) -> SelectLayout {
        let (s, rect) = design_area(screen);
        let at = |x: f32, y: f32| rect(x, y, 0.0, 0.0).point();
        let left = 64.0;
        let column = |i: usize| left + i as f32 * (TILE + GAP);
        let detail = rect(
            column(GRID_COLUMNS) + 20.0,
            104.0,
            1216.0 - column(4) - 20.0,
            568.0,
        );
        let pad = 16.0 * s;
        let portrait = Rect::new(detail.x + pad, detail.y + pad, 112.0 * s, 112.0 * s);
        let abilities_y = portrait.bottom() + 30.0 * s;
        SelectLayout {
            scale: s,
            title: at(left, 66.0),
            hint: at(left, 90.0),
            tiles: (0..ROSTER.characters().len())
                .map(|i| {
                    let row = (i / GRID_COLUMNS) as f32;
                    rect(
                        column(i % GRID_COLUMNS),
                        104.0 + row * (180.0 + GAP),
                        TILE,
                        180.0,
                    )
                })
                .collect(),
            party_label: at(left, 516.0),
            seats: std::array::from_fn(|i| rect(column(i), 526.0, TILE, 64.0)),
            back: rect(column(0), 620.0, TILE, 52.0),
            clear: rect(column(1), 620.0, TILE, 52.0),
            random_fill: rect(column(2), 620.0, TILE, 52.0),
            begin: rect(column(3), 620.0, TILE, 52.0),
            notice: at(left, 708.0),
            detail,
            portrait,
            abilities: Rect::new(
                detail.x + pad,
                abilities_y,
                detail.w - 2.0 * pad,
                detail.bottom() - pad - abilities_y,
            ),
        }
    }

    pub fn hit(&self, mouse: Vec2) -> Option<SelectHit> {
        if let Some(i) = self.tiles.iter().position(|r| r.contains(mouse)) {
            return Some(SelectHit::Explorer(i));
        }
        [
            (self.back, SelectHit::Back),
            (self.clear, SelectHit::Clear),
            (self.random_fill, SelectHit::RandomFill),
            (self.begin, SelectHit::Begin),
        ]
        .into_iter()
        .find(|(rect, _)| rect.contains(mouse))
        .map(|(_, hit)| hit)
    }
}

/// The most players the lobby lays out rows for.
pub const MAX_LOBBY_ROWS: usize = 8;

/// The lobby, in the title screen's column: the table's name, the address friends join at,
/// a row per player, and the host's Start button.
pub struct LobbyLayout {
    pub scale: f32,
    /// Text baselines.
    pub title: Vec2,
    pub address_label: Vec2,
    pub players_label: Vec2,
    pub hint: Vec2,
    pub address_box: Rect,
    /// One per seat, in join order.
    pub rows: [Rect; MAX_LOBBY_ROWS],
    /// The host's Start button. Joiners see the waiting line in its place.
    pub start: Rect,
}

impl LobbyLayout {
    pub fn new(screen: Vec2) -> LobbyLayout {
        let (s, rect) = design_area(screen);
        let at = |x: f32, y: f32| rect(x, y, 0.0, 0.0).point();
        let left = 96.0;
        LobbyLayout {
            scale: s,
            title: at(left, 150.0),
            address_label: at(left, 196.0),
            address_box: rect(left, 204.0, 440.0, 40.0),
            players_label: at(left, 290.0),
            rows: std::array::from_fn(|i| rect(left, 300.0 + i as f32 * 38.0, 440.0, 34.0)),
            hint: at(left, 636.0),
            start: rect(left, 660.0, 320.0, 52.0),
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Args {
    pub name: Option<String>,
    pub start: Option<Start>,
}

/// A table to open straight from the command line, skipping the menu.
#[derive(Debug, PartialEq, Eq)]
pub enum Start {
    Host,
    Join(String),
}

pub const USAGE: &str = "usage: hex-crawler [host | join <address>] [--name <name>]";

pub fn parse_args(args: &[String]) -> Result<Args, String> {
    let mut parsed = Args::default();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "host" => parsed.start = Some(Start::Host),
            "join" => match args.next() {
                Some(address) => parsed.start = Some(Start::Join(address.clone())),
                None => return Err(USAGE.to_string()),
            },
            "--name" => match args.next() {
                Some(name) => parsed.name = Some(name.clone()),
                None => return Err(USAGE.to_string()),
            },
            _ => return Err(USAGE.to_string()),
        }
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::doubles::{Lcg, Zero};

    const SIZES: [(f32, f32); 6] = [
        (1280.0, 800.0),
        (1920.0, 1000.0),
        (1000.0, 700.0),
        (800.0, 600.0),
        (700.0, 500.0),
        (2560.0, 1440.0),
    ];

    fn typed(menu: &mut Menu, text: &str) {
        text.chars().for_each(|c| menu.type_char(c));
    }

    #[test]
    fn typing_goes_to_the_focused_box_and_clicking_a_box_moves_focus() {
        let mut menu = Menu::new("Kyle");
        assert_eq!(menu.focus(), Field::Address);
        typed(&mut menu, "10.0.0.5");
        assert_eq!(menu.address(), "10.0.0.5");
        menu.click(MenuHit::Field(Field::Name));
        typed(&mut menu, "!");
        assert_eq!((menu.name(), menu.address()), ("Kyle!", "10.0.0.5"));
    }

    #[test]
    fn boxes_stop_at_their_limit_and_ignore_control_keys() {
        let mut menu = Menu::new(&"n".repeat(40));
        assert_eq!(menu.name().len(), MAX_NAME_LEN);
        typed(&mut menu, &"9".repeat(100));
        assert_eq!(menu.address().len(), MAX_ADDRESS_LEN);
        menu.click(MenuHit::Field(Field::Name));
        typed(&mut menu, "\u{8}\r\t");
        assert_eq!(menu.name().len(), MAX_NAME_LEN);
    }

    #[test]
    fn backspace_removes_one_char_and_does_nothing_when_empty() {
        let mut menu = Menu::new("Kyle");
        typed(&mut menu, "1é");
        menu.backspace();
        assert_eq!(menu.address(), "1");
        menu.backspace();
        menu.backspace();
        assert_eq!(menu.address(), "");
        assert_eq!(menu.name(), "Kyle");
    }

    #[test]
    fn paste_takes_the_first_line_trimmed() {
        let mut menu = Menu::new("Kyle");
        menu.paste("  100.101.4.7:47474 \nsecond line");
        assert_eq!(menu.address(), "100.101.4.7:47474");
    }

    #[test]
    fn buttons_need_a_name_and_join_needs_an_address() {
        let mut menu = Menu::new("  ");
        assert_eq!(menu.click(MenuHit::Host), None);
        assert_eq!(menu.notice(), Some("Type a name first."));
        assert_eq!(menu.focus(), Field::Name);
        typed(&mut menu, "Alice");
        assert_eq!(menu.click(MenuHit::Join), None);
        assert!(menu.notice().unwrap().contains("address"));
        assert_eq!(menu.focus(), Field::Address);
        assert_eq!(menu.enter(), None);
        typed(&mut menu, " 10.0.0.5 ");
        assert_eq!(
            menu.enter(),
            Some(Choice::Join("Alice".into(), "10.0.0.5".into()))
        );
        assert_eq!(menu.notice(), None);
        assert_eq!(
            menu.click(MenuHit::Host),
            Some(Choice::Host("Alice".into(), Party::Random))
        );
        assert_eq!(
            menu.click(MenuHit::Alone),
            Some(Choice::Alone("Alice".into(), Party::Random))
        );
    }

    fn picking(menu: &Menu) -> &PartyPick {
        match menu.screen() {
            MenuScreen::Select { pick, .. } => pick,
            MenuScreen::Title => panic!("on the title screen"),
        }
    }

    fn names(pick: &PartyPick) -> Vec<&str> {
        pick.picked().iter().map(|c| c.name).collect()
    }

    #[test]
    fn choosing_the_party_opens_the_select_screen_and_begin_needs_four() {
        let mut menu = Menu::new("Kyle");
        menu.click(MenuHit::Party(PartyMode::Choose));
        assert_eq!(menu.click(MenuHit::Host), None);
        assert!(picking(&menu).picked().is_empty());
        for i in [4, 0, 6] {
            menu.select_click(SelectHit::Explorer(i), &mut Zero);
        }
        assert_eq!(menu.select_click(SelectHit::Begin, &mut Zero), None);
        assert!(menu.notice().unwrap().contains("Pick 4"));
        menu.select_click(SelectHit::Explorer(2), &mut Zero);
        let c = ROSTER.characters();
        let party = Party::Picked([&c[4], &c[0], &c[6], &c[2]]);
        assert_eq!(
            menu.select_click(SelectHit::Begin, &mut Zero),
            Some(Choice::Host("Kyle".into(), party)),
            "hosted with the picks in pick order"
        );
        assert!(matches!(menu.screen(), MenuScreen::Title));
        assert_eq!(menu.party_mode(), PartyMode::Choose, "kept for next time");
    }

    #[test]
    fn join_never_opens_the_select_screen() {
        let mut menu = Menu::new("Kyle");
        menu.click(MenuHit::Party(PartyMode::Choose));
        typed(&mut menu, "10.0.0.5");
        assert_eq!(
            menu.click(MenuHit::Join),
            Some(Choice::Join("Kyle".into(), "10.0.0.5".into()))
        );
    }

    #[test]
    fn back_returns_to_the_title_and_alone_reopens_an_empty_pick() {
        let mut menu = Menu::new("Kyle");
        menu.click(MenuHit::Party(PartyMode::Choose));
        menu.click(MenuHit::Alone);
        menu.select_click(SelectHit::Explorer(1), &mut Zero);
        menu.select_click(SelectHit::Back, &mut Zero);
        assert!(matches!(menu.screen(), MenuScreen::Title));
        menu.click(MenuHit::Alone);
        assert!(picking(&menu).picked().is_empty());
        menu.back();
        assert!(matches!(menu.screen(), MenuScreen::Title));
    }

    #[test]
    fn a_pick_toggles_stops_at_four_and_shows_the_last_clicked() {
        let c = ROSTER.characters();
        let mut pick = PartyPick::default();
        for i in [1, 2, 3, 2] {
            pick.toggle(&c[i]);
        }
        assert_eq!(names(&pick), [c[1].name, c[3].name], "a second click drops");
        assert_eq!(pick.detail(None), &c[2]);
        assert_eq!(pick.detail(Some(&c[5])), &c[5], "the hovered one wins");
        for i in [4, 5, 6] {
            pick.toggle(&c[i]);
        }
        assert_eq!(
            pick.picked().len(),
            PARTY_SIZE,
            "a full party picks no more"
        );
        assert!(!pick.picked().contains(&&c[6]));
        assert_eq!(pick.detail(None), &c[6], "but still shows it");
        pick.clear();
        assert!(pick.picked().is_empty() && pick.party().is_none());
    }

    #[test]
    fn random_fill_keeps_the_picks_and_fills_the_rest_with_others() {
        let c = ROSTER.characters();
        for seed in 0..20 {
            let mut pick = PartyPick::default();
            pick.toggle(&c[3]);
            pick.fill_random(&mut Lcg(seed));
            let picked = pick.picked();
            assert_eq!(picked.len(), PARTY_SIZE);
            assert_eq!(picked[0], &c[3]);
            let distinct: std::collections::HashSet<&str> = picked.iter().map(|c| c.name).collect();
            assert_eq!(distinct.len(), PARTY_SIZE, "seed {seed}");
            assert!(pick.party().is_some());
        }
    }

    #[test]
    fn enter_in_the_name_box_moves_to_the_address() {
        let mut menu = Menu::new("Kyle");
        menu.click(MenuHit::Field(Field::Name));
        assert_eq!(menu.enter(), None);
        assert_eq!(menu.focus(), Field::Address);
    }

    #[test]
    fn the_default_name_is_the_login_else_player() {
        assert_eq!(default_name(Some(" kyle ".into())), "kyle");
        assert_eq!(default_name(Some("  ".into())), "Player");
        assert_eq!(default_name(None), "Player");
    }

    #[test]
    fn menu_rects_are_on_screen_apart_and_hit_where_drawn() {
        for (w, h) in SIZES {
            let l = MenuLayout::new(vec2(w, h));
            let screen = Rect::new(0.0, 0.0, w, h);
            let rects = [
                l.name_box,
                l.random_party,
                l.choose_party,
                l.alone,
                l.host,
                l.address_box,
                l.join,
                l.teaser,
            ];
            for r in &rects {
                assert!(
                    screen.contains(r.point()) && screen.contains(vec2(r.right(), r.bottom())),
                    "{w}x{h} {r:?}"
                );
            }
            for (i, a) in rects.iter().enumerate() {
                for b in &rects[i + 1..] {
                    assert!(a.intersect(*b).is_none(), "{w}x{h}: {a:?} overlaps {b:?}");
                }
            }
            assert!(l.help.y < h && l.title.y > 0.0, "{w}x{h}");
            assert!(
                l.teaser.bottom() + 40.0 * l.scale < h,
                "{w}x{h} the teaser's name fits"
            );
            assert_eq!(l.hit(l.host.center()), Some(MenuHit::Host));
            assert_eq!(
                l.hit(l.address_box.center()),
                Some(MenuHit::Field(Field::Address))
            );
            assert_eq!(l.hit(vec2(1.0, 1.0)), None);
        }
    }

    #[test]
    fn select_rects_are_on_screen_apart_and_hit_where_drawn() {
        for (w, h) in SIZES {
            let l = SelectLayout::new(vec2(w, h));
            let screen = Rect::new(0.0, 0.0, w, h);
            let mut rects = l.tiles.clone();
            rects.extend(l.seats);
            rects.extend([l.detail, l.back, l.clear, l.random_fill, l.begin]);
            assert!(l.detail.contains(l.portrait.point()) && l.abilities.y > l.portrait.bottom());
            for c in ROSTER.characters() {
                let rows = crate::hud::ability_rows(l.abilities, &c.loadout.facts(), l.scale);
                let bottom = rows.last().unwrap().rect.bottom();
                assert!(bottom <= l.abilities.bottom(), "{w}x{h} {}", c.name);
            }
            for r in &rects {
                assert!(
                    screen.contains(r.point()) && screen.contains(vec2(r.right(), r.bottom())),
                    "{w}x{h} {r:?}"
                );
            }
            for (i, a) in rects.iter().enumerate() {
                for b in &rects[i + 1..] {
                    assert!(a.intersect(*b).is_none(), "{w}x{h}: {a:?} overlaps {b:?}");
                }
            }
            assert_eq!(l.tiles.len(), ROSTER.characters().len());
            assert!(
                l.tiles.iter().all(|t| t.h >= t.w),
                "{w}x{h} a square portrait fits"
            );
            for (i, t) in l.tiles.iter().enumerate() {
                assert_eq!(l.hit(t.center()), Some(SelectHit::Explorer(i)));
            }
            assert_eq!(l.hit(l.begin.center()), Some(SelectHit::Begin));
            assert_eq!(l.hit(l.detail.center()), None);
            assert!(l.title.y > 0.0 && l.notice.y < h, "{w}x{h}");
        }
    }

    #[test]
    fn the_lobby_fits_eight_players_above_the_hint_and_start_on_screen() {
        for (w, h) in SIZES {
            let l = LobbyLayout::new(vec2(w, h));
            let last = l.rows[MAX_LOBBY_ROWS - 1];
            assert!(l.address_box.bottom() < l.players_label.y, "{w}x{h}");
            assert!(
                l.rows[0].y > l.players_label.y && last.bottom() < l.hint.y,
                "{w}x{h}"
            );
            assert!(l.hint.y < l.start.y && l.start.bottom() <= h && l.title.y > 0.0);
            assert!(l.start.x >= 0.0 && l.start.right() <= w, "{w}x{h}");
        }
    }

    #[test]
    fn arguments_open_a_table_or_set_the_name() {
        let args = |line: &str| {
            let words: Vec<String> = line.split_whitespace().map(String::from).collect();
            parse_args(&words)
        };
        assert_eq!(args(""), Ok(Args::default()));
        assert_eq!(
            args("host --name Kyle"),
            Ok(Args {
                name: Some("Kyle".into()),
                start: Some(Start::Host),
            })
        );
        assert_eq!(
            args("join 10.0.0.5:47474"),
            Ok(Args {
                name: None,
                start: Some(Start::Join("10.0.0.5:47474".into())),
            })
        );
        for bad in ["join", "--name", "play", "host extra"] {
            assert_eq!(args(bad), Err(USAGE.to_string()), "{bad}");
        }
    }
}
