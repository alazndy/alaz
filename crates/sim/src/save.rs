//! Save format: `ALAZ` magic, format version, payload checksum, then a postcard payload.
//! The map and resource nodes are regenerated from the seed; only changes are stored.
//! The sim hash is stored too, so a load that does not reproduce the saved state is detected.

use crate::map::ItemKind;
use crate::buildings::Building;
use crate::rules::rules;
use crate::wildlife::Wild;
use crate::world::{Agent, World, WorldSettings};
use serde::{Deserialize, Serialize};

pub(crate) mod legacy_task;

const MAGIC: &[u8; 4] = b"ALAZ";
/// File version for worlds with the original walkable caves.
const LEGACY_CAVE_VERSION: u32 = 30;
/// Unified world coordinates and coordinate-based cave edits.
/// Formats 34 to 37 are the format-33 payload followed by one `BodyState` per agent, and from 37 one `SleepState` per
/// agent after those. 35 has more item kinds: the state hash covers every item slot, so every new `ItemKind` needs a
/// new format number.
pub const FORMAT_VERSION: u32 = 37;
/// Before sleep.
const PRE_SLEEP_VERSION: u32 = 36;
/// Before the aids for lost limbs.
const BODY_VERSION: u32 = 34;
/// Before the ear trumpet.
const LIMB_AID_VERSION: u32 = 35;
/// Natural caves save excavated voxels by their world coordinates.
const NATURAL_CAVE_VERSION: u32 = 32;
const PRE_RUBBLE_VERSION: u32 = 31;
/// The format before caves could be walked in: the extension block without them. Still read (a miner inside a chamber is put back outside).
const PRE_CAVE_VERSION: u32 = 29;
/// The format before the journal: the extension block without it. Still read (formats 27 and 28 share it).
const PRE_JOURNAL_VERSION: u32 = 28;
/// The format before the late-age machines: the same layout, but no accumulator charge in `fuel` and no wave-3 buildings. Still read.
const PRE_GRID_VERSION: u32 = 27;
/// The format before items beyond the 128th: `seen` held every item bit. Still read (nothing above 128 seen yet).
const PRE_INDUSTRY_VERSION: u32 = 26;
/// The format before fire: no burning or ash tiles. Still read (nothing has burned).
const PRE_BURN_VERSION: u32 = 25;
/// The format before buildings could be turned. Still read (everything faces the same way).
const PRE_FACING_VERSION: u32 = 24;
/// The format before flint: 32 item slots and the rules without flint. Still read, and upgraded on load.
const LEGACY_VERSION: u32 = 17;
/// The format before gravity: nobody in the air and nothing falling. Still read, and upgraded on load.
const PRE_PHYSICS_VERSION: u32 = 18;
/// The format before trunks were broken up where they lie: bodies had no id and held no wood.
const PRE_LOG_VERSION: u32 = 19;
/// The format before the extension block: no world settings (seasons were 3 days), no rule signature, no
/// building temperature or soil, no animal generations. Still read, and upgraded on load.
const PRE_EXT_VERSION: u32 = 20;
/// The format before tool wear: the extension block without it. Still read, and upgraded on load (tools unworn).
const PRE_WEAR_VERSION: u32 = 21;
/// The format before food groups. Still read, and upgraded on load (everyone half fed).
const PRE_NUTRITION_VERSION: u32 = 22;
/// The format before worlds made in chunks. Still read (such saves are all of fixed, fully made worlds).
const PRE_CHUNK_VERSION: u32 = 23;

/// Decode a payload, reading item arrays the old way for a format-17 save; older saves have no falling bodies.
fn decode(version: u32, payload: &[u8]) -> Result<SaveData, SaveError> {
    let legacy = version == LEGACY_VERSION;
    crate::items_serde::LEGACY.with(|l| l.set(legacy));
    let r = if version == LEGACY_CAVE_VERSION {
        postcard::from_bytes(payload)
    } else if version == PRE_CAVE_VERSION {
        postcard::from_bytes::<SaveDataV29>(payload).map(|d| SaveData { core: d.core, air: d.air, bodies: d.bodies, ext: d.ext.upgrade() })
    } else if version == PRE_JOURNAL_VERSION || version == PRE_GRID_VERSION {
        postcard::from_bytes::<SaveDataV28>(payload).map(|d| SaveData { core: d.core, air: d.air, bodies: d.bodies, ext: d.ext.upgrade() })
    } else if version == PRE_INDUSTRY_VERSION {
        postcard::from_bytes::<SaveDataV26>(payload).map(|d| SaveData { core: d.core, air: d.air, bodies: d.bodies, ext: d.ext.upgrade() })
    } else if version == PRE_BURN_VERSION {
        postcard::from_bytes::<SaveDataV25>(payload).map(|d| SaveData { core: d.core, air: d.air, bodies: d.bodies, ext: d.ext.upgrade() })
    } else if version == PRE_FACING_VERSION {
        postcard::from_bytes::<SaveDataV24>(payload).map(|d| SaveData { core: d.core, air: d.air, bodies: d.bodies, ext: d.ext.upgrade() })
    } else if version == PRE_CHUNK_VERSION {
        postcard::from_bytes::<SaveDataV23>(payload).map(|d| SaveData { core: d.core, air: d.air, bodies: d.bodies, ext: d.ext.upgrade() })
    } else if version == PRE_NUTRITION_VERSION {
        postcard::from_bytes::<SaveDataV22>(payload).map(|d| SaveData { core: d.core, air: d.air, bodies: d.bodies, ext: d.ext.upgrade() })
    } else if version == PRE_WEAR_VERSION {
        postcard::from_bytes::<SaveDataV21>(payload).map(|d| SaveData { core: d.core, air: d.air, bodies: d.bodies, ext: d.ext.upgrade() })
    } else if version == PRE_EXT_VERSION {
        postcard::from_bytes::<SaveDataV20>(payload).map(|d| SaveData { core: d.core, air: d.air, bodies: d.bodies, ext: SaveExt::upgraded() })
    } else if version == PRE_LOG_VERSION {
        postcard::from_bytes::<SaveDataV19>(payload).map(|d| {
            let seed = d.core.seed;
            let bodies = d.bodies.into_iter().enumerate().map(|(i, b)| b.upgrade(i as u32, seed)).collect();
            SaveData { core: d.core, air: d.air, bodies, ext: SaveExt::upgraded() }
        })
    } else {
        postcard::from_bytes::<SaveCore>(payload).map(|core| SaveData { core, air: Vec::new(), bodies: Vec::new(), ext: SaveExt::upgraded() })
    }
    .map_err(|_| SaveError::Decode);
    crate::items_serde::LEGACY.with(|l| l.set(false));
    r
}

