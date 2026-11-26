// CALLER'S VIEW. Written first; every signature in the other files is derived from these call
// sites. Not compiled.
//
// The one idea: after the menu there is no Local/Host/Join branch anywhere. Local play is a
// hosted game with no listener and one player. main.rs holds a `Session` and asks it five
// things: what stage am I in, what is the game, who may act, apply this command, advance time.

// ---------------------------------------------------------------- main.rs -------------------

mod assets;     // new: every texture and model, embedded in the exe
mod command;    // moved out of hud.rs: Command, Stamp (no wire knowledge)
mod menu;       // new: Menu screen, Lobby screen, TextField
mod net;        // new: Session and everything behind it (wire, link, host, client are private)
mod seating;    // new: Player, Seating, Control (pure domain, no IO)
// ... existing modules unchanged

use net::{Session, Stage};
use seating::Control;

// 1. Launch. CLI args skip the menu, so the two-process check and a friend with a shortcut both
//    work without clicking:  hex-crawler            -> menu
//                            hex-crawler host      -> lobby, hosting on port 7777
//                            hex-crawler join IP   -> connecting to IP (port 7777 if omitted)
//                            hex-crawler solo      -> straight into a single-player game
async fn main() {
    let mut rng = MacroRng;                                   // MacroRng moves into rng.rs
    let scenery = Scenery::load().await;                      // now reads embedded bytes
    let art = Art::load().await;
    let mut screen = menu::Menu::new(menu::Launch::from_args(std::env::args()));
    let mut session: Option<Session> = screen.take_launch_session(&mut rng);   // CLI shortcut
    let mut camera_for_game = 0u32;                           // Session::game_number() last seen

    loop {
        // 2. No session yet: draw the menu. It hands back a Session when a button is chosen.
        let Some(s) = session.as_mut() else {
            session = screen.frame(&mut rng);                 // Some(Session::local / host / join)
            next_frame().await;
            continue;
        };

        // 3. Pump sockets first, then branch on stage. Three stages, all drawn the same way.
        match s.stage() {
            Stage::Connecting { address } => menu::draw_connecting(address),
            Stage::Lobby(lobby) => {
                match menu::lobby_frame(&lobby) {             // pure UI: returns what was clicked
                    Some(menu::LobbyClick::Start) => s.start(&mut rng),
                    Some(menu::LobbyClick::Leave) => { screen.notice("You left the lobby."); session = None; }
                    None => {}
                }
            }
            Stage::Playing => play_frame(s, &mut rng, /* camera, art, scenery ... */),
            Stage::Ended(reason) => { screen.notice(reason); session = None; }
        }
        next_frame().await;
    }
}

// 4. The existing frame body, with `game` replaced by `session.game()` and three additions
//    (marked NEW). Everything not marked is today's code.
fn play_frame(session: &mut Session, rng: &mut impl Rng /* , camera, art, ... */) {
    let game = session.game();                               // &Game; same type renderers use
    let control = session.control();                         // NEW: Yours | Waiting{player} | Enemies | Over{can_restart}

    // ... HudLayout, camera, view as today ...

    let uses = game.uses();                                  // derived from the snapshot, shows for everyone
    let aim = if control.is_yours() {                        // NEW: the ownership gate, client side
        Aim::resolve(cursor, &hud, &view, game, &uses, held)
    } else {
        Aim::Nothing                                         // not your explorer: no hover, no clicks
    };

    let mut command = None;
    if control.is_yours() {                                  // NEW: same gate for the keyboard
        command = read_keyboard_command(game);
    }
    command = command.or_else(|| is_mouse_button_pressed(MouseButton::Left).then(|| aim.click()).flatten());

    if let Control::Over { can_restart: true } = control {
        if is_key_pressed(KeyCode::R) { session.restart(rng); }
    }
    if let Some(c) = command {
        session.submit(c);                                   // Local/Host: validated + applied now.
    }                                                        // Join: stamped, sent; applied when the
                                                             // host's snapshot comes back.
    session.pump(get_frame_time(), rng);                     // replaces game.update(): host ticks the
                                                             // game and the sockets; client reads them

    if session.game_number() != camera_for_game {            // NEW: host restarted, reframe camera
        camera = probe;
    }

    draw_world(session.game(), &scenery, focus, &uses, aim.hover(), &art, view.eye);
    draw_hud(session.game(), &hud, aim, &art, &control);     // NEW param: Control
}

// ---------------------------------------------------------------- menu.rs -------------------
//
// Menu: three buttons + two text boxes.
//
//   Hex Crawler
//   Your name:  [Kyle________]
//   [ Play alone ]
//   [ Host a game ]
//   Join:  [192.168.1.20____]  [ Join ]          <- Ctrl+V pastes; "ip" or "ip:port"
//   (notice line: "Host left the game." / "Cannot reach 1.2.3.4:7777 after 5 seconds. ...")
//
// Lobby (host):                          Lobby (joiner):
//   Players                                Players
//    1. Kyle (you, host)                    1. Kyle (host)
//    2. Sam                                 2. Sam (you)
//   Friends join with:                     Waiting for Kyle to start...
//     192.168.1.20:7777                    [ Leave ]
//   [ Start (2 players) ] [ Leave ]
//
// Starting deals the 4 explorers round-robin in this list order.

// ------------------------------------------------------ the three call sites that matter ----

// (a) Host, from the menu button:
//       let session = Session::host(&name, DEFAULT_PORT)?;       // binds, becomes Stage::Lobby
// (b) Join, from the menu button; never blocks the frame:
//       let session = Session::join(&name, &address_text);       // Stage::Connecting, then Lobby
// (c) Host-side authority, inside Session::submit (no caller code):
//       seating.may_act(&game, from) && stamp == Stamp::of(&game, number)  ->  command.apply(...)
//     the same `may_act` is what `control()` calls on every machine to gray out the HUD.

// HUD text a joiner sees (render.rs, driven only by Control):
//   Yours                -> dice + [End Activation] as today
//   Waiting{player:"Sam"}-> same dice drawn read-only, End button replaced by "Waiting for Sam..."
//   Enemies              -> as today
//   Over{can_restart}    -> "VICTORY" / "Press R to play again"  or  "Waiting for Kyle to start a new game"
//   side panel status    -> "JD 1's activation (Sam)"  (owner shown only when 2+ players)
