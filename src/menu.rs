//! The menu before a table: the title screen, then, when the player chooses their party, the
//! character select screen. Also the lobby's layout. Pure, like hud.rs: render.rs draws from
//! these rects and main.rs feeds keys and clicks in, so drawing and clicking agree.

use macroquad::math::{Rect, Vec2, vec2};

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
    /// Opens the address box in the Join button's place.
    Join,
    /// Joins the table at the typed address.
    Connect,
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
    /// Whether the address box shows in the Join button's place.
    joining: bool,
}

/// The name a fresh menu offers: the login name, else "Player".
pub fn default_name(login: Option<String>) -> String {
    login
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "Player".to_string())
}

impl Menu {
    /// Focus starts on the name; Join moves it to the address box it opens.
    pub fn new(name: &str) -> Menu {
        let mut menu = Menu {
            name: String::new(),
            address: String::new(),
            focus: Field::Name,
            notice: None,
            party_mode: PartyMode::default(),
            screen: MenuScreen::Title,
            joining: false,
        };
        menu.paste(name);
        menu
    }

    pub fn joining(&self) -> bool {
        self.joining
    }

    /// Esc on the title screen: puts the Join button back in place of the address box.
    pub fn close_join(&mut self) {
        self.joining = false;
        self.focus = Field::Name;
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

    /// In the name box Enter moves on to the address box when it shows; in the address box it
    /// joins.
    pub fn enter(&mut self) -> Option<Choice> {
        match self.focus {
            Field::Name => {
                if self.joining {
                    self.focus = Field::Address;
                }
                None
            }
            Field::Address => self.click(MenuHit::Connect),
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
            MenuHit::Join => {
                self.joining = true;
                self.focus = Field::Address;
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
            MenuHit::Connect if address.is_empty() => {
                self.notice = Some("Type the host's address, such as 192.168.1.20.".to_string());
                self.focus = Field::Address;
                return None;
            }
            MenuHit::Connect => Choice::Join(name, address),
            MenuHit::Field(_) | MenuHit::Party(_) | MenuHit::Join => return None,
        };
        self.notice = None;
        Some(choice)
    }
}

/// Same scale rule as `HudLayout::new`, so text sizes match the game's.
fn scale(screen: Vec2) -> f32 {
    (screen.x / 1280.0).min(screen.y / 800.0).clamp(0.6, 1.6)
}

/// The title screen's third row: the Join button, or once it is clicked the address box and
/// the Connect button in its place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum JoinRow {
    Button(Rect),
    Address { address_box: Rect, connect: Rect },
}

/// The title screen, centred on a 1280x800 design.
pub struct MenuLayout {
    pub scale: f32,
    /// Centres of the title's and the subtitle's baselines.
    pub title: Vec2,
    pub subtitle: Vec2,
    pub alone: Rect,
    pub host: Rect,
    pub join: JoinRow,
    /// The party toggle's two cards.
    pub random_party: Rect,
    pub choose_party: Rect,
    /// Centre of the notice pill.
    pub notice: Vec2,
    /// Baseline of "Playing as", left of the name box.
    pub name_label: Vec2,
    pub name_box: Rect,
    /// Centre of the help line's baseline.
    pub help: Vec2,
}

impl MenuLayout {
    pub fn new(screen: Vec2, joining: bool) -> MenuLayout {
        let s = scale(screen);
        let cx = screen.x / 2.0;
        let top = screen.y / 2.0 - 400.0 * s;
        let at = |x: f32, y: f32| vec2(cx + x * s, top + y * s);
        let rect =
            |x: f32, y: f32, w: f32, h: f32| Rect::new(cx + x * s, top + y * s, w * s, h * s);
        let join = if joining {
            JoinRow::Address {
                address_box: rect(-190.0, 422.0, 268.0, 54.0),
                connect: rect(90.0, 422.0, 100.0, 54.0),
            }
        } else {
            JoinRow::Button(rect(-190.0, 422.0, 380.0, 54.0))
        };
        MenuLayout {
            scale: s,
            title: at(0.0, 196.0),
            subtitle: at(0.0, 252.0),
            alone: rect(-190.0, 290.0, 380.0, 54.0),
            host: rect(-190.0, 356.0, 380.0, 54.0),
            join,
            random_party: rect(-190.0, 516.0, 184.0, 62.0),
            choose_party: rect(6.0, 516.0, 184.0, 62.0),
            notice: at(0.0, 618.0),
            name_label: at(-190.0, 690.0),
            name_box: rect(-80.0, 666.0, 270.0, 38.0),
            help: at(0.0, 770.0),
        }
    }