fn readable(version: u32) -> bool {
    matches!(version, FORMAT_VERSION | PRE_SLEEP_VERSION | LIMB_AID_VERSION | BODY_VERSION | v33::VERSION | NATURAL_CAVE_VERSION | PRE_RUBBLE_VERSION | LEGACY_CAVE_VERSION | PRE_CAVE_VERSION | PRE_JOURNAL_VERSION | PRE_GRID_VERSION | PRE_INDUSTRY_VERSION | PRE_BURN_VERSION | PRE_FACING_VERSION | PRE_CHUNK_VERSION | PRE_NUTRITION_VERSION | PRE_WEAR_VERSION | PRE_EXT_VERSION | PRE_LOG_VERSION | PRE_PHYSICS_VERSION | LEGACY_VERSION)
}
const HEADER_LEN: usize = 4 + 4 + 8;

#[derive(Debug, PartialEq, Eq)]
pub enum SaveError {
    TooShort,
    BadMagic,
    UnsupportedVersion(u32),
    ChecksumMismatch,
    Decode,
    /// Saved data does not fit the world generated from its seed (different generator version?).
    WorldMismatch,
    /// Rebuilt world hashes differently from the saved one.
    HashMismatch,
    /// Save was made with different game rules (data/rules.toml).
    RulesMismatch,
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            SaveError::TooShort => "kayıt dosyası çok kısa".to_string(),
            SaveError::BadMagic => "bu bir A.L.A.Z kaydı değil".to_string(),
            SaveError::UnsupportedVersion(v) => format!("desteklenmeyen kayıt sürümü: {v}"),
            SaveError::ChecksumMismatch => "kayıt dosyası bozuk (sağlama toplamı)".to_string(),
            SaveError::Decode => "kayıt içeriği okunamadı".to_string(),
            SaveError::WorldMismatch => "kayıt, üretilen dünyayla uyuşmuyor".to_string(),
            SaveError::HashMismatch => "kayıt yüklendi ama durum doğrulanamadı".to_string(),
            SaveError::RulesMismatch => "kayıt başka oyun kurallarıyla yapılmış".to_string(),
        };
        f.write_str(&s)
    }
}

impl std::error::Error for SaveError {}

/// Everything the formats up to 18 stored, in their order; format 19 adds what is falling after it.
#[derive(Serialize, Deserialize)]
struct SaveCore<A = Agent> {
    seed: u64,
    map_w: i32,
    map_h: i32,
    tick: u64,
    known: u64,
    seen: u128,
    rules_checksum: u64,
    #[serde(with = "crate::items_serde")]
    produced: [u32; ItemKind::COUNT],
    milestones: u64,
    hardcore: bool,
    node_changes: Vec<(u32, u16)>,
    buildings: Vec<Building>,
    agents: Vec<A>,
    wild: Vec<Wild>,
    state_hash: u64,
}

impl<A> SaveCore<A> {
    fn map_agents<B>(self, f: impl FnMut(A) -> B) -> SaveCore<B> {
        let Self { seed, map_w, map_h, tick, known, seen, rules_checksum, produced, milestones, hardcore, node_changes, buildings, agents, wild, state_hash } = self;
        SaveCore { seed, map_w, map_h, tick, known, seen, rules_checksum, produced, milestones, hardcore, node_changes, buildings, agents: agents.into_iter().map(f).collect(), wild, state_hash }
    }
}

#[derive(Deserialize)]
struct SaveDataV19 {
    core: SaveCore,
    air: Vec<crate::physics::Air>,
    bodies: Vec<crate::physics::BodyV19>,
}

#[derive(Deserialize)]
struct SaveDataV20 {
    core: SaveCore,
    air: Vec<crate::physics::Air>,
    bodies: Vec<crate::physics::Body>,
}

/// Format 21 on: what the core does not hold. Kept apart so the core stays readable for every older format.
#[derive(Serialize, Deserialize)]
struct SaveExt {
    settings: WorldSettings,
    /// Ids of the recipes in the order the save refers to them by index. A save loads under rules whose recipe
    /// list starts with these (rules may grow at the end, and recipes may be retuned, but not reordered).
    recipe_ids: Vec<String>,
    /// The world's own rules, if it has them (the final's design table writes them).
    custom_rules: Option<String>,
    /// Per building, in order: temperature and soil.
    buildings: Vec<(i16, u16)>,
    /// Per agent, in order: generations from the wild.
    generations: Vec<u8>,
    /// Per agent, in order: wear on its tools.
    wear: Vec<Vec<(ItemKind, u16)>>,
    /// Per agent, in order: food groups (grain, protein, fruit and greens).
    nutrition: Vec<[u16; 3]>,
    /// A world made in chunks: the chunks made, in order (replayed on load, so node ids match).
    chunks: Vec<(i32, i32)>,
    /// Per building, in order: which way it faces (quarter turns).
    facing: Vec<u8>,
    /// Tiles that burn or lie in ash: (tx, ty, burning, since, until).
    burn: Vec<(i32, i32, bool, u64, u64)>,
    /// Items beyond the first 128 that have been seen (bit = index - 128).
    seen_hi: u128,
    /// The tribe's journal and the goal for the next day.
    journal: crate::journal::Journal,
    /// Caves that have been changed: the mouth's node index, and the changed tiles (level, x, y, cell, ore swings left).
    caves: Vec<(u32, Vec<(u8, u16, u16, u8, u8)>)>,
    /// Per agent, in order: where it is underground, if it is.
    cave_agents: Vec<Option<SavedCaveV32>>,
}

#[derive(Serialize, Deserialize)]
struct SavedCaveV32 {
    node: u32,
    level: u8,
    x: i64,
    y: i64,
    light: u16,
    full: u16,
    dark: u16,
    cool: u16,
    leaving: bool,
}

impl SavedCaveV32 {
    fn natural_view(&self) -> Option<crate::CaveView> {
        (self.level > 4).then_some(crate::CaveView {
            x: self.x,
            y: self.y,
            z: i16::from(self.level) - 100,
            light: self.light,
            leaving: self.leaving,
        })
    }
}

/// The extension fields shared by format 29 and the new format.
#[derive(Serialize, Deserialize)]
struct CommonSaveExt {
    settings: WorldSettings,
    recipe_ids: Vec<String>,
    custom_rules: Option<String>,
    buildings: Vec<(i16, u16)>,
    generations: Vec<u8>,
    wear: Vec<Vec<(ItemKind, u16)>>,
    nutrition: Vec<[u16; 3]>,
    chunks: Vec<(i32, i32)>,
    facing: Vec<u8>,
    burn: Vec<(i32, i32, bool, u64, u64)>,
    seen_hi: u128,
    journal: crate::journal::Journal,
}

