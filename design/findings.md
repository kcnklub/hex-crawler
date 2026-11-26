# Explorer findings for multiplayer (hex-crawler)

## Angle 1: Game state shape (summary of explorer report)
- Game {board: Board, units: Vec<Unit>, round: Round, phase: Phase, log: Vec<String>} (src/game.rs:260), no derives. Round, Board no derives. No serde dep.
- Board (board.rs:17): private cells BTreeMap<Hex,Cell>, cover BTreeSet<Edge>; Board::new asserts cover sits between Open cells. ~64 hexes. Static for a whole game.
- Unit {id: u32, kind: Kind, pos: Hex, hp: i32, group: Option<u32>}. Kind::Character(&'static Character) | Drone | cfg(test) Explorer/TestExplorer. Character from const ROSTER (7 entries, unique labels like "JD", enforced at compile time; art keyed by label).
- Phase: ExplorerActivation{unit, dice: Vec<Die>, selected_die}, EnemyActivation{unit, timer: f32}, Victory, Defeat. Timer (ENEMY_DELAY 0.7s) ticked by Game::update(dt, rng); nothing renders it.
- Mutators: Game::new(rng), with_units, select_die(i) (no rng), use_ability(chosen, rng), end_activation(rng), update(dt, rng). Only outside entry: Command::apply (hud.rs:166). main.rs also: R restart -> Game::new; HEX_CRAWLER_STACK hook writes units.
- Everything renderers derive (stacks, uses, members, active_unit, active_loadout, stats, Framing) is pure over Game + static data.
- No animation anywhere; snapshot replacement is visually safe, but must swap the whole Game at once (render unwraps game.unit(p.id)).
- Floor/wall caches rebuild only when board cells change by value.
- Log grows forever.
- Explorer ids 1..=EXPLORERS(4) in deal order, drones after.
- select_die is in Game, so die selection is a round trip unless predicted locally (safe: deterministic, overwritten by next snapshot).

## Angle 2: Frame loop, input, packaging (summary of explorer report)
- main.rs loop: HudLayout -> camera -> uses -> Aim::resolve(cursor,hud,view,&game,&uses,held) -> label -> (R restart | keyboard/click Command -> apply) -> game.update -> draw_world/nameplates/hud/cursor label.
- Aim::resolve first line returns Aim::Nothing when no active_loadout: natural ownership gate. read_keyboard_command (main.rs:92) needs same gate. render.rs draw_controls (l.721) draws dice/End button for anyone; draw_side_panel/draw_banner say "Press R to play again".
- Look is a per-process global (view.rs:99) affecting picking: clients send Commands, never pixels.
- ASSETS NOT PORTABLE: concat!(env!("CARGO_MANIFEST_DIR"), "/assets/...") in floor.rs:36-44, walls.rs:23-39, lighting.rs:93-102, render.rs:35 (Art; HEX_CRAWLER_ART_DIR override). Shipped zip panics on friend's PC. Options: exe-relative assets/ folder, or include_bytes! embed (~25 MB of glb+png; gltf::import_slice, Texture2D::from_file_with_format).
- Debug hooks: STACK mutates units (host-only), PICKCHECK exits (skip when networked), PROBE/FOCUS/LOOK/ART_DIR local only, SEED host only.
- macroquad 0.4.16 has get_char_pressed and root_ui input_text; game uses raw draw_text so hand-rolled IP box matches look.
- Deps: macroquad 0.4, gltf 1.4.1 only. std::net nonblocking TCP polled per frame fits single-threaded async main.
- CI: ubuntu only build/test/clippy/fmt, --locked. No release job. Windows release opens console unless windows_subsystem="windows".

## User decisions (fixed)
- Host-authoritative: host runs the only Game + RNG, joiners send Commands, render snapshots.
- Explorers dealt to players in join order (round-robin when fewer players than explorers); only owner acts; host re-validates.
- Release platforms: Windows + Linux via free GitHub Actions release job.
- No invented game rules: do not change costs/ranges/amounts. Plain domain names (enemy not drone, distance not steps).
- Friends reach host via port forward or Tailscale; document, don't build a relay.

## Open (design must decide)
- Embed assets vs exe-relative folder.
- Wire format/serialization approach (serde+? vs hand-rolled), Kind wire id (label vs index), Board once vs every snapshot, log full vs delta.
- Disconnect handling (host takes over explorer? simplest default).
- Lobby flow: Menu -> Lobby (host sees joined players, presses Start) -> Playing. Restart host-only.
- Where the session/net code lives and how main.rs branches (Local/Host/Join).

## Explainer additions
- Asset sizes: walls 18 MB, floor 7.4 MB, explorers 1.4 MB (~27 MB). gltf::import(path) in baked.rs:22.
- Command::apply silently ignores invalid commands, so the host can apply untrusted commands after an ownership check.
- Key lines: Game::new 269, with_units 301, active_loadout 493, uses 513, use_ability 588, end_activation 727, update 734; Aim::resolve gate hud.rs:233; draw_controls render.rs:721, banner 688, panel 826.
- Unchecked: macroquad behavior on focus loss; whether a joiner never calling update hits any edge case.
