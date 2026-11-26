//! The menu before a table, and the lobby's layout. Pure, like hud.rs: render.rs draws from
//! these rects and main.rs feeds keys and clicks in, so drawing and clicking agree.

use macroquad::math::{Rect, Vec2, vec2};

pub const MAX_NAME_LEN: usize = 16;
pub const MAX_ADDRESS_LEN: usize = 64;

/// What the menu hands main.rs, which turns it into a `Session`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    Alone(String),
    Host(String),
    /// The name, then the address as typed.
    Join(String, String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Name,
    Address,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuHit {
    Field(Field),
    Alone,
    Host,
    Join,
}

/// Kept for the whole run, so the name and the last address survive a return to the menu.
pub struct Menu {
    name: String,
    address: String,
    focus: Field,
    /// Why we came back to the menu, or what is missing.
    notice: Option<String>,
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

    pub fn click(&mut self, hit: MenuHit) -> Option<Choice> {
        if let MenuHit::Field(field) = hit {
            self.focus = field;
            return None;
        }
        let name = self.name.trim().to_string();
        if name.is_empty() {
            self.notice = Some("Type a name first.".to_string());
            self.focus = Field::Name;
            return None;
        }
        let address = self.address.trim().to_string();
        let choice = match hit {
            MenuHit::Alone => Choice::Alone(name),
            MenuHit::Host => Choice::Host(name),
            MenuHit::Join if address.is_empty() => {
                self.notice = Some("Type the host's address, such as 192.168.1.20.".to_string());
                self.focus = Field::Address;
                return None;
            }
            MenuHit::Join => Choice::Join(name, address),
            MenuHit::Field(_) => return None,
        };
        self.notice = None;
        Some(choice)
    }
}

/// Same scale rule as `HudLayout::new`, so text sizes match the game's.
fn scale(screen: Vec2) -> f32 {
    (screen.x / 1280.0).min(screen.y / 800.0).clamp(0.6, 1.6)
}

pub struct MenuLayout {
    pub scale: f32,
    /// Text baselines.
    pub title: Vec2,
    pub name_label: Vec2,
    pub address_label: Vec2,
    pub notice: Vec2,
    pub help: Vec2,
    pub name_box: Rect,
    pub alone: Rect,
    pub host: Rect,
    pub address_box: Rect,
    pub join: Rect,
}

impl MenuLayout {
    pub fn new(screen: Vec2) -> MenuLayout {
        let s = scale(screen);
        let left = screen.x / 2.0 - 260.0 * s;
        let top = screen.y / 2.0 - 200.0 * s;
        let at = |x: f32, y: f32| vec2(left + x * s, top + y * s);
        let rect =
            |x: f32, y: f32, w: f32, h: f32| Rect::new(left + x * s, top + y * s, w * s, h * s);
        MenuLayout {
            scale: s,
            title: at(0.0, 0.0),
            name_label: at(0.0, 70.0),
            name_box: rect(0.0, 84.0, 520.0, 44.0),
            alone: rect(0.0, 150.0, 250.0, 50.0),
            host: rect(270.0, 150.0, 250.0, 50.0),
            address_label: at(0.0, 250.0),
            address_box: rect(0.0, 264.0, 380.0, 44.0),
            join: rect(400.0, 264.0, 120.0, 44.0),
            notice: at(0.0, 350.0),
            help: at(0.0, 390.0),
        }
    }

    pub fn hit(&self, mouse: Vec2) -> Option<MenuHit> {
        [
            (self.name_box, MenuHit::Field(Field::Name)),
            (self.address_box, MenuHit::Field(Field::Address)),
            (self.alone, MenuHit::Alone),
            (self.host, MenuHit::Host),
            (self.join, MenuHit::Join),
        ]
        .into_iter()
        .find(|(rect, _)| rect.contains(mouse))
        .map(|(_, hit)| hit)
    }
}

pub struct LobbyLayout {
    pub scale: f32,
    /// Text baselines.
    pub title: Vec2,
    pub address: Vec2,
    /// Player row `i` sits at `first_row + i * row_step` down.
    pub first_row: Vec2,
    pub row_step: f32,
    pub hint: Vec2,
    /// The host's Start button. Joiners see the waiting line in its place.
    pub start: Rect,
}

impl LobbyLayout {
    pub fn new(screen: Vec2) -> LobbyLayout {
        let s = scale(screen);
        let left = screen.x / 2.0 - 300.0 * s;
        let top = screen.y / 2.0 - 220.0 * s;
        LobbyLayout {
            scale: s,
            title: vec2(left, top),
            address: vec2(left, top + 40.0 * s),
            first_row: vec2(left, top + 100.0 * s),
            row_step: 30.0 * s,
            hint: vec2(left, top + 360.0 * s),
            start: Rect::new(left, top + 390.0 * s, 200.0 * s, 50.0 * s),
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
            Some(Choice::Host("Alice".into()))
        );
        assert_eq!(
            menu.click(MenuHit::Alone),
            Some(Choice::Alone("Alice".into()))
        );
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
            let rects = [l.name_box, l.alone, l.host, l.address_box, l.join];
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
            assert_eq!(l.hit(l.host.center()), Some(MenuHit::Host));
            assert_eq!(
                l.hit(l.address_box.center()),
                Some(MenuHit::Field(Field::Address))
            );
            assert_eq!(l.hit(vec2(1.0, 1.0)), None);
        }
    }

    #[test]
    fn the_lobby_fits_eight_players_above_the_hint_and_start_on_screen() {
        for (w, h) in SIZES {
            let l = LobbyLayout::new(vec2(w, h));
            assert!(l.first_row.y + 8.0 * l.row_step <= l.hint.y, "{w}x{h}");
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