impl CommonSaveExt {
    fn upgrade(self) -> SaveExt {
        SaveExt { settings: self.settings, recipe_ids: self.recipe_ids, custom_rules: self.custom_rules, buildings: self.buildings, generations: self.generations, wear: self.wear, nutrition: self.nutrition, chunks: self.chunks, facing: self.facing, burn: self.burn, seen_hi: self.seen_hi, journal: self.journal, caves: Vec::new(), cave_agents: Vec::new() }
    }
}

#[derive(Deserialize)]
struct SaveDataV29 {
    core: SaveCore,
    air: Vec<crate::physics::Air>,
    bodies: Vec<crate::physics::Body>,
    ext: CommonSaveExt,
}

/// The extension block as formats 27 and 28 wrote it (no journal).
#[derive(Deserialize)]
struct SaveExtV28 {
    settings: WorldSettings,
    recipe_ids: Vec<String>,
    custom_rules: Option<String>,
    buildings: Vec<(i16, u16)>,
    generations: Vec<u8>,
    wear: Vec<Vec<(ItemKind, u16)>>,
    nutrition: Vec<[u16; 3]>,
    chunks: Vec<(i32, i32)>,
    facing: Vec<u8>,
    burn: Vec<(i32, i32, bool, u64, u64)>,
    seen_hi: u128,
}

impl SaveExtV28 {
    fn upgrade(self) -> SaveExt {
        SaveExt { settings: self.settings, recipe_ids: self.recipe_ids, custom_rules: self.custom_rules, buildings: self.buildings, generations: self.generations, wear: self.wear, nutrition: self.nutrition, chunks: self.chunks, facing: self.facing, burn: self.burn, seen_hi: self.seen_hi, journal: Default::default(), caves: Vec::new(), cave_agents: Vec::new() }
    }
}

#[derive(Deserialize)]
struct SaveDataV28 {
    core: SaveCore,
    air: Vec<crate::physics::Air>,
    bodies: Vec<crate::physics::Body>,
    ext: SaveExtV28,
}

/// The extension block as format 26 wrote it (no high item bits).
#[derive(Deserialize)]
struct SaveExtV26 {
    settings: WorldSettings,
    recipe_ids: Vec<String>,
    custom_rules: Option<String>,
    buildings: Vec<(i16, u16)>,
    generations: Vec<u8>,
    wear: Vec<Vec<(ItemKind, u16)>>,
    nutrition: Vec<[u16; 3]>,
    chunks: Vec<(i32, i32)>,
    facing: Vec<u8>,
    burn: Vec<(i32, i32, bool, u64, u64)>,
}

impl SaveExtV26 {
    fn upgrade(self) -> SaveExt {
        SaveExt { settings: self.settings, recipe_ids: self.recipe_ids, custom_rules: self.custom_rules, buildings: self.buildings, generations: self.generations, wear: self.wear, nutrition: self.nutrition, chunks: self.chunks, facing: self.facing, burn: self.burn, seen_hi: 0, journal: Default::default(), caves: Vec::new(), cave_agents: Vec::new() }
    }
}

#[derive(Deserialize)]
struct SaveDataV26 {
    core: SaveCore,
    air: Vec<crate::physics::Air>,
    bodies: Vec<crate::physics::Body>,
    ext: SaveExtV26,
}

/// The extension block as format 25 wrote it (no fire).
#[derive(Deserialize)]
struct SaveExtV25 {
    settings: WorldSettings,
    recipe_ids: Vec<String>,
    custom_rules: Option<String>,
    buildings: Vec<(i16, u16)>,
    generations: Vec<u8>,
    wear: Vec<Vec<(ItemKind, u16)>>,
    nutrition: Vec<[u16; 3]>,
    chunks: Vec<(i32, i32)>,
    facing: Vec<u8>,
}

impl SaveExtV25 {
    fn upgrade(self) -> SaveExt {
        SaveExt { settings: self.settings, recipe_ids: self.recipe_ids, custom_rules: self.custom_rules, buildings: self.buildings, generations: self.generations, wear: self.wear, nutrition: self.nutrition, chunks: self.chunks, facing: self.facing, burn: Vec::new(), seen_hi: 0, journal: Default::default(), caves: Vec::new(), cave_agents: Vec::new() }
    }
}

#[derive(Deserialize)]
struct SaveDataV25 {
    core: SaveCore,
    air: Vec<crate::physics::Air>,
    bodies: Vec<crate::physics::Body>,
    ext: SaveExtV25,
}

/// The extension block as format 24 wrote it (no facing).
#[derive(Deserialize)]
struct SaveExtV24 {
    settings: WorldSettings,
    recipe_ids: Vec<String>,
    custom_rules: Option<String>,
    buildings: Vec<(i16, u16)>,
    generations: Vec<u8>,
    wear: Vec<Vec<(ItemKind, u16)>>,
    nutrition: Vec<[u16; 3]>,
    chunks: Vec<(i32, i32)>,
}

impl SaveExtV24 {
    fn upgrade(self) -> SaveExt {
        SaveExt { settings: self.settings, recipe_ids: self.recipe_ids, custom_rules: self.custom_rules, buildings: self.buildings, generations: self.generations, wear: self.wear, nutrition: self.nutrition, chunks: self.chunks, facing: Vec::new(), burn: Vec::new(), seen_hi: 0, journal: Default::default(), caves: Vec::new(), cave_agents: Vec::new() }
    }
}

#[derive(Deserialize)]
struct SaveDataV24 {
    core: SaveCore,
    air: Vec<crate::physics::Air>,
    bodies: Vec<crate::physics::Body>,
    ext: SaveExtV24,
}

/// The extension block as format 23 wrote it (no chunk list).
#[derive(Deserialize)]
struct SaveExtV23 {
    settings: WorldSettings,
    recipe_ids: Vec<String>,
    custom_rules: Option<String>,
    buildings: Vec<(i16, u16)>,
    generations: Vec<u8>,
    wear: Vec<Vec<(ItemKind, u16)>>,
    nutrition: Vec<[u16; 3]>,
}

impl SaveExtV23 {
    fn upgrade(self) -> SaveExt {
        SaveExt { settings: self.settings, recipe_ids: self.recipe_ids, custom_rules: self.custom_rules, buildings: self.buildings, generations: self.generations, wear: self.wear, nutrition: self.nutrition, chunks: Vec::new(), facing: Vec::new(), burn: Vec::new(), seen_hi: 0, journal: Default::default(), caves: Vec::new(), cave_agents: Vec::new() }
    }
}

