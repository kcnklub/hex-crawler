//! Edits to existing modules so the game's own types are the snapshot. No mirror "wire"
//! structs: a field added to `Unit` next month is serialized without anyone remembering to.
//! Each type's encoding sits on the type, in the file an agent edits to change it.
//!
//! Cargo.toml (no new crates; all three already build for gltf):
//!   serde = { version = "1", features = ["derive"] }
//!   serde_json = "1"

// ---- hex.rs ---------------------------------------------------------------------------
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Hex { pub q: i32, pub r: i32 }

/// Read back through `Edge::try_between`, so a snapshot can't build an edge between two
/// hexes that aren't neighbours.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(into = "[Hex; 2]", try_from = "[Hex; 2]")]
pub struct Edge { lo: Hex, hi: Hex }

impl Edge {
    pub fn try_between(a: Hex, b: Hex) -> Option<Edge> { todo!() }
    /// Unchanged behaviour: `try_between(a, b).expect(...)`.
    pub fn between(a: Hex, b: Hex) -> Edge { todo!() }
}

// ---- board.rs -------------------------------------------------------------------------
// Terrain, Cell: plain derives.
// Board: hand-written impls, because JSON maps need string keys and because reading one back
// must go through the cover check. Encoded as {"cells":[[hex,cell],...],"cover":[edge,...]}.
impl Serialize for Board { /* cells() and cover_edges() as two sequences */ }
impl<'de> Deserialize<'de> for Board { /* Board::try_new(cells, cover).map_err(D::Error::custom) */ }

impl Board {
    /// `new` without the panic: `Err` names the bad cover edge. `new` calls it and expects.
    pub fn try_new(
        cells: impl IntoIterator<Item = (Hex, Cell)>,
        cover: impl IntoIterator<Item = Edge>,
    ) -> Result<Board, String> { todo!() }
}

// ---- roster.rs ------------------------------------------------------------------------
impl Roster {
    /// The character with this label. Labels are unique (checked at compile time), so a
    /// label is a stable wire id that survives reordering the roster.
    pub fn by_label(self, label: &str) -> Option<&'static Character> { todo!() }
}

// ---- game.rs --------------------------------------------------------------------------
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Turn { Unit(UnitId), Group(GroupId) }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    /// On the wire as the roster label: {"Character":"JD"}.
    Character(#[serde(with = "character_label")] &'static Character),
    Drone,
    #[cfg(test)] Explorer,
    #[cfg(test)] TestExplorer,
}

mod character_label {
    // serialize: c.label; deserialize: ROSTER.by_label(s).ok_or_else(|| Error::custom(...))
}

#[derive(Clone, Debug, Serialize, Deserialize)] pub struct Unit { /* unchanged */ }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)] pub struct Die { /* unchanged */ }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)] pub struct AbilityUse { /* unchanged */ }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Phase {
    ExplorerActivation { unit: UnitId, dice: Vec<Die>, selected_die: Option<usize> },
    EnemyActivation {
        unit: UnitId,
        /// Only the host ticks it, and nothing draws it, so it stays off the wire. That also
        /// keeps the snapshot byte-identical through the 0.7 s enemy delay, so the host sends
        /// nothing while it counts down.
        #[serde(skip)]
        timer: f32,
    },
    Victory,
    Defeat,
}

#[derive(Serialize, Deserialize)] pub struct Round { /* unchanged */ }
#[derive(Serialize, Deserialize)] pub struct Game { /* unchanged: board, units, round, phase, log */ }

// ---- ability.rs -----------------------------------------------------------------------
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Target { Hex(Hex), Unit(UnitId) }

// ---- hud.rs ---------------------------------------------------------------------------
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command { SelectDie(usize), EndActivation, Use(AbilityUse) }

// ---- tests (game.rs or a new tests module in table.rs) --------------------------------
// - for 200 seeds: Game::new, then a scripted run of commands to every phase kind; each
//   step: encode -> decode -> encode gives the same bytes, and the decoded game offers the
//   same uses() and placements() (what a joiner draws and clicks)
// - every ROSTER character survives Kind round-trip by label
// - {"Character":"ZZ"}, an edge between non-neighbours, cover on a Blocked cell: Err, no panic