    pub fn hit(&self, mouse: Vec2) -> Option<MenuHit> {
        let join: &[(Rect, MenuHit)] = &match self.join {
            JoinRow::Button(r) => vec![(r, MenuHit::Join)],
            JoinRow::Address {
                address_box,
                connect,
            } => vec![
                (address_box, MenuHit::Field(Field::Address)),
                (connect, MenuHit::Connect),
            ],
        };
        [
            (self.name_box, MenuHit::Field(Field::Name)),
            (self.random_party, MenuHit::Party(PartyMode::Random)),
            (self.choose_party, MenuHit::Party(PartyMode::Choose)),
            (self.alone, MenuHit::Alone),
            (self.host, MenuHit::Host),
        ]
        .iter()
        .chain(join)
        .find(|(rect, _)| rect.contains(mouse))
        .map(|&(_, hit)| hit)
    }
}

/// The character select screen: a tall card per `ROSTER` explorer, the picked party's seats,
/// the shown explorer's ability cards, and the buttons. Design size 1280x800, centred.
pub struct SelectLayout {
    pub scale: f32,
    /// Text baselines.
    pub title: Vec2,
    pub subtitle: Vec2,
    pub notice: Vec2,
    /// One per `ROSTER` explorer, in roster order.
    pub tiles: Vec<Rect>,
    /// The picked explorers in pick order.
    pub seats: [Rect; PARTY_SIZE],
    /// The shown explorer's name and dice, over its ability cards.
    pub detail: Rect,
    /// Where the shown explorer's ability cards go, dealt as in the hand.
    pub detail_cards: Rect,
    pub back: Rect,
    pub clear: Rect,
    pub random_fill: Rect,
    pub begin: Rect,
}

impl SelectLayout {
    pub fn new(screen: Vec2) -> SelectLayout {
        let s = scale(screen);
        let left = screen.x / 2.0 - 480.0 * s;
        let top = screen.y / 2.0 - 372.0 * s;
        let rect =
            |x: f32, y: f32, w: f32, h: f32| Rect::new(left + x * s, top + y * s, w * s, h * s);
        let n = ROSTER.characters().len() as f32;
        let gap = 10.0;
        let tile_w = (960.0 - (n - 1.0) * gap) / n;
        let seat_w = (960.0 - (PARTY_SIZE as f32 - 1.0) * gap) / PARTY_SIZE as f32;
        SelectLayout {
            scale: s,
            title: vec2(left, top + 34.0 * s),
            subtitle: vec2(left, top + 58.0 * s),
            tiles: (0..ROSTER.characters().len())
                .map(|i| rect(i as f32 * (tile_w + gap), 84.0, tile_w, 206.0))
                .collect(),
            seats: std::array::from_fn(|i| rect(i as f32 * (seat_w + gap), 312.0, seat_w, 60.0)),
            detail: rect(0.0, 390.0, 960.0, 236.0),
            detail_cards: rect(250.0, 412.0, 690.0, 196.0),
            back: rect(0.0, 644.0, 150.0, 50.0),
            clear: rect(162.0, 644.0, 150.0, 50.0),
            random_fill: rect(324.0, 644.0, 190.0, 50.0),
            begin: rect(740.0, 644.0, 220.0, 50.0),
            notice: vec2(left + 480.0 * s, top + 724.0 * s),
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

/// Room for this many players' name plates.
pub const LOBBY_PLATES: usize = 8;

pub struct LobbyLayout {
    pub scale: f32,
    /// Text baselines.
    pub title: Vec2,
    pub address_label: Vec2,
    /// The box showing the address friends join at.
    pub address_box: Rect,
    /// One name plate per seat, in deal order.
    pub plates: [Rect; LOBBY_PLATES],
    pub hint: Vec2,
    /// The host's Start button. Joiners see the waiting line in its place.
    pub start: Rect,
}

impl LobbyLayout {
    pub fn new(screen: Vec2) -> LobbyLayout {
        let s = scale(screen);
        let left = screen.x / 2.0 - 300.0 * s;
        let top = screen.y / 2.0 - 320.0 * s;
        let rect =
            |x: f32, y: f32, w: f32, h: f32| Rect::new(left + x * s, top + y * s, w * s, h * s);
        LobbyLayout {
            scale: s,
            title: vec2(left, top + 40.0 * s),
            address_label: vec2(left, top + 84.0 * s),
            address_box: rect(0.0, 96.0, 600.0, 46.0),
            plates: std::array::from_fn(|i| {
                let (col, row) = (i % 2, i / 2);
                rect(col as f32 * 306.0, 170.0 + row as f32 * 60.0, 294.0, 50.0)
            }),
            hint: vec2(left, top + 432.0 * s),
            start: rect(380.0, 460.0, 220.0, 54.0),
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
        assert_eq!(menu.focus(), Field::Name);
        assert_eq!(menu.click(MenuHit::Join), None);
        assert!(menu.joining());
        assert_eq!(menu.focus(), Field::Address, "Join opens the address box");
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
        menu.click(MenuHit::Join);
        typed(&mut menu, &"9".repeat(100));
        assert_eq!(menu.address().len(), MAX_ADDRESS_LEN);
        menu.click(MenuHit::Field(Field::Name));
        typed(&mut menu, "\u{8}\r\t");
        assert_eq!(menu.name().len(), MAX_NAME_LEN);
    }

    #[test]
    fn backspace_removes_one_char_and_does_nothing_when_empty() {
        let mut menu = Menu::new("Kyle");
        menu.click(MenuHit::Join);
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
        menu.click(MenuHit::Join);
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
        assert_eq!(
            menu.click(MenuHit::Join),
            None,
            "Join only opens the address box"
        );
        assert_eq!(menu.click(MenuHit::Connect), None);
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
        menu.click(MenuHit::Join);
        typed(&mut menu, "10.0.0.5");
        assert_eq!(
            menu.click(MenuHit::Connect),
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
    fn enter_in_the_name_box_moves_to_the_address_once_it_shows() {
        let mut menu = Menu::new("Kyle");
        assert_eq!(menu.enter(), None);
        assert_eq!(menu.focus(), Field::Name, "no address box yet");
        menu.click(MenuHit::Join);
        menu.click(MenuHit::Field(Field::Name));
        assert_eq!(menu.enter(), None);
        assert_eq!(menu.focus(), Field::Address);
        menu.close_join();
        assert!(!menu.joining());
        assert_eq!(menu.focus(), Field::Name);
    }

    #[test]
    fn the_default_name_is_the_login_else_player() {
        assert_eq!(default_name(Some(" kyle ".into())), "kyle");
        assert_eq!(default_name(Some("  ".into())), "Player");
        assert_eq!(default_name(None), "Player");
    }

    fn on_screen(r: Rect, w: f32, h: f32) -> bool {
        let screen = Rect::new(0.0, 0.0, w, h);
        screen.contains(r.point()) && screen.contains(vec2(r.right(), r.bottom()))
    }

    fn apart(rects: &[Rect], what: &str) {
        for (i, a) in rects.iter().enumerate() {
            for b in &rects[i + 1..] {
                assert!(a.intersect(*b).is_none(), "{what}: {a:?} overlaps {b:?}");
            }
        }
    }

    #[test]
    fn menu_rects_are_on_screen_apart_and_hit_where_drawn() {
        for (w, h) in SIZES {
            for joining in [false, true] {
                let l = MenuLayout::new(vec2(w, h), joining);
                let mut rects = vec![l.name_box, l.random_party, l.choose_party, l.alone, l.host];
                match l.join {
                    JoinRow::Button(r) => {
                        assert_eq!(l.hit(r.center()), Some(MenuHit::Join));
                        rects.push(r);
                    }
                    JoinRow::Address {
                        address_box,
                        connect,
                    } => {
                        assert_eq!(
                            l.hit(address_box.center()),
                            Some(MenuHit::Field(Field::Address))
                        );
                        assert_eq!(l.hit(connect.center()), Some(MenuHit::Connect));
                        rects.extend([address_box, connect]);
                    }
                }
                for r in &rects {
                    assert!(on_screen(*r, w, h), "{w}x{h} {r:?}");
                }
                apart(&rects, &format!("{w}x{h}"));
                assert!(l.help.y < h && l.title.y > 0.0, "{w}x{h}");
                assert!(l.name_label.y > l.notice.y && l.notice.y > l.random_party.bottom());
                assert_eq!(l.hit(l.host.center()), Some(MenuHit::Host));
                assert_eq!(l.hit(vec2(1.0, 1.0)), None);
            }
        }
    }

    #[test]
    fn select_rects_are_on_screen_apart_and_hit_where_drawn() {
        for (w, h) in SIZES {
            let l = SelectLayout::new(vec2(w, h));
            let mut rects = l.tiles.clone();
            rects.extend(l.seats);
            rects.extend([l.detail, l.back, l.clear, l.random_fill, l.begin]);
            for r in &rects {
                assert!(on_screen(*r, w, h), "{w}x{h} {r:?}");
            }
            apart(&rects, &format!("{w}x{h}"));
            let d = l.detail_cards;
            assert!(l.detail.contains(d.point()) && l.detail.contains(vec2(d.right(), d.bottom())));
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
    fn the_lobby_fits_eight_plates_above_the_hint_and_start_on_screen() {
        for (w, h) in SIZES {
            let l = LobbyLayout::new(vec2(w, h));
            let mut rects = vec![l.address_box, l.start];
            rects.extend(l.plates);
            for r in &rects {
                assert!(on_screen(*r, w, h), "{w}x{h} {r:?}");
            }
            apart(&rects, &format!("{w}x{h}"));
            assert!(l.plates.iter().all(|p| p.bottom() < l.hint.y), "{w}x{h}");
            assert!(l.hint.y < l.start.y && l.title.y > 0.0, "{w}x{h}");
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