#[derive(Deserialize)]
struct SaveDataV23 {
    core: SaveCore,
    air: Vec<crate::physics::Air>,
    bodies: Vec<crate::physics::Body>,
    ext: SaveExtV23,
}

/// The extension block as format 22 wrote it (no food groups).
#[derive(Deserialize)]
struct SaveExtV22 {
    settings: WorldSettings,
    recipe_ids: Vec<String>,
    custom_rules: Option<String>,
    buildings: Vec<(i16, u16)>,
    generations: Vec<u8>,
    wear: Vec<Vec<(ItemKind, u16)>>,
}

impl SaveExtV22 {
    fn upgrade(self) -> SaveExt {
        SaveExt { settings: self.settings, recipe_ids: self.recipe_ids, custom_rules: self.custom_rules, buildings: self.buildings, generations: self.generations, wear: self.wear, nutrition: Vec::new(), chunks: Vec::new(), facing: Vec::new(), burn: Vec::new(), seen_hi: 0, journal: Default::default(), caves: Vec::new(), cave_agents: Vec::new() }
    }
}

#[derive(Deserialize)]
struct SaveDataV22 {
    core: SaveCore,
    air: Vec<crate::physics::Air>,
    bodies: Vec<crate::physics::Body>,
    ext: SaveExtV22,
}

/// The extension block as format 21 wrote it (no tool wear).
#[derive(Deserialize)]
struct SaveExtV21 {
    settings: WorldSettings,
    recipe_ids: Vec<String>,
    custom_rules: Option<String>,
    buildings: Vec<(i16, u16)>,
    generations: Vec<u8>,
}

impl SaveExtV21 {
    fn upgrade(self) -> SaveExt {
        SaveExt { settings: self.settings, recipe_ids: self.recipe_ids, custom_rules: self.custom_rules, buildings: self.buildings, generations: self.generations, wear: Vec::new(), nutrition: Vec::new(), chunks: Vec::new(), facing: Vec::new(), burn: Vec::new(), seen_hi: 0, journal: Default::default(), caves: Vec::new(), cave_agents: Vec::new() }
    }
}

#[derive(Deserialize)]
struct SaveDataV21 {
    core: SaveCore,
    air: Vec<crate::physics::Air>,
    bodies: Vec<crate::physics::Body>,
    ext: SaveExtV21,
}

impl SaveExt {
    /// What an older save is upgraded with: the forgiving setting and the 3-day seasons it was played with.
    fn upgraded() -> Self {
        Self {
            settings: WorldSettings { difficulty: Default::default(), season_days: crate::time::SEASON_DAYS as u8 },
            recipe_ids: Vec::new(),
            custom_rules: None,
            buildings: Vec::new(),
            generations: Vec::new(),
            wear: Vec::new(),
            nutrition: Vec::new(),
            chunks: Vec::new(),
            facing: Vec::new(),
            burn: Vec::new(),
            seen_hi: 0,
            journal: Default::default(),
            caves: Vec::new(),
            cave_agents: Vec::new(),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct SaveData {
    core: SaveCore,
    air: Vec<crate::physics::Air>,
    bodies: Vec<crate::physics::Body>,
    ext: SaveExt,
}

#[derive(Default, Serialize, Deserialize)]
struct NaturalCaveEdits {
    dug: Vec<crate::cave_terrain::CaveTile>,
    rubble: Vec<crate::cave_terrain::CaveTile>,
}

mod v33;

fn decode_with_caves(version: u32, payload: &[u8]) -> Result<(SaveData, NaturalCaveEdits), SaveError> {
    match version {
        FORMAT_VERSION | PRE_SLEEP_VERSION | LIMB_AID_VERSION | BODY_VERSION => {
            let (mut data, edits, rest) = v33::decode(payload)?;
            let (bodies, rest): (Vec<crate::body::BodyState>, _) = postcard::take_from_bytes(rest).map_err(|_| SaveError::Decode)?;
            if bodies.len() != data.core.agents.len() {
                return Err(SaveError::WorldMismatch);
            }
            for (a, body) in data.core.agents.iter_mut().zip(bodies) {
                a.body = body;
            }
            if version == FORMAT_VERSION {
                let sleeps: Vec<crate::sleep::SleepState> = postcard::from_bytes(rest).map_err(|_| SaveError::Decode)?;
                if sleeps.len() != data.core.agents.len() {
                    return Err(SaveError::WorldMismatch);
                }
                for (a, sleep) in data.core.agents.iter_mut().zip(sleeps) {
                    a.sleep = sleep;
                }
            }
            Ok((data, edits))
        }
        v33::VERSION => v33::decode(payload).map(|(data, edits, _)| (data, edits)),
        NATURAL_CAVE_VERSION => postcard::from_bytes(payload).map_err(|_| SaveError::Decode),
        PRE_RUBBLE_VERSION => {
            let (data, dug) = postcard::from_bytes(payload).map_err(|_| SaveError::Decode)?;
            Ok((data, NaturalCaveEdits { dug, rubble: Vec::new() }))
        }
        _ => decode(version, payload).map(|data| (data, NaturalCaveEdits::default())),
    }
}

fn checksum(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in data {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// What a save file says about itself, read without rebuilding the world (for slot lists).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SaveInfo {
    pub seed: u64,
    pub tick: u64,
    pub map_w: i32,
    pub map_h: i32,
    pub hardcore: bool,
    pub players: usize,
}

/// Validate a save's header and checksum and read its summary.
pub fn peek(bytes: &[u8]) -> Result<SaveInfo, SaveError> {
    if bytes.len() < HEADER_LEN {
        return Err(SaveError::TooShort);
    }
    if &bytes[..4] != MAGIC {
        return Err(SaveError::BadMagic);
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    if !readable(version) {
        return Err(SaveError::UnsupportedVersion(version));
    }
    let sum = u64::from_le_bytes(bytes[8..16].try_into().unwrap());
    let payload = &bytes[HEADER_LEN..];
    if checksum(payload) != sum {
        return Err(SaveError::ChecksumMismatch);
    }
    let data = decode_with_caves(version, payload)?.0.core;
    Ok(SaveInfo {
        seed: data.seed,
        tick: data.tick,
        map_w: data.map_w,
        map_h: data.map_h,
        hardcore: data.hardcore,
        players: data.agents.iter().filter(|a| a.kind == crate::agents::AgentKind::Human).count(),
    })
}

impl World {
    pub fn to_bytes(&self) -> Vec<u8> {
        let core = SaveCore {
            seed: self.seed,
            map_w: self.map.w,
            map_h: self.map.h,
            tick: self.tick,
            known: self.known,
            seen: self.seen,
            rules_checksum: rules().checksum,
            produced: self.produced,
            milestones: self.milestones,
            hardcore: self.hardcore,
            // only nodes that are not untouched: the rest regenerates from the seed
            node_changes: self
                .nodes
                .iter()
                .enumerate()
                .filter(|(_, n)| n.amount != n.kind.initial_amount())
                .map(|(i, n)| (i as u32, n.amount))
                .collect(),
            buildings: self.buildings.clone(),
            agents: self.agents.clone(),
            wild: self.wild.clone(),
            state_hash: self.hash(),
        };
        let ext = SaveExt {
            settings: self.settings,
            recipe_ids: self.rules().recipes.iter().map(|r| r.id.clone()).collect(),
            custom_rules: self.custom_rules.as_ref().map(|(t, _)| t.clone()),
            buildings: self.buildings.iter().map(|b| (b.temp, b.fertility)).collect(),
            generations: self.agents.iter().map(|a| a.generation).collect(),
            wear: self.agents.iter().map(|a| a.wear.clone()).collect(),
            nutrition: self.agents.iter().map(|a| a.nutrition).collect(),
            chunks: self.chunks_done.clone(),
            facing: self.buildings.iter().map(|b| b.facing).collect(),
            burn: self.burn.iter().map(|(&(tx, ty), b)| (tx, ty, b.fire, b.born, b.until)).collect(),
            seen_hi: self.seen_hi,
            journal: self.journal.clone(),
            caves: Vec::new(),
            cave_agents: Vec::new(),
        };
        let data = SaveData { core, air: self.air.clone(), bodies: self.bodies.clone(), ext };
        let mut payload = v33::encode(data, self).expect("serialize save");
        let bodies: Vec<_> = self.agents.iter().map(|a| &a.body).collect();
        payload.extend(postcard::to_allocvec(&bodies).expect("serialize bodies"));
        let sleeps: Vec<_> = self.agents.iter().map(|a| &a.sleep).collect();
        payload.extend(postcard::to_allocvec(&sleeps).expect("serialize sleep"));
        let mut out = Vec::with_capacity(HEADER_LEN + payload.len());
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
        out.extend_from_slice(&checksum(&payload).to_le_bytes());
        out.extend_from_slice(&payload);
        out
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<World, SaveError> {
        if bytes.len() < HEADER_LEN {
            return Err(SaveError::TooShort);
        }
        if &bytes[..4] != MAGIC {
            return Err(SaveError::BadMagic);
        }
        let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
        if !readable(version) {
            return Err(SaveError::UnsupportedVersion(version));
        }
        let sum = u64::from_le_bytes(bytes[8..16].try_into().unwrap());
        let payload = &bytes[HEADER_LEN..];
        if checksum(payload) != sum {
            return Err(SaveError::ChecksumMismatch);
        }
        let (SaveData { core: data, air, bodies, ext }, edits) = decode_with_caves(version, payload)?;
        // the save's recipe indexes must mean the same recipes: the rules it loads under (its own, or the base
        // rules) must start with the recipes it knew. Rules that only grew at the end, or retuned a recipe, are fine.
        // A save from an older format carries no list; its rules have only grown since, so it carries over.
        let own = match &ext.custom_rules {
            Some(text) => Some(crate::rules::Rules::parse(text).map_err(|_| SaveError::RulesMismatch)?),
            None => None,
        };
        let now = own.as_ref().unwrap_or_else(|| rules());
        let fits = ext.recipe_ids.len() <= now.recipes.len() && ext.recipe_ids.iter().zip(&now.recipes).all(|(a, b)| *a == b.id);
        if !fits {
            return Err(SaveError::RulesMismatch);
        }
        let _ = data.rules_checksum; // written for tools that read saves; the recipe list decides
        let ok_side = |s: i32| (crate::map::MIN_MAP_SIDE..=crate::map::MAX_MAP_SIDE).contains(&s);
        if !ok_side(data.map_w) || !ok_side(data.map_h) || data.map_w as i64 * data.map_h as i64 > crate::map::MAX_MAP_TILES {
            return Err(SaveError::WorldMismatch);
        }
        let mut w = World::for_loading(data.seed, data.map_w, data.map_h);
        if version < v33::VERSION && crate::map::has_natural_caves(data.seed) != matches!(version, NATURAL_CAVE_VERSION | PRE_RUBBLE_VERSION) {
            return Err(SaveError::WorldMismatch);
        }
        for tile in edits.dug {
            if !w.map.in_bounds(tile.x, tile.y) || !(-95..=70).contains(&tile.z) {
                return Err(SaveError::WorldMismatch);
            }
            w.load_cave_edit(tile);
        }
        for tile in edits.rubble {
            if !w.map.in_bounds(tile.x, tile.y) || !(-95..=70).contains(&tile.z)
                || !crate::cave_terrain::CaveNav::new(&w.map, &w.dug_cave).floor(tile)
            {
                return Err(SaveError::WorldMismatch);
            }
            w.load_cave_rubble(tile);
        }
        // a world made in chunks: make them again in the order they were made (animals come from the save)
        for &(cx, cy) in &ext.chunks {
            w.make_chunk(cx, cy, false);
        }
        for &(i, amount) in &data.node_changes {
            if i as usize >= w.nodes.len() {
                return Err(SaveError::WorldMismatch);
            }
            w.set_node_amount(i as usize, amount);
        }
        w.node_version += 1;
        w.tick = data.tick;
        w.known = data.known;
        w.seen = data.seen;
        w.seen_hi = ext.seen_hi;
        w.journal = ext.journal;
        w.journal_cursor = 0;
        w.produced = data.produced;
        w.milestones = data.milestones;
        w.hardcore = data.hardcore;
        w.buildings = data.buildings;
        w.agents = data.agents;
        w.wild = data.wild;
        w.air = air;
        w.bodies = bodies;
        w.settings = ext.settings;
        if let (Some(text), Some(parsed)) = (ext.custom_rules, own) {
            w.custom_rules = Some((text, std::sync::Arc::new(parsed)));
        }
        if !ext.buildings.is_empty() {
            if ext.buildings.len() != w.buildings.len() {
                return Err(SaveError::WorldMismatch);
            }
            for (b, &(temp, soil)) in w.buildings.iter_mut().zip(&ext.buildings) {
                b.temp = temp;
                b.fertility = soil;
            }
        }
        if ext.facing.len() == w.buildings.len() {
            for (b, &f) in w.buildings.iter_mut().zip(&ext.facing) {
                b.facing = f & 3;
            }
        }
        w.burn = ext.burn.iter().map(|&(tx, ty, fire, born, until)| ((tx, ty), crate::surface::Burn { fire, born, until })).collect();
        if !ext.nutrition.is_empty() {
            if ext.nutrition.len() != w.agents.len() {
                return Err(SaveError::WorldMismatch);
            }
            for (a, n) in w.agents.iter_mut().zip(ext.nutrition) {
                a.nutrition = n;
            }
        }
        if !ext.wear.is_empty() {
            if ext.wear.len() != w.agents.len() {
                return Err(SaveError::WorldMismatch);
            }
            for (a, wear) in w.agents.iter_mut().zip(ext.wear) {
                a.wear = wear;
            }
        }
        if !ext.generations.is_empty() {
            if ext.generations.len() != w.agents.len() {
                return Err(SaveError::WorldMismatch);
            }
            for (a, &g) in w.agents.iter_mut().zip(&ext.generations) {
                a.generation = g;
            }
        }
        for a in w.agents.iter_mut() {
            if version < v33::VERSION {
                a.z = w.air.iter().find(|f| f.agent == a.id).map_or_else(
                    || i64::from(crate::map::elevation_at_mm(w.seed, a.x, a.y)),
                    |f| f.z.div_euclid(crate::physics::Q),
                );
            }
        }
        if !ext.cave_agents.is_empty() {
            if ext.cave_agents.len() != w.agents.len() {
                return Err(SaveError::WorldMismatch);
            }
            for (i, c) in ext.cave_agents.iter().enumerate() {
                if let Some(c) = c.as_ref().and_then(SavedCaveV32::natural_view) {
                    let tile = c.natural_tile();
                    let valid = crate::map::has_natural_caves(w.seed) && !w.natural_cave_rubble_at(tile)
                        && crate::cave_terrain::CaveNav::new(&w.map, &w.dug_cave).floor(tile);
                    if !valid {
                        if version >= v33::VERSION {
                            return Err(SaveError::WorldMismatch);
                        }
                        w.agents[i].task = crate::world::Task::Idle;
                        w.agents[i].path.clear();
                        continue;
                    }
                    w.agents[i].set_cave_view(c);
                } else if c.is_some() {
                    let a = &mut w.agents[i];
                    a.task = crate::world::Task::Idle;
                    a.path.clear();
                }
            }
        }
        if version >= v33::VERSION {
            let mut nav = crate::cave_terrain::CaveNav::new(&w.map, &w.dug_cave).with_rubble(&w.cave_rubble);
            for a in &w.agents {
                if let Some(c) = a.cave_view() && (!crate::map::has_natural_caves(w.seed)
                    || w.natural_cave_rubble_at(c.natural_tile()) || !nav.floor(c.natural_tile())) {
                    return Err(SaveError::WorldMismatch);
                }
            }
        }
        // the hash covers every item slot and every falling thing, so an upgraded save cannot match the one it was
        // written with
        if version == FORMAT_VERSION && w.hash() != data.state_hash {
            return Err(SaveError::HashMismatch);
        }
        Ok(w)
    }
}

/// The same world as format 33 wrote it: no bodies after the payload.
#[cfg(test)]
pub(crate) fn format_33_for_tests(world: &World) -> Vec<u8> {
    let bytes = world.to_bytes();
    let (_, _, rest) = v33::decode(&bytes[HEADER_LEN..]).unwrap();
    let payload = &bytes[HEADER_LEN..bytes.len() - rest.len()];
    let mut out = MAGIC.to_vec();
    out.extend_from_slice(&v33::VERSION.to_le_bytes());
    out.extend_from_slice(&checksum(payload).to_le_bytes());
    out.extend_from_slice(payload);
    out
}

/// Formats before 37 know nothing of sleep: the loaded world has everyone rested, and is otherwise the same.
#[cfg(test)]
pub(crate) fn assert_same_but_rested(loaded: &mut World, w: &World) {
    assert!(loaded.agents.iter().all(|a| a.sleep == Default::default()));
    for (a, b) in loaded.agents.iter_mut().zip(&w.agents) {
        a.sleep = b.sleep.clone();
    }
    assert_eq!(loaded.hash(), w.hash());
    for a in &mut loaded.agents {
        a.sleep = Default::default();
    }
}

#[cfg(test)]
pub(crate) fn format_28_for_tests(world: &World) -> Vec<u8> {
    let bytes = world.to_bytes();
    let (data, _) = decode_with_caves(FORMAT_VERSION, &bytes[HEADER_LEN..]).unwrap();
    let ext = data.ext;
    let payload = postcard::to_allocvec(&(
        data.core, data.air, data.bodies,
        (ext.settings, ext.recipe_ids, ext.custom_rules, ext.buildings, ext.generations,
            ext.wear, ext.nutrition, ext.chunks, ext.facing, ext.burn, ext.seen_hi),
    )).unwrap();
    let mut out = Vec::new();
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&PRE_JOURNAL_VERSION.to_le_bytes());
    out.extend_from_slice(&checksum(&payload).to_le_bytes());
    out.extend_from_slice(&payload);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buildings::{Building, BuildingKind};
    use crate::command::{Command, CommandKind, NodeId};
    use crate::map::{ItemKind, NodeKind};

    fn played_world() -> World {
        let mut w = World::new(7);
        let (sx, sy) = w.spawn_mm;
        let a = w.spawn_agent(sx, sy);
        let tree = NodeId(w.nodes.iter().position(|n| n.kind == NodeKind::Tree).unwrap() as u32);
        w.hardcore = true;
        w.step(&[Command { agent: a, kind: CommandKind::Gather { node: tree } }]);
        for _ in 0..4000 {
            w.step(&[]);
        }
        w.agents[0].inventory.counts[ItemKind::Wood as usize] = 3;
        w.step(&[]); // discovery happens at end of step
        let (x, y) = (w.agents[0].x + 3000, w.agents[0].y);
        w.step(&[Command { agent: a, kind: CommandKind::Build { kind: BuildingKind::Campfire, x, y } }]);
        for _ in 0..50 {
            w.step(&[]);
        }
        // M5 state: a depot with goods, a worker on a route, a kiln with auto + buffered input, wild animals
        let (dx, dy) = (w.agents[0].x - 3000, w.agents[0].y);
        w.buildings.push(Building { output: [3; ItemKind::COUNT], ..Building::new(BuildingKind::Depot, dx, dy) });
        let bot = w.spawn_worker(crate::agents::AgentKind::Bot, dx, dy);
        let route = vec![
            crate::agents::RouteStep::Deposit { building: 1 },
            crate::agents::RouteStep::Wait { ticks: 40 },
        ];
        w.step(&[Command { agent: a, kind: CommandKind::SetRoute { worker: bot, route } }]);
        for _ in 0..100 {
            w.step(&[]);
        }
        w
    }

    #[test]
    fn roundtrip_and_continue_identically() {
        let mut a = played_world();
        let mut b = World::from_bytes(&a.to_bytes()).expect("load");
        assert_eq!(a.hash(), b.hash());
        assert!(b.hardcore && !b.buildings.is_empty());
        assert_eq!(b.agents.len(), 2);
        assert_eq!(b.agents[1].route.len(), 2);
        assert_eq!(b.wild.len(), a.wild.len());
        for _ in 0..3000 {
            a.step(&[]);
            b.step(&[]);
        }
        assert_eq!(a.hash(), b.hash());
    }

    #[test]
    fn depleted_nodes_stay_depleted() {
        let mut w = played_world();
        let i = w.nodes.iter().position(|n| n.amount == 0);
        // force one node depleted
        let idx = i.unwrap_or(0);
        let (tx, ty) = (w.nodes[idx].tx, w.nodes[idx].ty);
        w.set_node_amount(idx, 0);
        let b = World::from_bytes(&w.to_bytes()).unwrap();
        assert!(b.node_at(tx, ty).is_none());
    }

    #[test]
    fn rejects_corrupt_and_foreign_data() {
        let good = played_world().to_bytes();
        assert_eq!(World::from_bytes(&good[..5]).err(), Some(SaveError::TooShort));
        let mut bad = good.clone();
        bad[0] = b'X';
        assert_eq!(World::from_bytes(&bad).err(), Some(SaveError::BadMagic));
        let mut bad = good.clone();
        bad[4] = 99;
        assert_eq!(World::from_bytes(&bad).err(), Some(SaveError::UnsupportedVersion(99)));
        let mut bad = good.clone();
        let last = bad.len() - 1;
        bad[last] ^= 0xFF;
        assert_eq!(World::from_bytes(&bad).err(), Some(SaveError::ChecksumMismatch));
    }

    /// Wrap a payload in a header of the given version.
    fn framed(version: u32, payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&version.to_le_bytes());
        out.extend_from_slice(&checksum(payload).to_le_bytes());
        out.extend_from_slice(payload);
        out
    }

    fn payload_of(bytes: &[u8]) -> SaveData {
        decode_with_caves(FORMAT_VERSION, &bytes[HEADER_LEN..]).expect("decode").0
    }

    #[test]
    fn settings_soil_heat_generations_and_own_rules_survive_a_save() {
        let mut w = played_world();
        w.settings = WorldSettings { difficulty: crate::world::Difficulty::Realistic, season_days: 9 };
        w.buildings[0].temp = 640;
        w.buildings[0].fertility = 720;
        w.buildings[0].facing = 3;
        w.agents[1].generation = 4;
        let own = format!("{}\n[[recipe]]\nid = \"own_test\"\nname = \"Deneme\"\ninputs = [{{ item = \"stone\", n = 1 }}]\noutputs = [{{ item = \"stone\", n = 1 }}]\nticks = 0\ndiscovery = \"sharp_stone\"\n", crate::rules::Rules::base_text());
        w.set_custom_rules(own).expect("own rules parse");
        let b = World::from_bytes(&w.to_bytes()).expect("load");
        assert_eq!(b.settings, w.settings);
        assert_eq!((b.buildings[0].temp, b.buildings[0].fertility, b.agents[1].generation), (640, 720, 4));
        assert_eq!(b.buildings[0].facing, 3, "a turned building stays turned");
        assert_eq!(b.rules().recipes.len(), rules().recipes.len() + 1, "the world keeps its own rules");
        assert_eq!(b.hash(), w.hash());
    }

    /// A format-20 save (no extension block) loads: forgiving, the 3-day seasons it was played with, full soil.
    #[test]
    fn a_format_20_save_is_upgraded() {
        let w = played_world();
        let d = payload_of(&w.to_bytes());
        let old = postcard::to_allocvec(&(&d.core, &d.air, &d.bodies)).unwrap();
        let b = World::from_bytes(&framed(PRE_EXT_VERSION, &old)).expect("format 20 loads");
        assert_eq!(b.settings.season_days as u64, crate::time::SEASON_DAYS);
        assert_eq!(b.settings.difficulty, crate::world::Difficulty::Forgiving);
        assert!(b.buildings.iter().all(|x| x.fertility == 1000));
        assert_eq!(b.agents.len(), w.agents.len());
    }

    /// A format-21 save (no tool wear) loads with every tool unworn.
    #[test]
    fn a_format_21_save_is_upgraded() {
        let mut w = played_world();
        w.settings.season_days = 9;
        let d = payload_of(&w.to_bytes());
        let e = &d.ext;
        let old = postcard::to_allocvec(&(&d.core, &d.air, &d.bodies, (&e.settings, &e.recipe_ids, &e.custom_rules, &e.buildings, &e.generations))).unwrap();
        let b = World::from_bytes(&framed(PRE_WEAR_VERSION, &old)).expect("format 21 loads");
        assert_eq!(b.settings.season_days, 9);
        assert!(b.agents.iter().all(|a| a.wear.is_empty()));
    }

    /// A format-25 save (no fire) loads with nothing burnt; and burnt ground survives a save.
    #[test]
    fn a_format_25_save_is_upgraded_and_ash_survives_a_save() {
        let w = played_world();
        let d = payload_of(&w.to_bytes());
        let e = &d.ext;
        let old = postcard::to_allocvec(&(&d.core, &d.air, &d.bodies, (&e.settings, &e.recipe_ids, &e.custom_rules, &e.buildings, &e.generations, &e.wear, &e.nutrition, &e.chunks, &e.facing))).unwrap();
        let mut b = World::from_bytes(&framed(PRE_BURN_VERSION, &old)).expect("format 25 loads");
        assert_same_but_rested(&mut b, &w);
        assert!(b.burn.is_empty());
        let mut w = played_world();
        w.burn.insert((5, 7), crate::surface::Burn { fire: true, born: 10, until: 500 });
        w.burn.insert((6, 7), crate::surface::Burn { fire: false, born: 10, until: 90_000 });
        let b = World::from_bytes(&w.to_bytes()).expect("load");
        assert_eq!(b.burn, w.burn);
        assert_eq!(b.hash(), w.hash());
    }

    /// A format-26 save (items fit in 128 bits) loads as it was; items beyond the 128th that have been seen survive a save.
    #[test]
    fn a_format_26_save_is_upgraded_and_late_items_stay_seen() {
        let w = played_world();
        let d = payload_of(&w.to_bytes());
        let e = &d.ext;
        let old = postcard::to_allocvec(&(&d.core, &d.air, &d.bodies, (&e.settings, &e.recipe_ids, &e.custom_rules, &e.buildings, &e.generations, &e.wear, &e.nutrition, &e.chunks, &e.facing, &e.burn))).unwrap();
        let mut b = World::from_bytes(&framed(PRE_INDUSTRY_VERSION, &old)).expect("format 26 loads");
        assert_same_but_rested(&mut b, &w);
        let mut w = played_world();
        let late = ItemKind::ALL[128];
        assert!(!w.has_seen(late));
        w.mark_seen(late);
        w.mark_seen(ItemKind::Beam);
        w.buildings.push(crate::buildings::Building::new(crate::buildings::BuildingKind::Boiler, 5_000, 5_000));
        w.buildings.push(crate::buildings::Building::new(crate::buildings::BuildingKind::Lathe, 9_000, 5_000));
        let b = World::from_bytes(&w.to_bytes()).expect("load");
        assert!(b.has_seen(late) && b.has_seen(ItemKind::Beam));
        assert_eq!(b.hash(), w.hash());
        assert_eq!(b.buildings.len(), w.buildings.len());
    }

    #[test]
    fn a_natural_cave_format_31_save_is_upgraded() {
        let w = World::with_size(crate::map::tag_seed_natural(42, 256), 256, 256);
        let bytes = w.to_bytes();
        let (data, edits) = decode_with_caves(FORMAT_VERSION, &bytes[HEADER_LEN..]).unwrap();
        let old = postcard::to_allocvec(&(&data, &edits.dug)).unwrap();
        let loaded = World::from_bytes(&framed(PRE_RUBBLE_VERSION, &old)).unwrap();
        assert_eq!(loaded.hash(), w.hash());
        assert!(loaded.cave_rubble.is_empty());
    }

    /// A format-24 save (no building facing) loads with everything facing the same way.
    #[test]
    fn a_format_24_save_is_upgraded() {
        let w = played_world();
        let d = payload_of(&w.to_bytes());
        let e = &d.ext;
        let old = postcard::to_allocvec(&(&d.core, &d.air, &d.bodies, (&e.settings, &e.recipe_ids, &e.custom_rules, &e.buildings, &e.generations, &e.wear, &e.nutrition, &e.chunks))).unwrap();
        let mut b = World::from_bytes(&framed(PRE_FACING_VERSION, &old)).expect("format 24 loads");
        assert_same_but_rested(&mut b, &w);
    }

    /// A format-23 save (no chunk list) loads as it was.
    #[test]
    fn a_format_23_save_is_upgraded() {
        let w = played_world();
        let d = payload_of(&w.to_bytes());
        let e = &d.ext;
        let old = postcard::to_allocvec(&(&d.core, &d.air, &d.bodies, (&e.settings, &e.recipe_ids, &e.custom_rules, &e.buildings, &e.generations, &e.wear, &e.nutrition))).unwrap();
        let mut b = World::from_bytes(&framed(PRE_CHUNK_VERSION, &old)).expect("format 23 loads");
        assert_same_but_rested(&mut b, &w);
    }

    /// A format-22 save (no food groups) loads with everyone half fed.
    #[test]
    fn a_format_22_save_is_upgraded() {
        let w = played_world();
        let d = payload_of(&w.to_bytes());
        let e = &d.ext;
        let old = postcard::to_allocvec(&(&d.core, &d.air, &d.bodies, (&e.settings, &e.recipe_ids, &e.custom_rules, &e.buildings, &e.generations, &e.wear))).unwrap();
        let b = World::from_bytes(&framed(PRE_NUTRITION_VERSION, &old)).expect("format 22 loads");
        assert!(b.agents.iter().all(|a| a.nutrition == [600; 3]));
    }

    #[test]
    fn a_format_29_save_is_upgraded() {
        let w = played_world();
        let d = payload_of(&w.to_bytes());
        let e = &d.ext;
        let old = postcard::to_allocvec(&(&d.core, &d.air, &d.bodies, (&e.settings, &e.recipe_ids, &e.custom_rules, &e.buildings, &e.generations, &e.wear, &e.nutrition, &e.chunks, &e.facing, &e.burn, &e.seen_hi, &e.journal))).unwrap();
        let mut b = World::from_bytes(&framed(PRE_CAVE_VERSION, &old)).expect("format 29 loads");
        assert_same_but_rested(&mut b, &w);
        assert!(b.agents[0].cave_view().is_none());
        assert_eq!(b.agents.len(), w.agents.len());
    }

    #[test]
    fn legacy_chambers_are_discarded_on_load() {
        let w = played_world();
        let expected = w.agents[0].position();
        let mut data = payload_of(&w.to_bytes());
        data.ext.caves.push((1, vec![(1, 5, 7, 1, 0)]));
        data.ext.cave_agents.resize_with(data.core.agents.len(), || None);
        data.ext.cave_agents[0] = Some(SavedCaveV32 {
            node: 1, level: 1, x: 5_500, y: 7_500, light: 50, full: 100, dark: 0, cool: 0, leaving: false,
        });
        let old = postcard::to_allocvec(&data).unwrap();
        let loaded = World::from_bytes(&framed(LEGACY_CAVE_VERSION, &old)).unwrap();
        assert_eq!(loaded.agents[0].position().x_mm, expected.x_mm);
        assert_eq!(loaded.agents[0].position().y_mm, expected.y_mm);
        assert!(loaded.agents[0].cave_view().is_none());
        assert!(loaded.dug_cave.is_empty());
        assert_eq!(World::from_bytes(&loaded.to_bytes()).unwrap().hash(), loaded.hash());
    }

    /// Rules may grow at the end: a save that knew fewer recipes loads; one whose recipes are not a prefix of the
    /// rules (reordered, or from rules this build does not have) is refused.
    #[test]
    fn rules_that_only_grew_still_load_old_saves() {
        let w = played_world();
        let mut d = payload_of(&w.to_bytes());
        d.ext.recipe_ids.truncate(5);
        d.core.state_hash = w.hash();
        let shorter = postcard::to_allocvec(&d).unwrap();
        assert!(World::from_bytes(&framed(LEGACY_CAVE_VERSION, &shorter)).is_ok(), "a save from before the last recipes were added");
        let mut d = payload_of(&w.to_bytes());
        d.ext.recipe_ids.swap(0, 1);
        let reordered = postcard::to_allocvec(&d).unwrap();
        assert_eq!(World::from_bytes(&framed(LEGACY_CAVE_VERSION, &reordered)).err(), Some(SaveError::RulesMismatch));
        let mut d = payload_of(&w.to_bytes());
        d.ext.recipe_ids.push("from_the_future".into());
        let future = postcard::to_allocvec(&d).unwrap();
        assert_eq!(World::from_bytes(&framed(LEGACY_CAVE_VERSION, &future)).err(), Some(SaveError::RulesMismatch));
    }
}
