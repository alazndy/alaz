use crate::agents::{AgentKind, RouteStep};
use crate::body::{BodyPart, Cause};
use crate::buildings::{Requirement, Building, BuildingKind, Job};
use crate::rng::hash2;
use crate::command::{AgentId, Command, CommandKind, NodeId};
use crate::nav::{advance, walk_free, Free, Nav, Obstacles, Step, PATHS_PER_TICK};
use crate::map::{ItemKind, Map, NodeKind, Terrain, MAP_H, MAP_W, MAX_MAP_SIDE, MIN_MAP_SIDE, TILE_MM};
use crate::rules::ItemCount;
use crate::time::{ambient_x10, TICKS_PER_DAY};
use crate::wildlife::{self, Wild, WildSpecies};
use crate::physics::{steepest_drop, LOOSE_ROCK_DROP_MM};

/// Ticks to harvest one unit (1.5 s); halved for trees with an axe.
pub(crate) const GATHER_TICKS: u32 = 90;
/// Score at which perception is complete (see `perception_permille`).
const PERCEPTION_FULL_SCORE: u32 = 50;
/// Permille thresholds of the perception levels 0..=5.
pub const PERCEPTION_STEPS: [u32; 6] = [0, 80, 220, 420, 640, 860];
/// Reach to a node center in mm.
const REACH_MM: i64 = 1500;
/// Carrying capacity of a person (other kinds: `AgentKind::capacity`).
pub const INVENTORY_CAPACITY: u16 = 40;
/// Extra room a woven bag gives a person.
pub const BAG_EXTRA: u16 = 15;
/// Extra room a leather pack gives a person.
pub const LEATHER_PACK_EXTRA: u16 = 30;
/// Extra room a frame pack gives a person.
pub const FRAME_PACK_EXTRA: u16 = 50;
/// Animals within this distance of a pen's centre are in it.
pub const PEN_RADIUS_MM: i64 = 3_500;
/// Extra load an ox or a horse pulls in a cart.
pub const CART_EXTRA: u16 = 60;

/// An ox or a horse with a plough hitched, standing at the field at (x, y): the field is ploughed.
pub fn plow_team_at(agents: &[Agent], x: i64, y: i64) -> bool {
    agents.iter().any(|a| matches!(a.kind, AgentKind::Ox | AgentKind::Horse) && a.inventory.get(ItemKind::Plow) > 0 && dist2(a.x, a.y, x, y) <= PEN_RADIUS_MM * PEN_RADIUS_MM)
}

/// Whether two animals of `kind` stand in the pen at (x, y): breeding needs a pair.
pub fn pair_in_pen(agents: &[Agent], kind: AgentKind, x: i64, y: i64) -> bool {
    agents.iter().filter(|a| a.kind == kind && dist2(a.x, a.y, x, y) <= PEN_RADIUS_MM * PEN_RADIUS_MM).count() >= 2
}
/// Wildlife is simulated only within this many chunks (of 16 tiles) of a person or worker.
const ACTIVE_CHUNKS: i32 = 5;
const CHUNK_MM: i64 = 16 * TILE_MM;

fn chunk_of(x: i64, y: i64) -> (i32, i32) {
    (x.div_euclid(CHUNK_MM) as i32, y.div_euclid(CHUNK_MM) as i32)
}

/// Wild animals bucketed by chunk. Derived data (never saved or hashed): it is rebuilt whenever the
/// animal list changes length, and kept current as animals cross chunk borders.
#[derive(Default, Clone, Debug)]
pub(crate) struct WildIndex {
    len: usize,
    buckets: std::collections::HashMap<(i32, i32), Vec<u32>>,
}

impl WildIndex {
    fn rebuild(&mut self, wild: &[Wild]) {
        self.buckets.clear();
        for (i, w) in wild.iter().enumerate() {
            self.buckets.entry(chunk_of(w.x, w.y)).or_default().push(i as u32);
        }
        self.len = wild.len();
    }

    fn moved(&mut self, wi: u32, from: (i32, i32), to: (i32, i32)) {
        if let Some(b) = self.buckets.get_mut(&from) {
            b.retain(|&i| i != wi);
        }
        self.buckets.entry(to).or_default().push(wi);
    }
}

/// A node's share of `World::node_acc`: nothing while it is untouched, so a fresh world digests to 0.
fn node_contrib(index: u32, n: &Node) -> u64 {
    if n.amount == n.kind.initial_amount() {
        return 0;
    }
    let mut z = (index as u64) << 16 | n.amount as u64;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    z ^ (z >> 31)
}

/// Start index of every row in the row-major node list (length h + 1).
/// Nodes by chunk: for each chunk, the indexes of its nodes sorted by (row, column).
pub(crate) type NodeChunks = std::collections::BTreeMap<(i32, i32), Vec<u32>>;

/// Visit only the perimeter, in the same row order as a filled square.
fn square_ring(r: i32) -> impl Iterator<Item = (i32, i32)> {
    (-r..=r).flat_map(move |dy| {
        let step = if dy.abs() == r { 1 } else { 2 * r };
        (-r..=r).step_by(step as usize).map(move |dx| (dx, dy))
    })
}

fn node_chunk(tx: i32, ty: i32) -> (i32, i32) {
    (tx.div_euclid(crate::map::CHUNK), ty.div_euclid(crate::map::CHUNK))
}

pub(crate) fn index_nodes(nodes: &[Node]) -> NodeChunks {
    let mut chunks = NodeChunks::new();
    for (i, n) in nodes.iter().enumerate() {
        chunks.entry(node_chunk(n.tx, n.ty)).or_default().push(i as u32);
    }
    for v in chunks.values_mut() {
        v.sort_by_key(|&i| (nodes[i as usize].ty, nodes[i as usize].tx));
    }
    chunks
}

/// Index of the node on a tile (live or depleted), by binary search inside its chunk.
pub(crate) fn find_node(nodes: &[Node], chunks: &NodeChunks, tx: i32, ty: i32) -> Option<u32> {
    let v = chunks.get(&node_chunk(tx, ty))?;
    v.binary_search_by_key(&(ty, tx), |&i| (nodes[i as usize].ty, nodes[i as usize].tx)).ok().map(|k| v[k])
}

pub const MAX_STAT: i32 = 10_000;
const BERRY_FOOD: i32 = 1800;
const DRINK_PER_TICK: i32 = 40;
const TICKS_PER_SECOND_U64: u64 = crate::time::TICKS_PER_SECOND;
/// What a pot of water quenches: about a third of a full thirst bar.
const WATER_POT_DRINK: i32 = 3_500;
const FIRE_FUEL_START: u32 = 20_000;
const FIRE_FUEL_PER_WOOD: u32 = 6_000;
pub const FIRE_FUEL_MAX: u32 = 40_000;
pub(crate) const FIRE_WARM_RADIUS_MM: i64 = 3_500;
/// Roof warmth radius beyond the shelter footprint, and the warmth floor it guarantees.
pub(crate) const SHELTER_EXTRA_MM: i64 = 1_200;
pub(crate) const SHELTER_WARMTH_FLOOR: i32 = 6_500;
/// How close the agent must be to use a building / how far it can place one.
pub const USE_RADIUS_MM: i64 = 3_000;
pub const BUILD_RADIUS_MM: i64 = 8_000;
/// Per-item cap of a station's input buffer.
pub const STATION_INPUT_CAP: u16 = 60;
/// Soil strength (permille) a dressing of fertiliser gives a field: above the ordinary 1000, so the next crop is half as big again.
pub const FERTILIZED_SOIL: u16 = 1500;
/// What an accumulator holds (seconds it can keep the grid live alone), and what it takes on each second a dynamo feeds it.
pub const ACCUMULATOR_CAP: u32 = 1_200;
const ACCUMULATOR_CHARGE: u32 = 4;
/// How far a railway's wagon runs from one track to another (mm), and its trip time: a base plus a second per ten metres.
pub const RAIL_RANGE_MM: i64 = 160_000;
const RAIL_TRIP_BASE_S: u64 = 8;
/// How far a radio carries news (mm).
pub const RADIO_RANGE_MM: i64 = 400_000;
/// How far a robot reaches round it, to pull goods from other machines and push goods to them (mm).
const ROBOT_REACH_MM: i64 = 6_000;
/// How far a crane reaches from its mast (mm): heavy buildings put up within it cost a quarter less.
pub const CRANE_REACH_MM: i64 = 10_000;

/// Spear reach, time to land the throw, and how long a chase may last before the prey escapes.
const SPEAR_RANGE_MM: i64 = 3_500;
const HUNT_TICKS: u32 = 20;
const HUNT_GIVE_UP_TICKS: u32 = 1_800;
/// Food values (out of 10000) and the health cost of eating raw meat.
const RAW_MEAT_FOOD: i32 = 1_500;
const COOKED_MEAT_FOOD: i32 = 4_500;
/// A loaf fills more than meat and keeps without making anyone sick.
const BREAD_FOOD: i32 = 5_000;
/// A bowl of hot lentil soup.
const SOUP_FOOD: i32 = 4_000;
/// Food values of what is dried, smoked or pounded to keep.
const DRIED_BERRIES_FOOD: i32 = 2_200;
const JERKY_FOOD: i32 = 3_400;
const SMOKED_MEAT_FOOD: i32 = 4_800;
const SMOKED_FISH_FOOD: i32 = 3_800;
const BULGUR_FOOD: i32 = 5_200;
/// Raw meat makes you sick for this long; wolves bite for this much and make you bleed.
const RAW_MEAT_SICK_TICKS: i32 = 5_400;
const WOLF_AGGRO_MM: i64 = 9_000;
const WOLF_DAY_AGGRO_MM: i64 = 3_500;
const WOLF_STEP_MM: i64 = 20;
const WOLF_BITE_RANGE_MM: i64 = 1_400;
const WOLF_BITE_EVERY: u64 = 150;
const WOLF_BITE_DAMAGE: i32 = 1_200;
const WOLF_BITE_BLEED: i32 = 1_800;
/// One cast of a line or a spear's wait at the water: three seconds.
const FISH_CAST_TICKS: u32 = 180;
/// How long a wolf draws off after a bite (6 s): time to run, to the fire or away.
const WOLF_DRAW_OFF_TICKS: i32 = 360;
const FIRE_SCARE_MM: i64 = 7_000;
/// A free dog starts after its person once they are this far.
const DOG_FOLLOW_MM: i64 = 8_000;
/// A craft minigame left alone this long is abandoned (nothing is lost, inputs are only taken at the end).
const CRAFT_IDLE_LIMIT: u16 = 3600;
/// Luck: a good craft may turn out fine, a failed one may be saved.
const LUCK_UPGRADE_PERCENT: u64 = 25;
const LUCK_RESCUE_PERCENT: u64 = 20;
const TAME_TICKS: u32 = 120;
const TAME_GAIN: i32 = 34;
const TAME_RANGE_MM: i64 = 1_500;
/// Workers top up from a depot below this upkeep level, within this distance.
const WORKER_FEED_BELOW: i32 = 4_000;
const DEPOT_FEED_RADIUS_MM: i64 = 6_000;
const MAX_ROUTE_STEPS: usize = 32;
const ROUTE_HARVEST_TRIES: u8 = 12;
const ROUTE_WALK_TRIES: u8 = 3;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Inventory {
    #[serde(with = "crate::items_serde")]
    pub counts: [u16; ItemKind::COUNT],
}

impl Default for Inventory {
    fn default() -> Self {
        Inventory { counts: [0; ItemKind::COUNT] }
    }
}

impl Inventory {
    /// What the clothes carried do for the wearer.
    pub fn gear(&self) -> crate::rules::Gear {
        crate::rules::Gear::of(|k| self.get(k) > 0)
    }

    pub fn total(&self) -> u16 {
        self.counts.iter().sum()
    }
    pub fn get(&self, k: ItemKind) -> u16 {
        self.counts[k as usize]
    }
    /// What weighs on the pack: everything but tools, which hang on the belt or are in the hand.
    pub fn load(&self) -> u16 {
        ItemKind::ALL.iter().filter(|k| !k.is_tool()).map(|k| self.counts[*k as usize]).sum()
    }
    pub fn is_full(&self, capacity: u16) -> bool {
        self.load() >= capacity
    }
    pub fn has(&self, items: &[ItemCount]) -> bool {
        items.iter().all(|c| self.get(c.item) >= c.n)
    }
    fn take(&mut self, items: &[ItemCount]) {
        for c in items {
            self.counts[c.item as usize] -= c.n;
        }
    }
    fn give(&mut self, items: &[ItemCount]) {
        for c in items {
            self.counts[c.item as usize] += c.n;
        }
    }
}

pub const SPRINT_MIN_START: i32 = 1_500;
const SPRINT_DRAIN: i32 = 8;
const SPRINT_REGEN: i32 = 5;
/// The same after a day without sleep.
const TIRED_REGEN: i32 = 3;
pub const BREAK_TICKS: i32 = 7_200;
const INFECTION_PCT: u64 = 35;
/// How often machine hazards are rolled: a minute of play.
const HAZARD_EVERY: u64 = 60 * crate::time::TICKS_PER_SECOND;
/// Heatstroke: this warm (tenths of a degree) or warmer, with less water than this.
const HEAT_AMBIENT_X10: i32 = 250;
const HEAT_THIRST: i32 = 2_000;
mod cave_play;
mod cave_natural;
pub use cave_play::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Task {
    Idle,
    Move { x: i64, y: i64 },
    Gather { node: NodeId, progress: u32 },
    Drink { tx: i32, ty: i32 },
    Tame { wild: u32, progress: u32 },
    Hunt { wild: u32, progress: u32, chase: u32 },
    /// Playing a craft minigame: strikes landed so far, how many hit, ticks since the last strike.
    /// `salt` varies the target positions between crafts.
    /// `stack`/`n`: the pieces placed so far in a stacking step (centres in cm).
    Craft { recipe: u16, step: u8, done: u8, hits: u8, idle: u16, salt: u16, score: u16, stack: [(i8, u8); 8], n: u8 },
    /// Walking straight the way the keys push (no route planning, and over an edge if there is one).
    Walk { x: i64, y: i64 },
    /// Breaking up a felled trunk on the ground (a body id); `progress` ticks into the current blow.
    Split { body: u32, progress: u32 },
    /// Picking up a piece from the ground (a body id).
    Pick { body: u32, progress: u32 },
    /// Fishing the water at (tx, ty): ticks spent on the current cast.
    Fish { tx: i32, ty: i32, progress: u32 },
    /// In a cave: digging the wall on tile (tx, ty); ticks spent on the current swing.
    Dig { tx: i32, ty: i32, progress: u32 },
}

/// Felling a standing tree takes this many rounds of chopping; it gives no wood itself. The wood is in the trunk.
const FELL_CUTS: u16 = 3;
/// Most pieces one `Drop` puts on the ground: a whole pack (40) goes in one command.
pub const MAX_DROP: u16 = 100;
/// A blow that breaks a piece off a lying trunk takes this share (percent) of a chopping round.
const SPLIT_SHARE: u32 = 45;
/// Ticks to stoop and pick up a piece, how close you must be, and how far around you look for the next one (mm).
pub const PICK_TICKS: u32 = 20;
const PICK_REACH_MM: i64 = 750;
const PICK_AROUND_MM: i64 = 6_000;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Agent {
    pub id: AgentId,
    pub kind: AgentKind,
    pub x: i64,
    pub y: i64,
    /// Feet elevation above sea level, in millimetres. Saved by the versioned agent record.
    #[serde(skip)]
    pub z: i64,
    #[serde(with = "crate::save::legacy_task")]
    pub task: Task,
    pub inventory: Inventory,
    pub health: i32,
    /// People: fullness. Workers: upkeep (animals eat berries, bots burn charcoal).
    pub hunger: i32,
    pub thirst: i32,
    pub warmth: i32,
    /// Standing orders of a worker, repeated forever.
    pub route: Vec<RouteStep>,
    pub route_i: u32,
    pub(crate) route_wait: u32,
    pub(crate) route_try: u8,
    /// Bleeding and sickness: ticks left. They drain health and fade faster near warmth.
    pub injury: i32,
    /// A broken bone: ticks until it has knit. `body.parts` says which; a leg slows, an arm halves the load.
    pub broken: i32,
    /// Running, and the breath left for it (0..=MAX_STAT).
    pub sprint: bool,
    /// Sandbox flight: sprinting goes over everything, fast. Not saved; set again by the sprint key.
    #[serde(skip)]
    pub fly: bool,
    pub stamina: i32,
    pub sick: i32,
    /// Planned route around obstacles: remaining waypoint tiles (next one last) and the goal tile it is for.
    pub path: Vec<(i32, i32)>,
    pub path_goal: (i32, i32),
    #[serde(skip)]
    pub(crate) walk_route: Option<crate::nav::walking::WalkRoute>,
    #[serde(skip)]
    pub(crate) floor_target: Option<i64>,
    #[serde(skip)]
    pub(crate) after_entry: Option<crate::cave_terrain::WorldPoint>,
    #[serde(skip)]
    pub(crate) after_surface: Option<CommandKind>,
    /// Animals: how many generations from the wild (a calf is its mother's plus one). Saved in the extension block.
    #[serde(skip)]
    pub generation: u8,
    /// Wear on the tools carried (uses since the last repair), by tool. Saved in the extension block.
    #[serde(skip)]
    pub wear: Vec<(ItemKind, u16)>,
    /// People: how well fed on each food group lately (grain, protein, fruit and greens), permille. A group kept
    /// up counts towards the most health the body can have. Saved in the extension block.
    #[serde(skip, default = "half_fed")]
    pub nutrition: [u16; 3],
    /// Sitting at the evening fire, where (the sitting ends when the person moves). Not saved.
    #[serde(skip)]
    pub seated: Option<(i64, i64)>,
    /// Damaged parts, what last hurt, and traits. Saved after the format-33 payload.
    #[serde(skip)]
    pub body: crate::body::BodyState,
    /// Time awake, and whether asleep. Saved after the bodies.
    #[serde(skip)]
    pub sleep: crate::sleep::SleepState,
    /// Floor contact and lighting at the current world position.
    #[serde(skip)]
    pub(crate) passage: Option<CavePassage>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CavePassage {
    pub light: u16,
    pub leaving: bool,
}

fn half_fed() -> [u16; 3] {
    [600; 3]
}

/// Food groups: grain, protein, fruit and greens.
pub const NUTRITION_GROUPS: [&str; 3] = ["Tahıl", "Protein", "Meyve ve sebze"];

/// What a food gives to each group, permille.
fn food_groups(k: ItemKind) -> [u16; 3] {
    match k {
        ItemKind::Berries => [0, 0, 250],
        ItemKind::Herb => [0, 0, 60],
        ItemKind::RawMeat => [0, 200, 0],
        ItemKind::CookedMeat => [0, 350, 0],
        ItemKind::RawFish => [0, 150, 0],
        ItemKind::CookedFish => [0, 300, 0],
        ItemKind::Bread => [350, 0, 0],
        ItemKind::Soup => [150, 200, 100],
        ItemKind::DriedBerries => [0, 0, 250],
        ItemKind::Jerky => [0, 300, 0],
        ItemKind::SmokedMeat => [0, 380, 0],
        ItemKind::SmokedFish => [0, 320, 0],
        ItemKind::Bulgur => [380, 0, 0],
        _ => [0, 0, 0],
    }
}

impl Agent {
    pub fn position(&self) -> crate::cave_terrain::WorldPoint {
        crate::cave_terrain::WorldPoint { x_mm: self.x, y_mm: self.y, z_mm: self.z }
    }

    pub fn cave_view(&self) -> Option<crate::caves::CaveView> {
        let passage = self.passage?;
        Some(crate::caves::CaveView { x: self.x, y: self.y, z: self.z.div_euclid(1_000) as i16, light: passage.light, leaving: passage.leaving })
    }

    pub(crate) fn set_cave_view(&mut self, view: crate::caves::CaveView) {
        (self.x, self.y, self.z) = (view.x, view.y, i64::from(view.z) * 1_000);
        self.passage = Some(CavePassage { light: view.light, leaving: view.leaving });
    }

    /// Sitting at the fire: set down by camp, and over when the person moves or takes up work.
    pub fn is_seated(&self) -> bool {
        self.task == Task::Idle && self.seated == Some((self.x, self.y))
    }

    /// The most health this body can have now: every food group kept up (300‰ or more) raises it.
    pub fn health_cap(&self, settings: &WorldSettings) -> i32 {
        if self.kind != AgentKind::Human {
            return MAX_STAT;
        }
        let ok = self.nutrition.iter().filter(|&&n| n >= 300).count() as i32;
        let pct = if settings.difficulty.gentle() { 85 + 5 * ok } else { 70 + 10 * ok };
        // more than two days without sleep wear the body down
        let pct = if self.sleep.tired() == 2 { pct * 90 / 100 } else { pct };
        MAX_STAT * pct / 100
    }
}

impl Agent {
    /// Uses on this tool since it was last mended.
    pub fn wear_of(&self, item: ItemKind) -> u16 {
        self.wear.iter().find(|w| w.0 == item).map_or(0, |w| w.1)
    }

    pub(crate) fn add_wear(&mut self, item: ItemKind) -> u16 {
        match self.wear.iter_mut().find(|w| w.0 == item) {
            Some(w) => {
                w.1 = w.1.saturating_add(1);
                w.1
            }
            None => {
                self.wear.push((item, 1));
                1
            }
        }
    }
}

/// Uses a tool takes before it goes blunt in this world (forgiving doubles it); 0 = never.
pub fn tool_life(t: &crate::rules::ToolDef, settings: &WorldSettings) -> u16 {
    if settings.difficulty.gentle() { t.durability.saturating_mul(2) } else { t.durability }
}

#[derive(Clone, Debug)]
pub struct Node {
    pub kind: NodeKind,
    pub tx: i32,
    pub ty: i32,
    pub amount: u16,
}

impl Node {
    pub fn center_mm(&self) -> (i64, i64) {
        (self.tx as i64 * TILE_MM + TILE_MM / 2, self.ty as i64 * TILE_MM + TILE_MM / 2)
    }
}

/// Things the team has learned by doing (shared across agents).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Discovery {
    SharpStone,
    StoneAxe,
    Fire,
    Shelter,
    Kiln,
    Furnace,
    Smelting,
    Depot,
    Workshop,
    Workbench,
    Spear,
    Cooking,
    Ironwork,
    Mechanics,
    Medicine,
    Alloying,
    Bronzework,
    Clamp,
    Clothing,
    // appended: bits are stored in saves by position
    /// Wild seed in hand: it can be sown in broken ground.
    Farming,
    /// Grain in hand, with fire known: ground to flour on a stone, baked to bread.
    Milling,
    /// Clay in hand among people who farm: coiled into pots and fired.
    Pottery,
    /// A good armful of fibre, for people who dress and farm: the loom.
    Weaving,
    /// Farmers with a tamed animal and wood for a fence: a pen, and young.
    Husbandry,
    /// Bronze worked among people with an ox or a horse: the wheel, the cart and the plough.
    Draught,
    /// Two stones and a stick in hand, sharp stone known: a stone hammer.
    Hammer,
    /// Copper in hand among potters who know fire: melt it in a crucible and pour it into clay moulds.
    Casting,
    /// Never learned in play: recipes the rules keep for old saves but no longer teach.
    Retired,
    /// Iron worked, and limestone or fire clay in hand: fire brick, the blast furnace, pig iron and steel.
    Steelmaking,
    /// Steel worked, and coal in hand: the boiler, the steam engine, the pump; sand to glass.
    Steam,
    /// Steam known, and a copper ingot in hand: wire, magnets, the dynamo and the motor.
    Electricity,
    /// Electricity known, and sand and coke in hand: silicon, the transistor, the circuit board.
    Electronics,
    /// A circuit board in hand: the computer.
    Computing,
    /// Bronze worked: the prospector's pick, hidden deposits, the mine shaft (and later rock oil).
    Geology,
    /// A spear in hand by the water: fish can be had, with a spear or better with a rod.
    Fishing,
    // --- Industry (wave 1) ---
    /// Steel known, limestone or fire clay in hand: the lime kiln and the brick kiln.
    Masonry,
    /// Lime in hand among masons: the cement kiln, cement and concrete.
    Cement,
    /// Steel known, pig iron in hand: the puddling furnace, the cupola and the moulding bench.
    Foundry,
    /// Steam and a foundry, steel in hand: the Bessemer converter.
    Converter,
    /// Steam known, a cast-iron part in hand: lathe, drill, press, power loom, steam hammer, rolling line.
    Machining,
    // --- Life and craft (wave 2) ---
    /// Potters with a plank in hand: the kick wheel.
    Throwing,
    /// Machines known and a seed to squeeze (linseed, or grain): the oil press.
    OilPressing,
    /// Potters with a hide in hand: the tannery.
    Tanning,
    /// Cooks with berries, meat or fish in hand: the drying rack.
    Curing,
    /// A drying rack stands: the smokehouse.
    Smoking,
    /// Fibre twisted by people who weave: the ropewalk.
    Ropemaking,
    /// Rope in hand among potters: the well and its windlass.
    Wells,
    /// Weavers and potters with plenty of fibre: the felt mallet.
    Felting,
    /// Machines known and a rope in hand: the crane.
    Hoisting,
    /// Glass in hand: the glassblower's furnace.
    Glassblowing,
    /// Weavers and potters with cloth in hand: the paper vat.
    Papermaking,
    /// Machines known and paper in hand: the printing press.
    Printing,
    /// Cotton in hand (or machines and thread): the cotton gin.
    Ginning,
    /// Machines known and thread in hand: the spinning jenny.
    Spinning,
    /// Machines known, copper or steel or sheet in hand: the forge hammer.
    Drawing,
    // --- Electricity and the late age (wave 3) ---
    /// A dynamo stands: transformer, accumulator, compressor, cooler.
    HeavyCurrent,
    /// Heavy current known, iron, steel or copper in hand: the arc furnace, electrolysis, the welder.
    ArcSmelting,
    /// Steam known, tar, oil or lime in hand: still, refinery, chemical reactor.
    Chemistry,
    /// Electronics known, silicon in hand: the crystal puller and photolithography.
    Semiconductors,
    /// Electronics known, a transistor, board or chip in hand: the CNC machine and the assembly robot.
    Automation,
}

impl Discovery {
    fn bit(self) -> u64 {
        1 << self as u64
    }
}

/// Why a command was refused (shown to the player as a hint).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reject {
    NotLearned,
    NoMaterials,
    TooFar,
    Blocked,
    Busy,
    /// The prey got away.
    Escaped,
    /// Needs water within a few tiles.
    NeedsWater,
    /// Nothing comes of working these things together.
    NoIdea,
    /// The pack is full: nothing more can be picked up.
    PackFull,
    /// No way through to where you wanted to go.
    Unreachable,
    /// A cave needs a torch.
    /// Lighting a fire needs flint in the pack.
    NoFlint,
    /// A fire will not take on standing water or ice.
    WetGround,
    /// Breeding in a pen needs two animals of that kind inside it.
    NeedsPair,
    /// Only an ox or a horse can pull a cart or a plough, and each pulls one of a kind.
    CannotHitch,
    /// This resource needs a tool of this kind and at least this tier (stone 0, copper 1, bronze 2, iron 3).
    NeedsTool { tool: crate::rules::ToolKind, tier: u8 },
    /// This work is done standing at a building of this kind (forging at an anvil).
    NeedsStation(BuildingKind),
    /// The deepest chamber is under water: a working pump near the mouth keeps it dry.
    Flooded,
    /// The design table: a recipe may not give more than it takes (by value), and uses only things known.
    Unbalanced,
    /// A mine shaft goes only on a deposit: there is none within 4 m here.
    NoDeposit,
    /// No fish here: look for a school (dark shapes in the water) and fish next to it.
    NoFish,
    /// Sitting down at camp needs a lit campfire close by.
    NoCampfire,
    /// Camp is made in the evening, once the light goes.
    TooBright,
    /// Sleep is for the night, 20:00 to 06:00.
    NotNight,
    /// Sleeping needs a shelter or a burning fire close by.
    NoBed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Discovered(Discovery),
    Died(AgentId, Cause),
    /// A death taught this (good or bad).
    TraitGained(AgentId, crate::traits::Trait),
    SnakeBit(AgentId),
    /// A bad berry.
    Poisoned(AgentId),
    /// The sun is wearing a thirsty person down (told every ten seconds).
    Overheating(AgentId),
    /// A cave-in, a burst boiler, a shock, fumes.
    CaveIn(AgentId),
    Exploded(AgentId),
    Shocked(AgentId),
    Fumes(AgentId),
    /// An untreated break or fester cost a part.
    LimbLost(AgentId, crate::body::BodyPart),
    Rejected(AgentId, Reject),
    JobDone { building: u32 },
    Tamed(AgentKind),
    WorkerReady(AgentKind),
    /// A hard winter killed the crop standing in a field.
    CropFrozen { building: u32 },
    /// A fish landed.
    Caught { agent: AgentId },
    /// An axe bit into wood (a standing tree or a trunk on the ground).
    Chopped { agent: AgentId },
    /// A prospector read the rock: deposits within about 50 m, and the nearest one's offset in tiles.
    Prospected { agent: AgentId, kinds: Vec<ItemKind>, nearest: Option<(ItemKind, i32, i32)> },
    /// Food in someone's pack went bad (it turned to manure).
    Spoiled { agent: AgentId, item: ItemKind, n: u16 },
    /// A tool went blunt: it still works, slowly, until it is mended.
    ToolBlunt { agent: AgentId, item: ItemKind },
    Hunted { agent: AgentId, meat: u16 },
    /// A wild animal was killed and left the world: where it fell, so the drawing can show it go down.
    Killed { wild: u32, species: crate::WildSpecies, x: i64, y: i64 },
    Bitten(AgentId),
    /// One strike of a craft minigame landed (or missed).
    Struck { agent: AgentId, hit: bool },
    /// The stone broke under a blow and is gone; the work stops.
    Broke { agent: AgentId, item: ItemKind },
    /// A minigame craft finished. quality: 0 failed, 1 good, 2 fine.
    Crafted { agent: AgentId, recipe: u16, quality: u8 },
    /// A craft was dropped: nobody worked on it for a minute, or the worker walked away. The materials stay in the bag.
    CraftAbandoned(AgentId),
    /// A mining swing in a cave brought something down on the miner's head.
    CaveRockfall(AgentId),
    /// A leg broke.
    Fractured(AgentId),
    /// A wound left open went bad.
    WoundInfected(AgentId),
    /// Back on the surface by the way out. `dark` is true if the light had gone out before.
    CaveLeft { agent: AgentId, dark: bool },
    /// Went in at a cave mouth.
    CaveEntered(AgentId),
    /// Came to another level of a cave (1 = the first under the mouth).
    CaveLevel { agent: AgentId, level: u8 },
    /// The player no longer has a usable light.
    CaveDark(AgentId),
    /// The player has a usable light again.
    CaveRelit(AgentId),
    Milestone(Milestone),
    /// Came down from a height (mm from the top of the flight to the ground).
    Fell { agent: AgentId, height_mm: i32 },
    /// A felled tree hit the ground (mm: the middle of the trunk, and its length); `struck` if it came down on someone.
    TreeDown { x: i64, y: i64, size_mm: i32, struck: bool },
    /// A falling tree came down on this one.
    Crushed(AgentId),
    /// A rolling rock struck this one.
    RockHit(AgentId),
    /// Went down on ice while running.
    Slipped(AgentId),
    /// Standing in flames.
    Burned(AgentId),
    /// A fire started by itself (embers off a campfire, dry lightning) here (mm).
    FireStarted { x: i64, y: i64 },
    /// A building was put up here (mm).
    Built { kind: BuildingKind, x: i64, y: i64 },
    /// One unit of a resource gathered by hand (a harvest, a piece picked up off the ground).
    Gathered { agent: AgentId, item: ItemKind },
    /// Someone sat down at the evening fire.
    Camped(AgentId),
    /// Something ended this person's sleep (getting up by choice is not told).
    Woke(AgentId, crate::sleep::WakeCause),
    /// The goal chosen at camp was reached.
    GoalDone(crate::journal::Goal),
    /// A stone broke off a ledge up here (mm).
    Rockfall { x: i64, y: i64 },
    /// A falling rock struck the ground hard (mm).
    RockBounce { x: i64, y: i64 },
}

/// Goals that together make up the iron age. Completed ones are remembered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Milestone {
    FirstFire,
    Shelter,
    Companion,
    Charcoal,
    Iron,
    IronTools,
    Mechanism,
    Automaton,
    /// All of the above.
    IronAge,
    Bronze,
    BronzeTools,
    /// Bronze and bronze tools.
    BronzeAge,
    /// A stray dog came to the fire (not a goal; it only marks that the visit happened).
    Visitor,
    // Neolithic, appended so the saved bits of the others stay put (this fills all 16 bits)
    /// Grain harvested from a sown field.
    Harvest,
    /// Bread baked.
    Bread,
    /// Harvest, bread and a fired pot: the first farmers.
    NeolithicAge,
    /// A cart built.
    Wheel,
    /// A plough built.
    Plow,
    /// Came through the first winter with food in the belly.
    Winter,
    /// Something cast in copper.
    FirstMetal,
    /// A copper axe and a copper pick.
    CopperTools,
    /// First metal and copper tools: the copper age.
    CopperAge,
    /// Flour ground by a mill an animal turns.
    AnimalPower,
    /// Steel made.
    Steel,
    /// A machine run by the wind.
    WindPower,
    /// Goods carried between buildings by a belt, no hands.
    BeltLine,
    /// An automaton working a punched card (a route).
    CardBot,
    /// The steel and mechanical age.
    SteelAge,
    /// Coal from the deep.
    Coal,
    /// A machine run by steam.
    SteamPower,
    /// Down into the flooded chamber, with a pump keeping it dry.
    DrainMine,
    /// Glass made.
    Glass,
    /// The steam age.
    SteamAge,
    /// A dynamo feeding a live grid.
    Electricity,
    /// A machine run by an electric motor.
    ElectricMotor,
    /// An electric lamp lit.
    ElectricLight,
    /// The electric age.
    ElectricAge,
    /// Silicon made.
    Silicon,
    /// A transistor made.
    Transistor,
    /// A circuit board made.
    CircuitBoard,
    /// The electronic age.
    ElectronicsAge,
    /// A computer running on a live grid.
    ComputerOn,
    /// A rule of your own written at the design table.
    DesignWritten,
    /// The computer age: the way to a new world is open.
    ComputerAge,
}

impl Milestone {
    /// In the order they are meant to be reached (the guide and the goal list follow it): bronze before iron,
    /// as in history. Saves store goals by enum bit, not by this order, so it may change freely.
    pub const ALL: [Milestone; 43] = [
        Milestone::FirstFire,
        Milestone::Shelter,
        Milestone::Companion,
        Milestone::Harvest,
        Milestone::Bread,
        Milestone::Winter,
        Milestone::NeolithicAge,
        Milestone::FirstMetal,
        Milestone::CopperTools,
        Milestone::CopperAge,
        Milestone::Charcoal,
        Milestone::Bronze,
        Milestone::BronzeTools,
        Milestone::Wheel,
        Milestone::Plow,
        Milestone::AnimalPower,
        Milestone::BronzeAge,
        Milestone::Iron,
        Milestone::IronTools,
        Milestone::Mechanism,
        Milestone::Automaton,
        Milestone::IronAge,
        Milestone::Steel,
        Milestone::WindPower,
        Milestone::BeltLine,
        Milestone::CardBot,
        Milestone::SteelAge,
        Milestone::Coal,
        Milestone::SteamPower,
        Milestone::DrainMine,
        Milestone::Glass,
        Milestone::SteamAge,
        Milestone::Electricity,
        Milestone::ElectricMotor,
        Milestone::ElectricLight,
        Milestone::ElectricAge,
        Milestone::Silicon,
        Milestone::Transistor,
        Milestone::CircuitBoard,
        Milestone::ElectronicsAge,
        Milestone::ComputerOn,
        Milestone::DesignWritten,
        Milestone::ComputerAge,
    ];

    pub fn bit(self) -> u64 {
        1 << self as u64
    }

    /// The age banners: reached by reaching other goals, not worked toward on their own.
    pub fn is_age(self) -> bool {
        matches!(self, Milestone::NeolithicAge | Milestone::CopperAge | Milestone::BronzeAge | Milestone::IronAge | Milestone::SteelAge | Milestone::SteamAge | Milestone::ElectricAge | Milestone::ElectronicsAge | Milestone::ComputerAge)
    }
}

/// The fitting target does not hold still: the piece being fitted sways in a slow loop (radius 14, ~4 s),
/// so the hand has to follow it.
fn fit_sway(tick: u64) -> (i32, i32) {
    let a = (tick % 240) as f64 / 240.0 * std::f64::consts::TAU;
    ((a.cos() * 14.0).round() as i32, (a.sin() * 9.0).round() as i32)
}

/// The timing marker quickens with every blow of a step: 12% faster each, up to half again as fast.
fn timing_marker(tick: u64, period: u32, done: u8) -> u32 {
    let speed = 100 + 12 * done.min(4) as u64;
    marker_pos(tick * speed / 100, period)
}

/// Where the craft minigame's marker is at `tick`: a triangle wave over `0..=period/2`.
fn marker_pos(tick: u64, period: u32) -> u32 {
    if period == 0 {
        return 0;
    }
    let span = period / 2;
    let p = (tick % period as u64) as u32;
    if p < span { p } else { period - p }
}

/// Target of one strike. Timing: marker span, zone center and half-width in ticks. Knap: target angle and
/// half-width in degrees, target force and half-width. Tools in the inventory widen the zone, which is
/// how better tools make delicate work easier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Geometry {
    pub span: u32,
    pub center: u32,
    pub half: u32,
    pub power: u32,
    pub power_half: u32,
    /// Fit: target point in the -100..=100 square.
    pub tx: i32,
    pub ty: i32,
}

/// Knapping keeps the stone's shape: eight sectors, each with an amount (cm) that has to come off, and the
/// amount already taken off lives in the craft's `stack` (second field). Cuts cannot be undone.
pub(crate) fn knap_needed(seed: u64, agent: AgentId, recipe: u16, step: u8, salt: u16, sector: usize) -> i32 {
    18 + (crate::rng::hash2(seed ^ 0x5A9E, agent.0 as i32 * 256 + step as i32 * 16 + sector as i32, recipe as i32 * 65_536 + salt as i32) % 23) as i32
}

fn craft_geometry(stage: u8, mastery: u32, mg: &crate::rules::Minigame, inv: &Inventory, seed: u64, agent: AgentId, recipe: u16, step: u8, done: u8, salt: u16, stack: &[(i8, u8); 8]) -> Geometry {
    use crate::rules::MinigameKind;
    // clumsy hands at first, surer with every step the tribe has evolved: -2 at stage 0, +8 at stage 5
    // a book to read the method from steadies the hand, and a lens helps at fine work
    let read = 3 * (inv.get(ItemKind::Book) > 0) as u32 + 2 * (inv.get(ItemKind::Lens) > 0) as u32;
    // and practised hands: a thing made many times is made more surely
    let bonus: u32 = (mg.tools.iter().filter(|t| inv.get(t.item) > 0).map(|t| t.bonus).sum::<u32>() + 2 * stage as u32 + mastery + read).saturating_sub(2);
    let n = step as i32 * 16 + done as i32;
    let h = |tag: u64| crate::rng::hash2(seed ^ tag, agent.0 as i32 * 256 + n, recipe as i32 * 65_536 + salt as i32);
    let mut g = Geometry { span: 0, center: 0, half: 0, power: 0, power_half: 0, tx: 0, ty: 0 };
    match mg.kind {
        MinigameKind::Timing => {
            let span = (mg.period / 2).max(4);
            g.span = span;
            g.half = (mg.window + bonus).min(span / 2 - 1);
            g.center = span / 4 + (h(0xC8AF) % (span as u64 / 2).max(1)) as u32;
        }
        MinigameKind::Knap => {
            g.span = 360;
            g.half = (mg.window + bonus).min(80);
            // aim at the sector with the most stone still to come off; a flake of that depth needs power = 2 x cm
            let excess = |s: usize| knap_needed(seed, agent, recipe, step, salt, s) - stack[s].1 as i32;
            let s = (0..8).fold(0, |best, s| if excess(s) > excess(best) { s } else { best });
            g.center = (s as u64 * 45 + 12 + h(0xC8AF) % 21) as u32;
            g.power = (excess(s) * 2).clamp(25, 90) as u32;
            g.power_half = 10 + g.half / 3;
        }
        MinigameKind::Fit => {
            g.half = (mg.window + bonus).min(60);
            g.tx = (h(0xF17A) % 121) as i32 - 60;
            g.ty = (h(0xF17B) % 121) as i32 - 60;
        }
        MinigameKind::Tension | MinigameKind::Rub => {
            g.half = (mg.window + bonus).min(40);
            g.power = 30 + (h(0x7E45) % 46) as u32;
            g.power_half = g.half;
        }
        MinigameKind::Trim => {
            // a knot sits somewhere along the branch (the branch lies across the middle, twigs stick out a little)
            g.half = (mg.window + bonus).min(40);
            g.tx = (h(0x7121) % 141) as i32 - 70;
            g.ty = (h(0x7122) % 41) as i32 - 20;
        }
        MinigameKind::Stack => {
            // half-width of the ground the pile stands on; `span` is the width of the next piece
            g.half = (mg.window + bonus).min(100);
            g.span = STACK_MIN_W + (h(0x57AC) % STACK_W_RANGE) as u32;
        }
    }
    g
}

const STACK_MIN_W: u32 = 34;
const STACK_W_RANGE: u64 = 42;

/// How well a pile holds together after dropping a piece (`w` wide, centred `c`) on it. Pieces are uniform bars,
/// so their mass is their width. Returns the smallest safety margin in percent over every joint (100 = dead
/// centre, 0 = about to tip), or None if the pile falls: the new piece must touch the one below, and for every
/// piece the centre of mass of everything above it has to rest within it (the first one within the ground).
pub(crate) fn stack_margin(stack: &[(i8, u8)], ground: u32, c: i32, w: u32) -> Option<i32> {
    let n = stack.len();
    let mut cs: Vec<i32> = stack.iter().map(|p| p.0 as i32).collect();
    let mut ws: Vec<u32> = stack.iter().map(|p| p.1 as u32).collect();
    cs.push(c);
    ws.push(w);
    if n > 0 && (cs[n] - cs[n - 1]).unsigned_abs() * 2 >= (ws[n] + ws[n - 1]) {
        return None;
    }
    let mut worst = i32::MAX;
    // the whole pile on the ground
    let (mut m, mut mc) = (0i64, 0i64);
    for i in 0..=n {
        m += ws[i] as i64;
        mc += ws[i] as i64 * cs[i] as i64;
    }
    let com = (mc / m.max(1)) as i32;
    let g = ground.max(1) as i32;
    if com.abs() > g {
        return None;
    }
    worst = worst.min((g - com.abs()) * 100 / g);
    // each piece carries everything above it
    for j in 0..n {
        let (mut m, mut mc) = (0i64, 0i64);
        for i in j + 1..=n {
            m += ws[i] as i64;
            mc += ws[i] as i64 * cs[i] as i64;
        }
        let com = (mc / m.max(1)) as i32;
        let half = (ws[j] / 2).max(1) as i32;
        let off = (com - cs[j]).abs();
        if off > half {
            return None;
        }
        worst = worst.min((half - off) * 100 / half);
    }
    Some(worst)
}


/// Angular distance in degrees (0..=180).
fn angle_diff(a: u32, b: u32) -> u32 {
    let d = (a % 360).abs_diff(b % 360);
    d.min(360 - d)
}

/// What the craft minigame looks like right now (for drawing it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CraftView {
    pub recipe: usize,
    /// Which step of the recipe is being played, and how many there are.
    pub step: u8,
    pub steps: u8,
    pub kind: crate::rules::MinigameKind,
    pub strikes: u8,
    pub done: u8,
    pub hits: u8,
    /// Timing: marker position, zone center and half-width, all within `0..=span`.
    /// Knap: `pos` is unused, `center` is the target angle in degrees and `half` its half-width.
    pub pos: u32,
    pub center: u32,
    pub half: u32,
    pub span: u32,
    /// Knap only: target force (0..=100) and its half-width.
    pub power: u32,
    pub power_half: u32,
    /// Fit only: target point in the -100..=100 square (`half` is the tolerance radius).
    pub tx: i32,
    pub ty: i32,
    /// Stack only: the pieces already placed (centre in cm, width in cm), how many, and the ground half-width
    /// (`half`); `span` is the width of the piece to drop next.
    pub stack: [(i8, u8); 8],
    pub stack_n: u8,
    /// Practice with this recipe (0..=4): how much wider its targets are for it.
    pub mastery: u8,
}

/// Ticks one unit of a gather takes for this inventory at this evolutionary stage (what `Task::Gather::progress`
/// counts up to).
pub fn gather_need(kind: NodeKind, inv: &Inventory, stage: u8) -> u32 {
    (gather_ticks(kind, inv) * (110 - 4 * stage as u32) / 100).max(1)
}

/// Ticks one blow that breaks a piece off a lying trunk takes.
pub fn split_need(inv: &Inventory, stage: u8) -> u32 {
    (gather_ticks(NodeKind::Tree, inv) * (110 - 4 * stage as u32) / 100 * SPLIT_SHARE / 100).max(1)
}

/// Ticks a spear throw takes to land once the prey is in range.
pub const HUNT_THROW_TICKS: u32 = HUNT_TICKS;

/// Seconds to harvest one unit with the tools in hand.
pub(crate) fn gather_ticks(kind: NodeKind, inv: &Inventory) -> u32 {
    let has = |k| inv.get(k) > 0;
    match kind {
        NodeKind::Tree if has(ItemKind::IronAxe) => GATHER_TICKS / 3,
        NodeKind::Tree if has(ItemKind::BronzeAxe) => GATHER_TICKS * 2 / 5,
        NodeKind::Tree if has(ItemKind::CopperAxe) => GATHER_TICKS * 9 / 20,
        NodeKind::Tree if has(ItemKind::StoneAxe) => GATHER_TICKS / 2,
        NodeKind::StoneOutcrop | NodeKind::CopperOutcrop | NodeKind::TinOutcrop if has(ItemKind::CopperPickaxe) && !has(ItemKind::BronzePickaxe) && !has(ItemKind::IronPickaxe) => GATHER_TICKS * 4 / 5,
        NodeKind::FiberPlant | NodeKind::HerbPatch if has(ItemKind::Knife) || has(ItemKind::CopperKnife) => GATHER_TICKS / 2,
        NodeKind::ClayDeposit if has(ItemKind::Shovel) => GATHER_TICKS / 2,
        NodeKind::StoneOutcrop | NodeKind::IronOutcrop | NodeKind::CopperOutcrop | NodeKind::TinOutcrop
            if has(ItemKind::IronPickaxe) =>
        {
            GATHER_TICKS / 2
        }
        NodeKind::StoneOutcrop | NodeKind::IronOutcrop | NodeKind::CopperOutcrop | NodeKind::TinOutcrop
            if has(ItemKind::BronzePickaxe) =>
        {
            GATHER_TICKS * 3 / 5
        }
        _ => GATHER_TICKS,
    }
}

/// Can this agent work this node with what it carries? Rock seams want a hammer or a pick, trees an axe, of at
/// least the gate's tier; the loose units on top of a seam come away by hand. Bots carry their own iron-tier tools.
pub fn gate_check(n: &Node, kind: AgentKind, inv: &Inventory) -> Result<(), Reject> {
    gate_check_in(crate::rules::rules(), n, kind, inv)
}

/// `gate_check` under a world's own rules.
pub fn gate_check_in(rules: &crate::rules::Rules, n: &Node, kind: AgentKind, inv: &Inventory) -> Result<(), Reject> {
    let Some(g) = rules.gate(n.kind) else { return Ok(()) };
    if g.loose > 0 && n.amount > n.kind.initial_amount().saturating_sub(g.loose) {
        return Ok(());
    }
    let tier = if kind == AgentKind::Bot { Some(3) } else { rules.tool_tier(g.tool, |k| inv.get(k) > 0) };
    if tier.is_some_and(|t| t >= g.tier) { Ok(()) } else { Err(Reject::NeedsTool { tool: g.tool, tier: g.tier }) }
}

/// Best pick tier an agent can swing (bots count as iron).
pub fn pick_tier(rules: &crate::rules::Rules, kind: AgentKind, inv: &Inventory) -> Option<u8> {
    if kind == AgentKind::Bot { Some(3) } else { rules.tool_tier(crate::rules::ToolKind::Pick, |k| inv.get(k) > 0) }
}

pub fn dist2(ax: i64, ay: i64, bx: i64, by: i64) -> i64 {
    (ax - bx) * (ax - bx) + (ay - by) * (ay - by)
}

impl Agent {
    fn with_kind(id: AgentId, kind: AgentKind, seed: u64, x: i64, y: i64) -> Self {
        Self {
            id,
            kind,
            x,
            y,
            z: i64::from(crate::map::elevation_at_mm(seed, x, y)),
            task: Task::Idle,
            inventory: Inventory::default(),
            health: MAX_STAT,
            hunger: MAX_STAT,
            thirst: MAX_STAT,
            warmth: MAX_STAT,
            route: Vec::new(),
            route_i: 0,
            route_wait: 0,
            route_try: 0,
            injury: 0,
            broken: 0,
            sprint: false,
            fly: false,
            stamina: MAX_STAT,
            sick: 0,
            path: Vec::new(),
            path_goal: (-1, -1),
            walk_route: None,
            floor_target: None,
            after_entry: None,
            after_surface: None,
            generation: 0,
            wear: Vec::new(),
            nutrition: half_fed(),
            seated: None,
            sleep: Default::default(),
            body: Default::default(),
            passage: None,
        }
    }

    fn new(id: AgentId, seed: u64, x: i64, y: i64) -> Self {
        Self::with_kind(id, AgentKind::Human, seed, x, y)
    }

    /// What this agent can carry: its kind's load, plus a woven bag for a person who has one.
    pub fn capacity(&self) -> u16 {
        // only the best pack counts; they do not add up
        let bag = if self.kind != AgentKind::Human {
            0
        } else if self.inventory.get(ItemKind::FramePack) > 0 {
            FRAME_PACK_EXTRA
        } else if self.inventory.get(ItemKind::LeatherPack) > 0 {
            LEATHER_PACK_EXTRA
        } else if self.inventory.get(ItemKind::Bag) > 0 {
            BAG_EXTRA
        } else {
            0
        };
        let cart = if matches!(self.kind, AgentKind::Ox | AgentKind::Horse) && self.inventory.get(ItemKind::Cart) > 0 { CART_EXTRA } else { 0 };
        // bred animals grow stronger: 5% more load a generation, up to ten
        let base = if matches!(self.kind, AgentKind::Ox | AgentKind::Horse | AgentKind::Dog) {
            self.kind.capacity() * (100 + 5 * self.generation.min(10) as u16) / 100
        } else {
            self.kind.capacity()
        };
        let whole = base + bag + cart;
        whole * self.load_percent() / 100
    }

    #[cfg(test)]
    pub(crate) fn route_i_for_test(&self) -> u32 {
        self.route_i
    }
}

/// A building that turns machines around it: a water wheel, a windmill, a steaming engine or boiler, or an engine
/// that a steaming boiler within 6 m feeds (so a boiler carries its power out to engines set round it).
fn is_power_source(bs: &[Building], i: usize) -> bool {
    let w = &bs[i];
    matches!(w.kind, BuildingKind::WaterWheel | BuildingKind::Windmill)
        || w.steaming()
        || (w.kind == BuildingKind::SteamEngine && bs.iter().any(|b| b.kind == BuildingKind::Boiler && b.steaming() && dist2(b.x, b.y, w.x, w.y) <= 6_000 * 6_000))
}

/// Is the tall grass on this tile cotton? In the warm country (half the tufts) and, rarely, anywhere else (one in
/// twenty), so every world has some. A pure function of the seed and the place.
pub fn cotton_tuft(seed: u64, tx: i32, ty: i32, warm: i32, wet: i32) -> bool {
    let roll = crate::rng::hash2(seed ^ 0xC077, tx, ty) % 20;
    if warm > 520 && wet < 560 { roll < 10 } else { roll == 0 }
}

/// How many of `item` the building would take right now (0 = not taken). The one acceptance rule behind both
/// `Deposit` and `Load`, and what the UI asks before it offers a drop target.
pub fn load_room(rules: &crate::rules::Rules, b: &Building, item: ItemKind) -> u16 {
    if matches!(b.kind, BuildingKind::Depot | BuildingKind::Cellar | BuildingKind::Cooler) {
        return if item.is_tool() { 0 } else { u16::MAX };
    }
    if b.kind == BuildingKind::Field && matches!(item, ItemKind::Manure | ItemKind::Fertilizer) {
        return u16::MAX;
    }
    let used = rules.recipes.iter().filter(|r| r.station == Some(b.kind)).any(|r| {
        r.alloy.as_ref().is_some_and(|al| al.base == item || al.add == item) || r.inputs.iter().any(|c| c.item == item)
    });
    if used { STATION_INPUT_CAP.saturating_sub(b.input[item as usize]) } else { 0 }
}

/// Put what a building accepts into it: everything, or with `only` one item and at most that many. Depots take all
/// but tools; stations take recipe inputs.
fn deposit_into(rules: &crate::rules::Rules, inv: &mut Inventory, b: &mut Building, only: Option<(ItemKind, u16)>) {
    let storage = matches!(b.kind, BuildingKind::Depot | BuildingKind::Cellar | BuildingKind::Cooler);
    for k in ItemKind::ALL {
        let limit = match only {
            Some((item, n)) if item == k => n,
            Some(_) => continue,
            None => u16::MAX,
        };
        let n = inv.counts[k as usize].min(limit).min(load_room(rules, b, k));
        if n == 0 {
            continue;
        }
        inv.counts[k as usize] -= n;
        let slot = if storage { &mut b.output[k as usize] } else { &mut b.input[k as usize] };
        *slot = slot.saturating_add(n);
    }
}

/// Take goods out of a station/depot as far as the carrier has room.
fn collect_from(inv: &mut Inventory, capacity: u16, b: &mut Building, only: Option<ItemKind>) {
    for k in ItemKind::ALL {
        if only.is_some_and(|f| f != k) {
            continue;
        }
        let room = capacity.saturating_sub(inv.load());
        let take = b.output[k as usize].min(room);
        b.output[k as usize] -= take;
        inv.counts[k as usize] += take;
    }
}

fn nearest_node(
    nodes: &[Node],
    rows: &NodeChunks,
    (mw, mh): (i32, i32),
    kind: NodeKind,
    (cx, cy, radius): (i64, i64, i64),
    (fx, fy): (i64, i64),
) -> Option<NodeId> {
    let (x0, x1) = ((cx - radius).div_euclid(TILE_MM) as i32, (cx + radius).div_euclid(TILE_MM) as i32);
    let (y0, y1) = ((cy - radius).div_euclid(TILE_MM) as i32, (cy + radius).div_euclid(TILE_MM) as i32);
    let mut best: Option<(i64, u32)> = None;
    for ty in y0.max(0)..=y1.min(mh - 1) {
        for tx in x0.max(0)..=x1.min(mw - 1) {
            let Some(i) = find_node(nodes, rows, tx, ty) else { continue };
            let n = &nodes[i as usize];
            if n.kind != kind || n.amount == 0 {
                continue;
            }
            let (nx, ny) = n.center_mm();
            if dist2(nx, ny, cx, cy) > radius * radius {
                continue;
            }
            let d = dist2(nx, ny, fx, fy);
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, i));
            }
        }
    }
    best.map(|(_, i)| NodeId(i))
}

/// How hard a world is (chosen when it is made, never changed: it is part of the state every peer shares).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Difficulty {
    /// Long jobs short, half the materials back from a failed craft, slow wear and spoilage, a cool winter.
    #[default]
    Forgiving,
    /// TerraFirmaCraft-like: long jobs, failed crafts lose everything, fast wear and spoilage, hard winters.
    Realistic,
    /// Sandbox: no needs and no death, every recipe and building known, hand-work done at once and free, building
    /// costs nothing, items can be given, the clock and the sky can be moved, and sprinting flies.
    Creative,
}

impl Difficulty {
    /// The forgiving rules (kinder wear, spoilage and failures); the sandbox plays by them too.
    pub fn gentle(self) -> bool {
        matches!(self, Difficulty::Forgiving | Difficulty::Creative)
    }
}

/// Settings a world is made with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WorldSettings {
    pub difficulty: Difficulty,
    /// Days in a season (new worlds 6; worlds from before the setting keep 3).
    pub season_days: u8,
}

impl Default for WorldSettings {
    fn default() -> Self {
        Self { difficulty: Difficulty::Forgiving, season_days: crate::time::NEW_SEASON_DAYS as u8 }
    }
}

#[derive(Clone, Debug)]
pub struct World {
    pub seed: u64,
    /// Chosen when the world was made.
    pub settings: WorldSettings,
    /// Rules this world plays by when they are not the base rules (the final's design table writes them):
    /// the source text, kept for the save, and the parsed rules.
    pub(crate) custom_rules: Option<(String, std::sync::Arc<crate::rules::Rules>)>,
    pub tick: u64,
    pub map: Map,
    pub nodes: Vec<Node>,
    /// Nodes by chunk (see `NodeChunks`).
    pub(crate) node_rows: NodeChunks,
    /// A world made in chunks: the chunks made so far, in the order they were made (their nodes were appended in
    /// that order, so a save replays it), and the same as a set.
    pub(crate) chunks_done: Vec<(i32, i32)>,
    pub(crate) chunk_set: std::collections::BTreeSet<(i32, i32)>,
    pub(crate) wild_index: WildIndex,
    pub(crate) obstacles: Obstacles,
    /// XOR of `node_contrib` over every node: an incrementally kept digest of all node amounts, so
    /// `hash()` does not have to walk millions of nodes. Derived data (rebuilt on load).
    pub(crate) node_acc: u64,
    /// Bumped when the whole node set is replaced (a load): renderers drop everything they built.
    pub node_version: u64,
    /// Per 64-tile region, when its nodes last changed (a node used up, a chunk made): renderers rebuild only
    /// what lies there. Derived, not saved.
    pub(crate) node_stamps: std::collections::HashMap<(i32, i32), u64>,
    pub(crate) node_seq: u64,
    /// Tiles that burn or lie in ash (see `surface`). Saved; the weather's mud, puddles and ice are not state.
    pub(crate) burn: std::collections::BTreeMap<(i32, i32), crate::surface::Burn>,
    /// Bumped whenever `burn` changes. Derived, not saved.
    pub(crate) burn_seq: u64,
    pub buildings: Vec<Building>,
    pub agents: Vec<Agent>,
    pub wild: Vec<Wild>,
    pub spawn_mm: (i64, i64),
    pub(crate) known: u64,
    /// Items any human has ever held (bit per `ItemKind`): you can only name what you have handled.
    pub(crate) seen: u128,
    /// Items beyond the first 128 that have been seen (bit = index - 128).
    pub(crate) seen_hi: u128,
    /// Total of each item ever made by recipes or stations (not gathered).
    pub produced: [u32; ItemKind::COUNT],
    pub(crate) milestones: u64,
    /// Game rule: death deletes the save and ends the run (decided by the front end).
    pub hardcore: bool,
    /// People off the ground and things falling, rolling or lying where they fell.
    pub air: Vec<crate::physics::Air>,
    pub bodies: Vec<crate::physics::Body>,
    /// Not part of the deterministic state: drained by the front end for hints and HUD.
    pub events: Vec<Event>,
    /// The tribe's journal and the goal for the next day (saved in the extension block, not in the state hash).
    pub journal: crate::journal::Journal,
    /// How much of `events` the journal has read. Derived, not saved.
    pub(crate) journal_cursor: usize,
    /// Excavated rock in natural caves, shared by every entrance and player.
    pub(crate) dug_cave: std::collections::BTreeSet<crate::cave_terrain::CaveTile>,
    pub(crate) cave_rubble: std::collections::BTreeSet<crate::cave_terrain::CaveTile>,
    pub(crate) dug_cave_digest: u64,
}

/// Whether picking tall grass on this tile can drop grain seed: not where the tufts are flax (wet) or lentil
/// (warm and dry). Cotton tufts, a rarer pick, are not told apart here.
pub(crate) fn grass_gives_seed(seed: u64, tx: i32, ty: i32) -> bool {
    let (warm, wet) = crate::map::climate(seed, tx, ty);
    wet <= 550 && !(warm > 580 && wet < 480)
}

impl World {
    pub fn new(seed: u64) -> Self {
        Self::with_size(seed, MAP_W, MAP_H)
    }

    /// The rules this world plays by: its own if it has them (written at the design table), else the base rules.
    pub fn rules(&self) -> &crate::rules::Rules {
        match &self.custom_rules {
            Some((_, r)) => r,
            None => crate::rules::rules(),
        }
    }

    /// The same rules as a shared handle, for code that changes the world while it reads them.
    pub fn rules_arc(&self) -> std::sync::Arc<crate::rules::Rules> {
        match &self.custom_rules {
            Some((_, r)) => std::sync::Arc::clone(r),
            None => crate::rules::rules_arc(),
        }
    }

    /// Give this world its own rules (TOML text in the same shape as `data/rules.toml`).
    pub fn set_custom_rules(&mut self, text: String) -> Result<(), String> {
        let parsed = crate::rules::Rules::parse(&text)?;
        self.custom_rules = Some((text, std::sync::Arc::new(parsed)));
        Ok(())
    }

    /// Season now (0 spring .. 3 winter), with this world's season length.
    pub fn season(&self) -> u8 {
        crate::time::season(self.tick, self.settings.season_days as u64)
    }

    /// Air temperature now, tenths of a degree C.
    pub fn ambient_x10(&self) -> i32 {
        crate::time::ambient_x10(self.tick, self.settings.season_days as u64)
    }

    /// The sky now.
    pub fn weather(&self) -> crate::time::Weather {
        crate::time::weather(self.seed, self.tick, self.settings.season_days as u64)
    }

    /// What a radio announces: the sky in each of the next four blocks of four hours (the first is the one under way).
    pub fn forecast(&self) -> [crate::time::Weather; 4] {
        std::array::from_fn(|k| crate::time::weather(self.seed, self.tick + k as u64 * TICKS_PER_DAY / 6, self.settings.season_days as u64))
    }

    /// A world of `w` x `h` tiles (clamped to the supported range).
    pub fn with_size(seed: u64, w: i32, h: i32) -> Self {
        Self::make(seed, w, h, true)
    }

    /// A world as a save is loaded into: a world made in chunks gets none yet (the save replays them in order).
    pub(crate) fn for_loading(seed: u64, w: i32, h: i32) -> Self {
        Self::make(seed, w, h, false)
    }

    fn make(seed: u64, w: i32, h: i32, first_chunks: bool) -> Self {
        let (w, h) = (w.clamp(MIN_MAP_SIDE, MAX_MAP_SIDE), h.clamp(MIN_MAP_SIDE, MAX_MAP_SIDE));
        let map = Map::generate(seed, w, h);
        let lazy = map.lazy();
        let nodes = crate::map::par_rows(if lazy { 0 } else { w }, if lazy { 0 } else { h }, |y0, y1| {
            let mut out = Vec::new();
            for ty in y0..y1 {
                for tx in 0..w {
                    if let Some(kind) = map.node_for(seed, tx, ty) {
                        out.push(Node { kind, tx, ty, amount: kind.initial_amount() });
                    }
                }
            }
            out
        });
        let node_rows = index_nodes(&nodes);
        let mut w = Self {
            seed,
            settings: WorldSettings::default(),
            custom_rules: None,
            tick: 0,
            map,
            nodes,
            node_rows,
            chunks_done: Vec::new(),
            chunk_set: Default::default(),
            wild_index: WildIndex::default(),
            obstacles: Obstacles::default(),
            node_acc: 0,
            node_version: 0,
            node_stamps: Default::default(),
            node_seq: 0,
            burn: Default::default(),
            burn_seq: 0,
            buildings: Vec::new(),
            agents: Vec::new(),
            wild: Vec::new(),
            spawn_mm: (0, 0),
            known: 0,
            produced: [0; ItemKind::COUNT],
            milestones: 0,
            seen: 0,
            seen_hi: 0,
            hardcore: false,
            air: Vec::new(),
            bodies: Vec::new(),
            events: Vec::new(),
            journal: Default::default(),
            journal_cursor: 0,
            dug_cave: Default::default(),
            cave_rubble: Default::default(),
            dug_cave_digest: 0,
        };
        w.spawn_mm = w.find_spawn();
        let spawn_tile = ((w.spawn_mm.0 / TILE_MM) as i32, (w.spawn_mm.1 / TILE_MM) as i32);
        w.wild = wildlife::generate(seed, &w.map, spawn_tile, 15);
        if lazy && first_chunks {
            w.chunks_around(w.spawn_mm.0, w.spawn_mm.1, true);
        }
        w
    }

    /// A start a newcomer can live from: on grass or in a forest, with trees, three stone heaps (each has only two
    /// loose stones, and the first tools take four), berries, dry branches and
    /// fibre within 20 m and water within 30 m. Searched outward from the middle on a coarse grid (newer worlds).
    fn find_good_spawn(&self) -> Option<(i64, i64)> {
        let (cx, cy) = (self.map.w / 2, self.map.h / 2);
        let seed = self.seed;
        // the cheap test first, from the raw height alone (no rivers, nothing remembered): a country to grow into,
        // not an islet — mostly land within 250 m, and rock (where the ores are) within 300 m
        let country = |tx: i32, ty: i32| -> bool {
            let h = |x: i32, y: i32| crate::map::raw_height(seed, x, y);
            let (mut land, mut all) = (0, 0);
            for dy in (-240..=240).step_by(60) {
                for dx in (-240..=240).step_by(60) {
                    all += 1;
                    land += (h(tx + dx, ty + dy) >= 95) as i32;
                }
            }
            if land * 100 < all * 50 {
                return false;
            }
            // copper crops out of rock, clay out of the sand by water: is there enough of each about to be worth
            // the close look (a sample every 10 m)
            let (mut rock, mut shore, mut sea) = (0, 0, 0);
            for dy in (-200..=200).step_by(10) {
                for dx in (-200..=200).step_by(10) {
                    let v = h(tx + dx, ty + dy);
                    rock += (v > 168) as i32;
                    if dx.abs() <= 150 && dy.abs() <= 150 {
                        shore += (95..108).contains(&v) as i32;
                        sea += (v < 95) as i32;
                    }
                    if rock >= 40 && shore >= 6 && sea >= 2 {
                        return true;
                    }
                }
            }
            false
        };
        let good = |tx: i32, ty: i32| -> bool {
            if !self.map.cave_accessible_spawn(tx, ty)
                || !matches!(self.map.terrain(tx, ty), Some(Terrain::Grass | Terrain::Forest))
                || self.map.node_for(seed, tx, ty).is_some()
            {
                return false;
            }
            let (warm, wet) = crate::map::climate(seed, tx, ty);
            if wet < 350 || warm > 650
                || !(-30..=30).step_by(3).any(|dy| (-30..=30).step_by(3).any(|dx| self.map.terrain(tx + dx, ty + dy) == Some(Terrain::Water)))
            {
                return false;
            }

            let mut needed = [0u32; NodeKind::CaveMouth as usize + 1];
            for (kind, count) in [(NodeKind::Tree, 4), (NodeKind::StoneOutcrop, 3), (NodeKind::BerryBush, 1), (NodeKind::Deadwood, 1), (NodeKind::FiberPlant, 2)] {
                needed[kind as usize] = count;
            }
            let mut remaining = needed.iter().sum::<u32>();
            'resources: for dy in -20..=20 {
                for dx in -20..=20 {
                    if let Some(kind) = self.map.node_for(seed, tx + dx, ty + dy) {
                        let need = &mut needed[kind as usize];
                        if *need > 0 {
                            *need -= 1;
                            remaining -= 1;
                            if remaining == 0 {
                                break 'resources;
                            }
                        }
                    }
                }
            }
            if remaining > 0 {
                return false;
            }
            // Dry-enough grass drops the first farm seeds. The shelter also needs a clear patch near camp.
            let seed_tufts = (-30..=30).flat_map(|dy| (-30..=30).map(move |dx| (dx, dy))).filter(|&(dx, dy)| {
                self.map.node_for(seed, tx + dx, ty + dy) == Some(NodeKind::FiberPlant)
                    && grass_gives_seed(seed, tx + dx, ty + dy)
            });
            seed_tufts.take(8).count() >= 8
                && (-12..=12).step_by(2).any(|cy| (-12..=12).step_by(2).any(|cx| {
                    self.map.terrain(tx + cx, ty + cy) != Some(Terrain::Water)
                        && (-2..=2).all(|dy| (-2..=2).all(|dx| self.map.node_for(seed, tx + cx + dx, ty + cy + dy).is_none() && self.map.terrain(tx + cx + dx, ty + cy + dy) != Some(Terrain::Water)))
                }))
        };
        // Stop at the first matching deposit in the same radius. Most spots need only a few nearby rows.
        let has_deposit = |tx: i32, ty: i32, radius: i32, kind: NodeKind| {
            (0..=2 * radius).any(|row| {
                let dy = if row % 2 == 0 { row / 2 } else { -(row + 1) / 2 };
                let y = ty + dy;
                if y < 0 || y >= self.map.h {
                    return false;
                }
                let half = (radius * radius - dy * dy).isqrt();
                ((tx - half).max(0)..=(tx + half).min(self.map.w - 1))
                    .any(|x| self.map.node_for(seed, x, y) == Some(kind))
            })
        };
        // the third generator's land comes in continents: first find a 160 m cell that sits in good country, then a
        // spot inside it; the second's is everywhere, so it is searched spot by spot from the middle
        let continents = crate::map::gen_v3(seed);
        let (cell, step) = if continents { (160, 16) } else { (12, 12) };
        // one cell: the first spot in it (in a fixed order) that passes everything
        let eval_cell = |bx: i32, by: i32| -> Option<(i64, i64)> {
            if !self.map.in_bounds(bx, by) || (continents && !country(bx, by)) {
                return None;
            }
            for oy in (0..cell).step_by(step as usize) {
                for ox in (0..cell).step_by(step as usize) {
                    let (tx, ty) = (bx - cell / 2 + ox, by - cell / 2 + oy);
                    if !self.map.in_bounds(tx, ty) || !good(tx, ty) {
                        continue;
                    }
                    if has_deposit(tx, ty, 150, NodeKind::ClayDeposit)
                        && (!continents || has_deposit(tx, ty, 200, NodeKind::CopperOutcrop))
                    {
                        return Some((tx as i64 * TILE_MM + TILE_MM / 2, ty as i64 * TILE_MM + TILE_MM / 2));
                    }
                }
            }
            None
        };
        // ring by ring out from the middle; the cells of a ring are looked at on several threads, and the first of
        // them in ring order that has a spot wins, so every machine picks the same start
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8);
        for r in 0..(self.map.w.max(self.map.h) / 2 / cell).min(700) {
            let ring: Vec<_> = square_ring(r).map(|(dx, dy)| (cx + dx * cell, cy + dy * cell)).collect();
            let found = if threads <= 1 || ring.len() < 4 {
                ring.iter().find_map(|&(bx, by)| eval_cell(bx, by))
            } else {
                let per = ring.len().div_ceil(threads);
                std::thread::scope(|sc| {
                    let parts: Vec<_> = ring.chunks(per)
                        .map(|part| sc.spawn(|| part.iter().find_map(|&(bx, by)| eval_cell(bx, by))))
                        .collect();
                    parts.into_iter().find_map(|part| part.join().expect("spawn search worker"))
                })
            };
            if let Some(p) = found {
                return Some(p);
            }
        }
        None
    }

    /// How many chunks out from each person the world is made, in a world made in chunks (about 200 m).
    const CHUNK_REACH: i32 = 3;

    /// Make the chunks around (x, y) mm that are not made yet, nearest rows first, in a fixed order.
    pub(crate) fn chunks_around(&mut self, x: i64, y: i64, wild: bool) {
        let (cx, cy) = node_chunk(x.div_euclid(TILE_MM) as i32, y.div_euclid(TILE_MM) as i32);
        let r = Self::CHUNK_REACH;
        for dy in -r..=r {
            for dx in -r..=r {
                self.make_chunk(cx + dx, cy + dy, wild);
            }
        }
    }

    /// Make one chunk: its resource nodes (appended, so node ids stay put) and, the first time, its animals.
    pub(crate) fn make_chunk(&mut self, cx: i32, cy: i32, wild: bool) {
        let c = crate::map::CHUNK;
        if !self.map.lazy() || cx < 0 || cy < 0 || cx * c >= self.map.w || cy * c >= self.map.h || !self.chunk_set.insert((cx, cy)) {
            return;
        }
        self.chunks_done.push((cx, cy));
        let seed = self.seed;
        let spawn_tile = ((self.spawn_mm.0 / TILE_MM) as i32, (self.spawn_mm.1 / TILE_MM) as i32);
        let mut idx = Vec::new();
        for ty in cy * c..((cy + 1) * c).min(self.map.h) {
            for tx in cx * c..((cx + 1) * c).min(self.map.w) {
                if let Some(kind) = self.map.node_for(seed, tx, ty) {
                    idx.push(self.nodes.len() as u32);
                    self.nodes.push(Node { kind, tx, ty, amount: kind.initial_amount() });
                }
                if wild && (tx - spawn_tile.0).abs().max((ty - spawn_tile.1).abs()) >= 15
                    && let Some(species) = wildlife::wild_at(seed, &self.map, tx, ty, spawn_tile) {
                        let id = self.wild.iter().map(|w| w.id + 1).max().unwrap_or(0);
                        let (x, y) = (tx as i64 * TILE_MM + TILE_MM / 2, ty as i64 * TILE_MM + TILE_MM / 2);
                        self.wild.push(Wild::new(id, species, x, y));
                    }
            }
        }
        if !idx.is_empty() {
            self.node_rows.insert((cx, cy), idx);
        }
        self.node_seq += 1;
        self.node_stamps.insert((cx, cy), self.node_seq);
    }

    /// In a world made in chunks: make what lies around everyone who walks it.
    fn grow_chunks(&mut self) {
        if !self.map.lazy() {
            return;
        }
        let at: Vec<(i64, i64)> = self.agents.iter().filter(|a| a.kind == AgentKind::Human && a.health > 0).map(|a| (a.x, a.y)).collect();
        for (x, y) in at {
            self.chunks_around(x, y, true);
        }
    }

    /// Nearest free land tile to the map center (square rings outward).
    fn find_spawn(&self) -> (i64, i64) {
        if crate::map::gen_v2(self.seed)
            && let Some(p) = self.find_good_spawn() {
                return p;
            }
        let (cx, cy) = (self.map.w / 2, self.map.h / 2);
        for r in 0..self.map.w.max(self.map.h) / 2 {
            for (dx, dy) in square_ring(r) {
                let (tx, ty) = (cx + dx, cy + dy);
                let ok = matches!(self.map.terrain(tx, ty), Some(Terrain::Grass | Terrain::Sand | Terrain::Forest));
                if ok && self.map.cave_accessible_spawn(tx, ty) && self.map.node_for(self.seed, tx, ty).is_none() {
                    return (tx as i64 * TILE_MM + TILE_MM / 2, ty as i64 * TILE_MM + TILE_MM / 2);
                }
            }
        }
        if let Some((x, y)) = self.map.cave_spawn_fallback() {
            return (i64::from(x) * TILE_MM + TILE_MM / 2, i64::from(y) * TILE_MM + TILE_MM / 2);
        }
        (cx as i64 * TILE_MM, cy as i64 * TILE_MM)
    }

    /// Wild animals inside a rectangle (mm), for culling when drawing. Uses the chunk index when it is
    /// current, so the cost follows the size of the view, not of the world.
    pub fn wild_in(&self, x0: i64, y0: i64, x1: i64, y1: i64) -> Vec<&Wild> {
        let inside = |w: &&Wild| w.x >= x0 && w.x <= x1 && w.y >= y0 && w.y <= y1;
        if self.wild_index.len != self.wild.len() {
            return self.wild.iter().filter(inside).collect();
        }
        let (c0, c1) = (chunk_of(x0, y0), chunk_of(x1, y1));
        let mut out = Vec::new();
        for cy in c0.1..=c1.1 {
            for cx in c0.0..=c1.0 {
                if let Some(b) = self.wild_index.buckets.get(&(cx, cy)) {
                    out.extend(b.iter().map(|&i| &self.wild[i as usize]).filter(inside));
                }
            }
        }
        out
    }

    /// Live nodes inside the tile rectangle `[x0, x1) x [y0, y1)` (for chunked rendering).
    pub fn nodes_in(&self, x0: i32, y0: i32, x1: i32, y1: i32) -> impl Iterator<Item = &Node> {
        let (a, b) = (node_chunk(x0, y0), node_chunk(x1 - 1, y1 - 1));
        let has_caves = crate::map::has_natural_caves(self.seed);
        (a.1..=b.1)
            .flat_map(move |cy| (a.0..=b.0).map(move |cx| (cx, cy)))
            .filter_map(move |c| self.node_rows.get(&c))
            .flat_map(move |v| v.iter().map(move |&i| &self.nodes[i as usize]))
            .filter(move |n| n.amount > 0 && (has_caves || n.kind != NodeKind::CaveMouth) && n.tx >= x0 && n.tx < x1 && n.ty >= y0 && n.ty < y1)
    }

    /// Live (non-depleted) node on a tile.
    pub fn node_at(&self, tx: i32, ty: i32) -> Option<NodeId> {
        if !self.map.in_bounds(tx, ty) {
            return None;
        }
        find_node(&self.nodes, &self.node_rows, tx, ty)
            .filter(|&i| {
                let n = &self.nodes[i as usize];
                n.amount > 0 && (n.kind != NodeKind::CaveMouth || crate::map::has_natural_caves(self.seed))
            })
            .map(NodeId)
    }

    pub fn spawn_agent(&mut self, x: i64, y: i64) -> AgentId {
        self.spawn_worker(AgentKind::Human, x, y)
    }

    /// A new human arrives near the spawn point; ids are deterministic (next free index).
    fn join_player(&mut self) {
        let n = self.agents.iter().filter(|a| a.kind == AgentKind::Human).count() as i64;
        let (sx, sy) = self.spawn_mm;
        self.spawn_agent(sx + (n % 5 - 2) * 1_500, sy + (n / 5 % 3) * 1_500);
    }

    pub fn spawn_worker(&mut self, kind: AgentKind, x: i64, y: i64) -> AgentId {
        let id = AgentId(self.agents.len() as u32);
        let mut agent = Agent::with_kind(id, kind, self.seed, x, y);
        // only people learn from dying, so only they need a birth time
        if kind == AgentKind::Human {
            agent.body.born_tick = self.tick;
        }
        self.agents.push(agent);
        id
    }

    pub fn day(&self) -> u64 {
        self.tick / TICKS_PER_DAY
    }

    pub fn knows(&self, d: Discovery) -> bool {
        self.known & d.bit() != 0
    }

    /// The sandbox starts with everything learned, seen and achieved.
    pub fn unlock_everything(&mut self) {
        self.known = u64::MAX;
        for m in Milestone::ALL {
            self.milestones |= m.bit();
        }
        for k in ItemKind::ALL {
            self.mark_seen(k);
        }
    }

    /// Developer aid (`--demo`): a tribe that has learned and seen nothing yet.
    pub fn forget_everything(&mut self) {
        self.known = 0;
        self.seen = 0;
        self.seen_hi = 0;
        self.milestones = 0;
    }

    /// Developer aid and tests: the tribe has learned this one thing.
    pub fn learn(&mut self, d: Discovery) {
        self.discover(d);
    }

    /// Developer aid (`--demo`): only the first `n` discoveries known, which sets the perception stage
    /// (`ALAZ_DEMO_STAGE`: 1 needs 4, 2 needs 11, 3 needs 21, 4 needs 32, 5 needs 43).
    pub fn learn_first(&mut self, n: u32) {
        self.known = if n >= 64 { u64::MAX } else { (1u64 << n) - 1 };
    }

    /// Developer aid (`--demo`): mark every discovery as known.
    pub fn learn_everything(&mut self) {
        self.known = u64::MAX;
    }

    /// The running craft minigame of an agent, if any.
    pub fn craft_view(&self, agent: AgentId) -> Option<CraftView> {
        let rules_now = self.rules_arc();
        let a = self.agents.get(agent.0 as usize)?;
        let Task::Craft { recipe, step, done, hits, salt, stack, n, .. } = a.task else { return None };
        let def = rules_now.recipes.get(recipe as usize)?;
        let mg = def.steps.get(step as usize)?;
        let g = craft_geometry(self.perception_level(), self.mastery(recipe as usize), mg, &a.inventory, self.seed, a.id, recipe, step, done, salt, &stack);
        Some(CraftView {
            mastery: self.mastery(recipe as usize) as u8,
            recipe: recipe as usize,
            step,
            steps: def.steps.len() as u8,
            kind: mg.kind,
            strikes: mg.strikes,
            done,
            hits,
            pos: timing_marker(self.tick, mg.period, done),
            center: g.center,
            half: g.half,
            span: g.span,
            power: g.power,
            power_half: g.power_half,
            tx: g.tx + if mg.kind == crate::rules::MinigameKind::Fit { fit_sway(self.tick).0 } else { 0 },
            ty: g.ty + if mg.kind == crate::rules::MinigameKind::Fit { fit_sway(self.tick).1 } else { 0 },
            stack: if mg.kind == crate::rules::MinigameKind::Knap {
                std::array::from_fn(|i| (knap_needed(self.seed, a.id, recipe, step, salt, i) as i8, stack[i].1))
            } else {
                stack
            },
            stack_n: n,
        })
    }

    /// Bit set of items ever held (for caches that depend on what is recognised).
    pub fn seen_bits(&self) -> (u128, u128) {
        (self.seen, self.seen_hi)
    }

    /// Developer aid and tests: pretend this item has been held.
    pub fn mark_seen(&mut self, k: ItemKind) {
        let i = k as u32;
        if i < 128 {
            self.seen |= 1u128 << i;
        } else {
            self.seen_hi |= 1u128 << (i - 128);
        }
    }

    /// Has anyone held this item yet?
    pub fn has_seen(&self, k: ItemKind) -> bool {
        let i = k as u32;
        if i < 128 {
            self.seen & (1u128 << i) != 0
        } else {
            self.seen_hi & (1u128 << (i - 128)) != 0
        }
    }

    /// How much the tribe understands of the world, 0..=1000, from what it has discovered, achieved and handled.
    /// It sharpens how things look and how they are named. Derived, never stored.
    pub fn perception_permille(&self) -> u32 {
        // each book printed (the first four) spreads what is known a little further
        let books = self.produced[ItemKind::Book as usize].min(4);
        let score = self.known.count_ones() + 2 * self.milestones.count_ones() + (self.seen.count_ones() + self.seen_hi.count_ones()) / 2 + 3 * books;
        (score * 1000 / PERCEPTION_FULL_SCORE).min(1000)
    }

    /// Practice with a recipe: +1 to its minigame targets for every 5 of its product the tribe has made, up to +4.
    pub fn mastery(&self, recipe: usize) -> u32 {
        let rules_now = self.rules_arc();
        let Some(first) = rules_now.recipes.get(recipe).and_then(|r| r.outputs.first()) else { return 0 };
        // once a book has been printed the tribe has its crafts written down: practice sinks in faster
        let per = if self.produced[ItemKind::Book as usize] > 0 { 3 } else { 5 };
        (self.produced[first.item as usize] / per).min(4)
    }

    /// Stages of perception 0..=5, from the animal view to the modern one.
    pub fn perception_level(&self) -> u8 {
        let p = self.perception_permille();
        PERCEPTION_STEPS.iter().rposition(|&t| p >= t).unwrap_or(0) as u8
    }

    /// Note that the nodes around (tx, ty) changed.
    pub(crate) fn touch_nodes(&mut self, tx: i32, ty: i32) {
        self.node_seq += 1;
        self.node_stamps.insert(node_chunk(tx, ty), self.node_seq);
    }

    /// When the nodes of the 64-tile region holding (tx, ty) last changed, with the whole set's version: a
    /// renderer's mesh of that ground is current while this is unchanged.
    pub fn node_stamp(&self, tx: i32, ty: i32) -> (u64, u64) {
        (self.node_version, self.node_stamps.get(&node_chunk(tx, ty)).copied().unwrap_or(0))
    }

    /// Mark a milestone reached (tests and tools in other crates).
    #[doc(hidden)]
    pub fn debug_reach(&mut self, m: Milestone) {
        self.milestones |= m.bit();
    }

    /// Every milestone reached, as bits (`Milestone::bit`).
    pub fn milestone_bits(&self) -> u64 {
        self.milestones
    }

    pub fn milestone_done(&self, m: Milestone) -> bool {
        self.milestones & m.bit() != 0
    }

    /// Set a node's remaining amount (used when loading a save and by tests), keeping the digest right.
    pub fn set_node_amount(&mut self, index: usize, amount: u16) {
        self.node_acc ^= node_contrib(index as u32, &self.nodes[index]);
        self.nodes[index].amount = amount;
        self.node_acc ^= node_contrib(index as u32, &self.nodes[index]);
        let (tx, ty) = (self.nodes[index].tx, self.nodes[index].ty);
        self.touch_nodes(tx, ty);
    }

    pub fn take_events(&mut self) -> Vec<Event> {
        // what happened since the last step is written down before it is handed over
        self.run_journal();
        self.journal_cursor = 0;
        std::mem::take(&mut self.events)
    }

    /// Is a lit campfire within `radius_mm` of the point?
    pub fn near_fire(&self, x: i64, y: i64, radius_mm: i64) -> bool {
        self.buildings
            .iter()
            .any(|b| b.kind.burns() && b.fuel > 0 && dist2(b.x, b.y, x, y) <= radius_mm * radius_mm)
    }

    /// Building whose footprint (plus a margin) contains the point.
    pub fn building_at(&self, x: i64, y: i64, margin_mm: i64) -> Option<usize> {
        let rules_now = self.rules_arc();
        let r = &*rules_now;
        self.buildings.iter().position(|b| {
            let rad = r.building(b.kind).radius_mm + margin_mm;
            dist2(b.x, b.y, x, y) <= rad * rad
        })
    }

    /// A worker (non-human agent) near the point, if any.
    pub fn worker_at(&self, x: i64, y: i64, radius_mm: i64) -> Option<usize> {
        self.agents
            .iter()
            .position(|a| a.kind.is_worker() && dist2(a.x, a.y, x, y) <= radius_mm * radius_mm)
    }

    /// A wild animal near the point, if any.
    pub fn wild_at(&self, x: i64, y: i64, radius_mm: i64) -> Option<u32> {
        self.wild.iter().find(|w| dist2(w.x, w.y, x, y) <= radius_mm * radius_mm).map(|w| w.id)
    }

    fn discover(&mut self, d: Discovery) {
        if !self.knows(d) {
            self.known |= d.bit();
            self.events.push(Event::Discovered(d));
        }
    }

    /// Terrain, overlap and resource checks for placing a building. Ignores cost and reach.
    pub fn can_place(&self, kind: BuildingKind, x: i64, y: i64) -> Result<(), Reject> {
        self.can_place_except(kind, x, y, None)
    }

    /// As `can_place`, ignoring one building (the one being moved).
    pub fn can_place_except(&self, kind: BuildingKind, x: i64, y: i64, skip: Option<usize>) -> Result<(), Reject> {
        let rules_now = self.rules_arc();
        let r = rules_now.building(kind).radius_mm;
        if kind == BuildingKind::WaterWheel
            && !self.map.water_within(x.div_euclid(TILE_MM) as i32, y.div_euclid(TILE_MM) as i32, 3)
        {
            return Err(Reject::NeedsWater);
        }
        // a mill wheel stands in a stream, like a water wheel
        if kind == BuildingKind::WaterMill && !self.map.water_within(x.div_euclid(TILE_MM) as i32, y.div_euclid(TILE_MM) as i32, 3) {
            return Err(Reject::NeedsWater);
        }
        // a well cannot be sunk into bare rock
        if kind == BuildingKind::Well && self.map.terrain_mm(x, y) == Some(Terrain::Rock) {
            return Err(Reject::Blocked);
        }
        for (ox, oy) in [(0, 0), (r, 0), (-r, 0), (0, r), (0, -r)] {
            if self.map.surface_cave_gap(((x + ox).div_euclid(TILE_MM)) as i32, ((y + oy).div_euclid(TILE_MM)) as i32) {
                return Err(Reject::Blocked);
            }
            match self.map.terrain_mm(x + ox, y + oy) {
                None | Some(Terrain::Water) => return Err(Reject::Blocked),
                _ => {}
            }
        }
        // a fire will not take on a puddle or on ice
        if kind.burns() && matches!(self.surface_at((x.div_euclid(TILE_MM)) as i32, (y.div_euclid(TILE_MM)) as i32), crate::surface::Surface::Puddle | crate::surface::Surface::Ice) {
            return Err(Reject::WetGround);
        }
        let defs = &*rules_now;
        for (bi, b) in self.buildings.iter().enumerate() {
            if Some(bi) == skip {
                continue;
            }
            let min = r + defs.building(b.kind).radius_mm + 200;
            if dist2(b.x, b.y, x, y) < min * min {
                return Err(Reject::Blocked);
            }
        }
        let (t0x, t1x) = ((x - r).div_euclid(TILE_MM) as i32, (x + r).div_euclid(TILE_MM) as i32);
        let (t0y, t1y) = ((y - r).div_euclid(TILE_MM) as i32, (y + r).div_euclid(TILE_MM) as i32);
        for ty in t0y - 1..=t1y + 1 {
            for tx in t0x - 1..=t1x + 1 {
                if let Some(id) = self.node_at(tx, ty) {
                    let (nx, ny) = self.nodes[id.0 as usize].center_mm();
                    let min = r + 400;
                    if dist2(nx, ny, x, y) < min * min {
                        return Err(Reject::Blocked);
                    }
                }
            }
        }
        Ok(())
    }

    pub(crate) fn reject(&mut self, agent: AgentId, why: Reject) {
        self.events.push(Event::Rejected(agent, why));
    }

    fn apply_command(&mut self, c: &Command) {
        let rules_now = self.rules_arc();
        let idx = c.agent.0 as usize;
        if idx >= self.agents.len() {
            return;
        }
        let id = c.agent;
        let (ax, ay) = (self.agents[idx].x, self.agents[idx].y);
        let kind_of_agent = self.agents[idx].kind;
        let human = kind_of_agent == AgentKind::Human;
        if let Some(cave) = self.agents[idx].cave_view() && command_needs_surface(&c.kind) {
            self.natural_leave_command(idx, cave);
            if self.agents[idx].cave_view().is_some_and(|c| c.leaving) {
                self.agents[idx].after_surface = Some(c.kind.clone());
            }
            return;
        }
        // whoever does something is up; a sprint key let go is not doing anything
        if self.agents[idx].is_asleep() && !matches!(c.kind, CommandKind::Sleep { .. } | CommandKind::SetSprint { on: false }) {
            self.agents[idx].sleep.asleep = false;
        }
        match &c.kind {
            CommandKind::Join => {}
            CommandKind::MoveTo { x, y } | CommandKind::MoveToFloor { position: crate::cave_terrain::WorldPoint { x_mm: x, y_mm: y, .. } } => {
                if !(0..i64::from(self.map.w) * TILE_MM).contains(x) || !(0..i64::from(self.map.h) * TILE_MM).contains(y) {
                    return;
                }
                let a = &mut self.agents[idx];
                a.after_surface = None;
                a.after_entry = None;
                a.floor_target = match c.kind {
                    CommandKind::MoveToFloor { position } => Some(position.z_mm),
                    _ => None,
                };
                if matches!(self.agents[idx].task, Task::Craft { .. }) && human {
                    self.events.push(Event::CraftAbandoned(id));
                }
                self.agents[idx].task = Task::Move { x: *x, y: *y };
                if let Some(cv) = &mut self.agents[idx].passage {
                    cv.leaving = false;
                }
                if let CommandKind::MoveToFloor { position } = c.kind {
                    self.route_to_floor(idx, position);
                }
            }
            CommandKind::Walk { x, y } => {
                self.agents[idx].after_surface = None;
                self.agents[idx].after_entry = None;
                self.agents[idx].floor_target = None;
                if matches!(self.agents[idx].task, Task::Craft { .. }) && human {
                    self.events.push(Event::CraftAbandoned(id));
                }
                self.agents[idx].task = Task::Walk { x: *x, y: *y };
                if let Some(cv) = &mut self.agents[idx].passage {
                    cv.leaving = false;
                }
            }
            CommandKind::Jump => self.jump(idx),
            CommandKind::Split { body } => {
                if kind_of_agent.can_harvest() && self.bodies.iter().any(|b| b.id == *body && b.kind == crate::physics::BodyKind::Tree && b.wood > 0) {
                    self.agents[idx].task = Task::Split { body: *body, progress: 0 };
                }
            }
            CommandKind::Pick { body } => {
                if kind_of_agent.can_harvest() && self.bodies.iter().any(|b| b.id == *body && b.kind == crate::physics::BodyKind::Piece) {
                    self.agents[idx].task = Task::Pick { body: *body, progress: 0 };
                }
            }
            CommandKind::Gather { node } => {
                // (a cave mouth is entered, not worked from outside)
                if kind_of_agent.can_harvest() && self.nodes.get(node.0 as usize).is_some_and(|n| n.amount > 0 && n.kind != NodeKind::CaveMouth) {
                    if let Err(why) = gate_check_in(&rules_now, &self.nodes[node.0 as usize], kind_of_agent, &self.agents[idx].inventory) {
                        return self.reject(id, why);
                    }
                    self.agents[idx].task = Task::Gather { node: *node, progress: 0 };
                }
            }
            CommandKind::CaveDig { tx, ty } => self.cave_dig_command(idx, *tx, *ty),
            CommandKind::SetSprint { on } => {
                let a = &mut self.agents[idx];
                if human {
                    // winded people cannot start running until they have caught some breath
                    a.sprint = *on && a.stamina >= SPRINT_MIN_START && a.can_run();
                    a.fly = *on && self.settings.difficulty == Difficulty::Creative && a.passage.is_none();
                }
            }
            CommandKind::Fish { tx, ty } => {
                if !human || self.map.terrain(*tx, *ty) != Some(Terrain::Water) {
                    return;
                }
                let inv = &self.agents[idx].inventory;
                if inv.get(ItemKind::FishingRod) == 0 && inv.get(ItemKind::Spear) == 0 {
                    return self.reject(id, Reject::NoMaterials);
                }
                match crate::map::school_near(&self.map, *tx, *ty, 3) {
                    Some(_) => self.agents[idx].task = Task::Fish { tx: *tx, ty: *ty, progress: 0 },
                    None => self.reject(id, Reject::NoFish),
                }
            }
            CommandKind::Drink { tx, ty } => {
                if human && self.map.terrain(*tx, *ty) == Some(Terrain::Water) {
                    self.agents[idx].task = Task::Drink { tx: *tx, ty: *ty };
                }
            }
            CommandKind::Eat { item } if matches!(item, ItemKind::WoodenLeg | ItemKind::HookHand | ItemKind::Lens | ItemKind::EarTrumpet) => {
                let a = &mut self.agents[idx];
                let part = match item {
                    ItemKind::WoodenLeg => BodyPart::Leg,
                    ItemKind::HookHand => BodyPart::Arm,
                    ItemKind::Lens => BodyPart::Eye,
                    _ => BodyPart::Ear,
                };
                if human && a.inventory.get(*item) > 0 && a.fit(part) {
                    a.inventory.counts[*item as usize] -= 1;
                }
            }
            CommandKind::Eat { item: ItemKind::Splint } => {
                let a = &mut self.agents[idx];
                if human && a.broken > 0 && a.inventory.get(ItemKind::Splint) > 0 {
                    a.inventory.counts[ItemKind::Splint as usize] -= 1;
                    // bound up, the bone knits in a third of the time
                    a.broken /= 3;
                    a.body.splint();
                    a.health = (a.health + 300).min(MAX_STAT);
                }
            }
            CommandKind::Eat { item } if matches!(item, ItemKind::Herb | ItemKind::Bandage) => {
                let a = &mut self.agents[idx];
                let n = &mut a.inventory.counts[*item as usize];
                if human && *n > 0 {
                    *n -= 1;
                    if *item == ItemKind::Herb {
                        // bitter herbs settle the stomach
                        a.sick = (a.sick - 3_000).max(0);
                        a.body.treat();
                        a.health = (a.health + 300).min(MAX_STAT);
                    } else {
                        a.injury = 0;
                        a.health = (a.health + 600).min(MAX_STAT);
                    }
                }
            }
            CommandKind::Eat { item } if matches!(item, ItemKind::Alcohol | ItemKind::Soap) => {
                let a = &mut self.agents[idx];
                let n = &mut a.inventory.counts[*item as usize];
                if human && *n > 0 {
                    *n -= 1;
                    a.body.treat();
                    if *item == ItemKind::Alcohol {
                        // spirit on a wound and a mouthful for the stomach: the wound is clean, the sickness eases
                        a.injury = 0;
                        a.sick = (a.sick - 2_500).max(0);
                        a.health = (a.health + 450).min(MAX_STAT);
                    } else {
                        // washed hands and clothes keep the sickness off
                        a.sick = (a.sick - 1_500).max(0);
                        a.health = (a.health + 100).min(MAX_STAT);
                    }
                }
            }
            CommandKind::Eat { item: ItemKind::WaterPot } => {
                let a = &mut self.agents[idx];
                if human && a.inventory.counts[ItemKind::WaterPot as usize] > 0 && a.thirst < MAX_STAT {
                    a.inventory.counts[ItemKind::WaterPot as usize] -= 1;
                    a.inventory.counts[ItemKind::Pot as usize] += 1;
                    a.thirst = (a.thirst + WATER_POT_DRINK).min(MAX_STAT);
                }
            }
            CommandKind::Eat { item } => {
                let food = match item {
                    ItemKind::Berries => BERRY_FOOD,
                    ItemKind::RawMeat => RAW_MEAT_FOOD,
                    ItemKind::CookedMeat => COOKED_MEAT_FOOD,
                    ItemKind::RawFish => RAW_MEAT_FOOD * 2 / 3,
                    ItemKind::CookedFish => COOKED_MEAT_FOOD * 4 / 5,
                    ItemKind::Bread => BREAD_FOOD,
                    ItemKind::Soup => SOUP_FOOD,
                    ItemKind::DriedBerries => DRIED_BERRIES_FOOD,
                    ItemKind::Jerky => JERKY_FOOD,
                    ItemKind::SmokedMeat => SMOKED_MEAT_FOOD,
                    ItemKind::SmokedFish => SMOKED_FISH_FOOD,
                    ItemKind::Bulgur => BULGUR_FOOD,
                    _ => return,
                };
                let a = &mut self.agents[idx];
                let n = &mut a.inventory.counts[*item as usize];
                if human && *n > 0 && a.hunger < MAX_STAT {
                    *n -= 1;
                    a.hunger = (a.hunger + food).min(MAX_STAT);
                    for (g, add) in food_groups(*item).iter().enumerate() {
                        a.nutrition[g] = (a.nutrition[g] + add).min(1000);
                    }
                    match item {
                        // raw meat makes you sick; a hot meal helps you get over it
                        ItemKind::RawMeat => a.sick = a.sick.max(a.sickness(RAW_MEAT_SICK_TICKS)),
                        ItemKind::CookedMeat | ItemKind::CookedFish | ItemKind::SmokedMeat | ItemKind::SmokedFish => a.sick /= 2,
                        // raw fish less so than raw meat
                        ItemKind::RawFish => a.sick = a.sick.max(a.sickness(RAW_MEAT_SICK_TICKS / 2)),
                        _ => {}
                    }
                }
            }
            CommandKind::Hunt { wild } => {
                let prey = self.wild.iter().any(|w| w.id == *wild && w.species.huntable());
                if !human || !prey {
                    return;
                }
                if self.agents[idx].inventory.get(ItemKind::Spear) == 0 {
                    return self.reject(id, Reject::NoMaterials);
                }
                self.agents[idx].task = Task::Hunt { wild: *wild, progress: 0, chase: 0 };
            }
            CommandKind::Combine { items } => {
                if !human {
                    return;
                }
                let mut want = [0u16; ItemKind::COUNT];
                let mut any = false;
                for &i in items.iter() {
                    if let Some(k) = ItemKind::ALL.get(i as usize) {
                        want[*k as usize] += 1;
                        any = true;
                    }
                }
                if !any {
                    return;
                }
                let short = (0..ItemKind::COUNT).any(|k| want[k] > self.agents[idx].inventory.counts[k]);
                if short {
                    return self.reject(id, Reject::NoMaterials);
                }
                let found = rules_now.recipes.iter().position(|r| {
                    r.station.is_none() && r.ticks == 0 && {
                        let mut need = [0u16; ItemKind::COUNT];
                        for i in &r.inputs {
                            need[i.item as usize] += i.n;
                        }
                        need == want
                    }
                });
                match found {
                    Some(r) => {
                        let d = rules_now.recipes[r].discovery;
                        self.discover(d);
                        self.apply_command(&Command { agent: id, kind: CommandKind::Craft { recipe: crate::command::RecipeId(r as u16) } });
                    }
                    None => self.reject(id, Reject::NoIdea),
                }
            }
            CommandKind::Craft { recipe } => {
                let Some(def) = rules_now.recipes.get(recipe.0 as usize) else { return };
                if !human || def.station.is_some() || def.ticks != 0 {
                    return;
                }
                if !self.knows(def.discovery) {
                    return self.reject(id, Reject::NotLearned);
                }
                if self.settings.difficulty == Difficulty::Creative {
                    // the sandbox: no materials, no station, no hand-work; always the finest result
                    let inv = &mut self.agents[idx].inventory;
                    inv.give(&def.outputs);
                    for o in &def.outputs {
                        self.produced[o.item as usize] += o.n as u32;
                    }
                    if let Some(first) = def.outputs.first().filter(|_| def.fine_bonus > 0) {
                        self.agents[idx].inventory.give(&[ItemCount { item: first.item, n: def.fine_bonus }]);
                        self.produced[first.item as usize] += def.fine_bonus as u32;
                    }
                    self.events.push(Event::Crafted { agent: id, recipe: recipe.0, quality: 2 });
                    return;
                }
                let inv = &mut self.agents[idx].inventory;
                if !inv.has(&def.inputs) {
                    return self.reject(id, Reject::NoMaterials);
                }
                if def.needs.iter().any(|&k| inv.get(k) == 0) {
                    return self.reject(id, if def.needs.contains(&ItemKind::Flint) { Reject::NoFlint } else { Reject::NoMaterials });
                }
                if let Some(at) = def.near {
                    let close = self.buildings.iter().any(|b| b.kind == at && dist2(b.x, b.y, ax, ay) <= USE_RADIUS_MM * USE_RADIUS_MM);
                    if !close {
                        return self.reject(id, Reject::NeedsStation(at));
                    }
                }
                let inv = &mut self.agents[idx].inventory;
                if def.steps.iter().any(|m| m.strikes > 0) {
                    // played as minigames; materials are only used up when the last step ends
                    self.agents[idx].task = Task::Craft { recipe: recipe.0, step: 0, done: 0, hits: 0, idle: 0, salt: (self.tick & 0xffff) as u16, score: 0, stack: [(0, 0); 8], n: 0 };
                    return;
                }
                inv.take(&def.inputs);
                inv.give(&def.outputs);
                for o in &def.outputs {
                    self.produced[o.item as usize] += o.n as u32;
                }
            }
            CommandKind::Strike | CommandKind::StrikeAt { .. } | CommandKind::StrikeLoose { .. } | CommandKind::PlaceAt { .. } | CommandKind::Tighten { .. } | CommandKind::Rub { .. } => {
                if !human {
                    return;
                }
                let Task::Craft { recipe, step, done, hits, salt, score, stack, n, .. } = self.agents[idx].task else { return };
                let (mut stack, mut n) = (stack, n);
                let def = &rules_now.recipes[recipe as usize];
                let Some(mg) = def.steps.get(step as usize) else { return };
                let g = craft_geometry(self.perception_level(), self.mastery(recipe as usize), mg, &self.agents[idx].inventory, self.seed, id, recipe, step, done, salt, &stack);
                use crate::rules::MinigameKind;
                // how well the strike went: 100 dead on, 60 inside the zone, 25 just off, 0 miss
                let band = |off: u32, half: u32| -> u16 {
                    if off * 2 <= half {
                        100
                    } else if off <= half {
                        60
                    } else if off * 10 <= half * 16 {
                        25
                    } else {
                        0
                    }
                };
                let points: u16 = match (&c.kind, mg.kind) {
                    (CommandKind::Strike, MinigameKind::Timing) => {
                        // dead centre is clean work; the edge of the zone does, but roughly; just off only dents it
                        let off = timing_marker(self.tick, mg.period, done).abs_diff(g.center);
                        if off * 3 <= g.half {
                            100
                        } else if off <= g.half {
                            75
                        } else if off * 2 <= g.half * 3 {
                            25
                        } else {
                            0
                        }
                    }
                    (CommandKind::StrikeAt { angle, power } | CommandKind::StrikeLoose { angle, power }, MinigameKind::Knap) => {
                        // too hard a blow, or any blow at a stone that is not held fast, can break the stone itself
                        let loose = matches!(c.kind, CommandKind::StrikeLoose { .. });
                        let over = (*power as u32).min(100).saturating_sub(g.power + g.power_half);
                        let mut pct = (over * 2).min(60) + if loose { 40 } else { 0 };
                        if self.settings.difficulty.gentle() {
                            pct /= 2;
                        }
                        let roll = crate::rng::hash2(self.seed ^ 0xB4EA4, id.0 as i32, (self.tick % 1_000_000) as i32) % 100;
                        if (roll as u32) < pct {
                            if let Some(first) = def.inputs.first() {
                                self.agents[idx].inventory.take(&[ItemCount { item: first.item, n: 1 }]);
                                self.events.push(Event::Broke { agent: id, item: first.item });
                            }
                            self.events.push(Event::Struck { agent: id, hit: false });
                            self.agents[idx].task = Task::Idle;
                            return;
                        }
                        if loose {
                            // it slips out of the hand: the blow lands nowhere
                            0
                        } else {
                        // the flake comes off the sector that was aimed at; too deep a cut ruins it for good
                        // a strike close enough to the mark lands on the intended facet, a wild one on whatever it hit
                        let near = angle_diff(*angle as u32, g.center) * 10 <= g.half * 16;
                        let sector = (if near { g.center as usize } else { *angle as usize % 360 }) / 45;
                        let depth = (*power).min(100) as i32 / 2;
                        let excess = knap_needed(self.seed, id, recipe, step, salt, sector) - stack[sector].1 as i32;
                        let ruined = depth > excess + 8;
                        let (ea, ep) = (angle_diff(*angle as u32, g.center), (*power as u32).min(100).abs_diff(g.power));
                        let p = if ruined {
                            0
                        } else if ea <= g.half / 2 && ep <= g.power_half / 2 {
                            100
                        } else if ea <= g.half && ep <= g.power_half {
                            60
                        } else if ea * 10 <= g.half * 16 && ep * 10 <= g.power_half * 16 {
                            25
                        } else {
                            0
                        };
                        let taken = if p >= 60 { depth } else if p > 0 { depth / 2 } else { depth / 3 };
                        stack[sector].1 = (stack[sector].1 as i32 + taken).min(255) as u8;
                        p
                        }
                    }
                    (CommandKind::PlaceAt { x, y }, MinigameKind::Fit) => {
                        let (sx, sy) = fit_sway(self.tick);
                        let (dx, dy) = ((*x).clamp(-100, 100) as i64 - (g.tx + sx) as i64, (*y).clamp(-100, 100) as i64 - (g.ty + sy) as i64);
                        let d2 = dx * dx + dy * dy;
                        let h = g.half as i64;
                        if d2 * 4 <= h * h {
                            100
                        } else if d2 <= h * h {
                            60
                        } else if d2 * 100 <= h * h * 256 {
                            25
                        } else {
                            0
                        }
                    }
                    (CommandKind::PlaceAt { x, y }, MinigameKind::Trim) => {
                        let (dx, dy) = ((*x).clamp(-100, 100) as i64 - g.tx as i64, (*y).clamp(-100, 100) as i64 - g.ty as i64);
                        let d2 = dx * dx + dy * dy;
                        let h = g.half as i64;
                        if d2 * 4 <= h * h {
                            100
                        } else if d2 <= h * h {
                            60
                        } else if d2 * 100 <= h * h * 256 {
                            25
                        } else {
                            0
                        }
                    }
                    // rubbing: without the other hand holding the piece it only slides about
                    (CommandKind::Rub { pace, grip }, MinigameKind::Rub) => {
                        if *grip {
                            band((*pace as u32).min(100).abs_diff(g.power), g.power_half)
                        } else {
                            0
                        }
                    }
                    (CommandKind::Tighten { power }, MinigameKind::Tension) => band((*power as u32).min(100).abs_diff(g.power), g.power_half),
                    (CommandKind::PlaceAt { x, .. }, MinigameKind::Stack) => {
                        // drop the next piece at this sideways position; it either holds or the pile gives way
                        let c = (*x).clamp(-100, 100) as i32;
                        match stack_margin(&stack[..n as usize], g.half, c, g.span) {
                            None => 0,
                            Some(m) => {
                                if (n as usize) < stack.len() {
                                    stack[n as usize] = (c as i8, g.span as u8);
                                    n += 1;
                                }
                                if m >= 45 {
                                    100
                                } else if m >= 20 {
                                    60
                                } else {
                                    25
                                }
                            }
                        }
                    }
                    _ => return, // the wrong kind of input for this step
                };
                let hit = points >= 60;
                self.events.push(Event::Struck { agent: id, hit });
                let (done, hits, score) = (done + 1, hits + hit as u8, score + points);
                if done < mg.strikes {
                    self.agents[idx].task = Task::Craft { recipe, step, done, hits, idle: 0, salt, score, stack, n };
                    return;
                }
                if (step as usize) + 1 < def.steps.len() {
                    self.agents[idx].task = Task::Craft { recipe, step: step + 1, done: 0, hits, idle: 0, salt, score, stack: [(0, 0); 8], n: 0 };
                    return;
                }
                self.agents[idx].task = Task::Idle;
                if !self.agents[idx].inventory.has(&def.inputs) {
                    return self.reject(id, Reject::NoMaterials);
                }
                // average points per strike over every step: 92+ is fine work, 60+ is good
                let avg = score as u32 / def.total_strikes().max(1);
                let mut quality = if avg >= 92 { 2 } else if avg >= 60 { 1 } else { 0 };
                let roll = crate::rng::hash2(self.seed ^ 0xC4AF7, id.0 as i32, (self.tick % 1_000_000) as i32) % 100;
                if quality == 1 && roll < LUCK_UPGRADE_PERCENT {
                    quality = 2;
                } else if quality == 0 && roll < LUCK_RESCUE_PERCENT {
                    quality = 1;
                }
                let forgiving = self.settings.difficulty.gentle();
                // a clay mould cracks now and then (one cast in three when forgiving), always when it is realistic
                let cracks = crate::rng::hash2(self.seed ^ 0x3017D, id.0 as i32, (self.tick % 1_000_000) as i32) % 1000 < if forgiving { 333 } else { 1000 };
                let inv = &mut self.agents[idx].inventory;
                inv.take(&def.inputs);
                if quality > 0 {
                    inv.give(&def.outputs);
                    for o in &def.outputs {
                        self.produced[o.item as usize] += o.n as u32;
                    }
                    if quality == 2 && def.fine_bonus > 0
                        && let Some(first) = def.outputs.first() {
                            inv.give(&[ItemCount { item: first.item, n: def.fine_bonus }]);
                            self.produced[first.item as usize] += def.fine_bonus as u32;
                        }
                    if let Some(m) = def.mold.filter(|_| !cracks) {
                        inv.give(&[ItemCount { item: m, n: 1 }]);
                    }
                } else if !def.fail_returns.is_empty() {
                    inv.give(&def.fail_returns);
                } else if forgiving {
                    // a botched job is not all waste: about half the materials can be used again
                    let back: Vec<ItemCount> = def.inputs.iter().map(|c| ItemCount { item: c.item, n: c.n / 2 }).filter(|c| c.n > 0).collect();
                    inv.give(&back);
                }
                self.events.push(Event::Crafted { agent: id, recipe, quality });
            }
            CommandKind::Build { kind, x, y } => {
                let (kind, x, y) = (*kind, *x, *y);
                let def = rules_now.building(kind);
                if !human {
                    return;
                }
                if kind == BuildingKind::MineShaft && deposits_near(self.seed, (x / 1000) as i32, (y / 1000) as i32, 4).is_empty() {
                    return self.reject(id, Reject::NoDeposit);
                }
                if !self.knows(def.discovery) {
                    return self.reject(id, Reject::NotLearned);
                }
                if dist2(ax, ay, x, y) > BUILD_RADIUS_MM * BUILD_RADIUS_MM {
                    return self.reject(id, Reject::TooFar);
                }
                let free = self.settings.difficulty == Difficulty::Creative;
                let crane = self.crane_near(x, y);
                let cost: Vec<ItemCount> = def.priced(crane, |c| self.agents[idx].inventory.has(c)).unwrap_or_else(|| def.priced(crane, |_| true).unwrap_or_default());
                if !free && !self.agents[idx].inventory.has(&cost) {
                    return self.reject(id, Reject::NoMaterials);
                }
                if !free && def.needs.iter().any(|&k| self.agents[idx].inventory.get(k) == 0) {
                    return self.reject(id, if def.needs.contains(&ItemKind::Flint) { Reject::NoFlint } else { Reject::NoMaterials });
                }
                if let Err(why) = self.can_place(kind, x, y) {
                    return self.reject(id, why);
                }
                if !free {
                    self.agents[idx].inventory.take(&cost);
                }
                // wet earth is hard to light on: the fire starts with half the fuel
                let damp = self.surface_at((x.div_euclid(TILE_MM)) as i32, (y.div_euclid(TILE_MM)) as i32) == crate::surface::Surface::Mud;
                let fuel = if kind.burns() { if damp { FIRE_FUEL_START / 2 } else { FIRE_FUEL_START } } else { 0 };
                self.buildings.push(Building { fuel, ..Building::new(kind, x, y) });
                self.obstacles.block_footprint(&self.map, x, y, def.radius_mm);
                self.obstacles.built_for = self.buildings.len();
                self.events.push(Event::Built { kind, x, y });
            }
            CommandKind::Camp => {
                if human {
                    self.do_camp(idx);
                }
            }
            CommandKind::Sleep { on } => {
                if human {
                    self.do_sleep(idx, *on);
                }
            }
            CommandKind::SetGoal { goal } => {
                let goal = *goal;
                self.set_goal(idx, goal);
            }
            CommandKind::Give { item, n } => {
                if human && self.settings.difficulty == Difficulty::Creative {
                    let inv = &mut self.agents[idx].inventory;
                    inv.give(&[ItemCount { item: *item, n: (*n).min(999) as _ }]);
                    self.mark_seen(*item);
                }
            }
            CommandKind::SetClock { minute } => {
                if human && self.settings.difficulty == Difficulty::Creative {
                    let day = self.tick / crate::time::TICKS_PER_DAY * crate::time::TICKS_PER_DAY;
                    let mut t = day + crate::time::tick_of_minute(*minute as u32);
                    if t <= self.tick {
                        t += crate::time::TICKS_PER_DAY;
                    }
                    self.tick = t;
                }
            }
            CommandKind::SkipToWeather { sky } => {
                if human && self.settings.difficulty == Difficulty::Creative {
                    use crate::time::Weather;
                    let want = match sky {
                        0 => Weather::Clear,
                        1 => Weather::Rain,
                        _ => Weather::Snow,
                    };
                    let days = self.settings.season_days as u64;
                    // the sky changes in blocks of four hours; look ahead up to two years for the next one that fits
                    let block = crate::time::TICKS_PER_DAY / 6;
                    let mut t = (self.tick / block + 1) * block;
                    let end = t + crate::time::TICKS_PER_DAY * days * 8;
                    while t < end && crate::time::weather(self.seed, t, days) != want {
                        t += block;
                    }
                    if t < end {
                        self.tick = t;
                    }
                }
            }
            CommandKind::SkipSeason => {
                if human && self.settings.difficulty == Difficulty::Creative {
                    let span = crate::time::TICKS_PER_DAY * self.settings.season_days as u64;
                    self.tick = (self.tick / span + 1) * span;
                }
            }
            CommandKind::Turn { building } => {
                let i = *building as usize;
                if !human || i >= self.buildings.len() {
                    return;
                }
                if dist2(ax, ay, self.buildings[i].x, self.buildings[i].y) > BUILD_RADIUS_MM * BUILD_RADIUS_MM {
                    return self.reject(id, Reject::TooFar);
                }
                self.buildings[i].facing = (self.buildings[i].facing + 1) & 3;
            }
            CommandKind::Relocate { building, x, y } => {
                let (i, x, y) = (*building as usize, *x, *y);
                if !human || i >= self.buildings.len() {
                    return;
                }
                let (ox, oy) = (self.buildings[i].x, self.buildings[i].y);
                if dist2(ax, ay, x, y) > BUILD_RADIUS_MM * BUILD_RADIUS_MM || dist2(ax, ay, ox, oy) > BUILD_RADIUS_MM * BUILD_RADIUS_MM {
                    return self.reject(id, Reject::TooFar);
                }
                // checked as if it were not standing where it is now
                if let Err(why) = self.can_place_except(self.buildings[i].kind, x, y, Some(i)) {
                    return self.reject(id, why);
                }
                self.buildings[i].x = x;
                self.buildings[i].y = y;
                self.obstacles.built_for = usize::MAX;
                self.sync_obstacles();
            }
            CommandKind::StartJob { building, recipe } => {
                let Some(def) = rules_now.recipes.get(recipe.0 as usize) else { return };
                let Some(b) = self.buildings.get_mut(*building as usize) else { return };
                if !human || def.station != Some(b.kind) {
                    return;
                }
                if dist2(ax, ay, b.x, b.y) > USE_RADIUS_MM * USE_RADIUS_MM {
                    return self.reject(id, Reject::TooFar);
                }
                if b.job.is_some() {
                    return self.reject(id, Reject::Busy);
                }
                if self.known & def.discovery.bit() == 0 {
                    return self.reject(id, Reject::NotLearned);
                }
                if let Some(kind) = def.spawns.filter(|_| b.kind == BuildingKind::Pen)
                    && !pair_in_pen(&self.agents, kind, b.x, b.y) {
                        return self.reject(id, Reject::NeedsPair);
                    }
                // what was loaded into the station counts first, the pack makes up the rest
                let inv = &mut self.agents[idx].inventory;
                if !def.inputs.iter().all(|c| b.input[c.item as usize] + inv.get(c.item) >= c.n) {
                    return self.reject(id, Reject::NoMaterials);
                }
                for c in &def.inputs {
                    let from_station = b.input[c.item as usize].min(c.n);
                    b.input[c.item as usize] -= from_station;
                    inv.counts[c.item as usize] -= c.n - from_station;
                }
                b.job = Some(Job { recipe: recipe.0, remaining: def.ticks });
            }
            CommandKind::Deposit { building } => {
                let Some(b) = self.buildings.get_mut(*building as usize) else { return };
                if dist2(ax, ay, b.x, b.y) > USE_RADIUS_MM * USE_RADIUS_MM {
                    return self.reject(id, Reject::TooFar);
                }
                deposit_into(&rules_now, &mut self.agents[idx].inventory, b, None);
            }
            CommandKind::Load { building, item, n } => {
                let Some(b) = self.buildings.get_mut(*building as usize) else { return };
                if dist2(ax, ay, b.x, b.y) > USE_RADIUS_MM * USE_RADIUS_MM {
                    return self.reject(id, Reject::TooFar);
                }
                deposit_into(&rules_now, &mut self.agents[idx].inventory, b, Some((*item, *n)));
            }
            CommandKind::Unload { building, item } => {
                let cap = self.agents[idx].capacity();
                let Some(b) = self.buildings.get_mut(*building as usize) else { return };
                if dist2(ax, ay, b.x, b.y) > USE_RADIUS_MM * USE_RADIUS_MM {
                    return self.reject(id, Reject::TooFar);
                }
                let inv = &mut self.agents[idx].inventory;
                let take = b.input[*item as usize].min(cap.saturating_sub(inv.load()));
                if take == 0 && b.input[*item as usize] > 0 {
                    return self.reject(id, Reject::PackFull);
                }
                b.input[*item as usize] -= take;
                inv.counts[*item as usize] += take;
            }
            CommandKind::Collect { building, item } => {
                let cap = self.agents[idx].capacity();
                let Some(b) = self.buildings.get_mut(*building as usize) else { return };
                if dist2(ax, ay, b.x, b.y) > USE_RADIUS_MM * USE_RADIUS_MM {
                    return self.reject(id, Reject::TooFar);
                }
                collect_from(&mut self.agents[idx].inventory, cap, b, *item);
            }
            CommandKind::SetAuto { building, recipe } => {
                let Some(b) = self.buildings.get_mut(*building as usize) else { return };
                match recipe {
                    None => b.auto = None,
                    Some(r) => {
                        let Some(def) = rules_now.recipes.get(r.0 as usize) else { return };
                        if def.station != Some(b.kind) {
                            return;
                        }
                        if self.known & def.discovery.bit() == 0 {
                            return self.reject(id, Reject::NotLearned);
                        }
                        b.auto = Some(r.0);
                    }
                }
            }
            CommandKind::Refuel { building } => {
                let Some(b) = self.buildings.get_mut(*building as usize) else { return };
                if !b.kind.burns() {
                    return;
                }
                if dist2(ax, ay, b.x, b.y) > USE_RADIUS_MM * USE_RADIUS_MM {
                    return self.reject(id, Reject::TooFar);
                }
                // embers keep a fire going; a dead one has to be struck alight again
                if b.fuel == 0 && self.agents[idx].inventory.get(ItemKind::Flint) == 0 {
                    return self.reject(id, Reject::NoFlint);
                }
                let wood = &mut self.agents[idx].inventory.counts[ItemKind::Wood as usize];
                if *wood == 0 {
                    return self.reject(id, Reject::NoMaterials);
                }
                // as much wood as the fire will take (one log at least), not one log a click
                let room = (FIRE_FUEL_MAX.saturating_sub(b.fuel) / FIRE_FUEL_PER_WOOD).max(1) as u16;
                let n = room.min(*wood);
                *wood -= n;
                b.fuel = (b.fuel + FIRE_FUEL_PER_WOOD * n as u32).min(FIRE_FUEL_MAX);
            }
            CommandKind::Tame { wild } => {
                if !human || !self.wild.iter().any(|w| w.id == *wild && w.species.tamed().is_some()) {
                    return;
                }
                if self.agents[idx].inventory.get(ItemKind::Berries) == 0 {
                    return self.reject(id, Reject::NoMaterials);
                }
                self.agents[idx].task = Task::Tame { wild: *wild, progress: 0 };
            }
            CommandKind::Feed { target } => {
                let t = target.0 as usize;
                if !human || t >= self.agents.len() {
                    return;
                }
                let tk = self.agents[t].kind;
                let Some(item) = tk.upkeep_item() else { return };
                if dist2(ax, ay, self.agents[t].x, self.agents[t].y) > USE_RADIUS_MM * USE_RADIUS_MM {
                    return self.reject(id, Reject::TooFar);
                }
                let have = &mut self.agents[idx].inventory.counts[item as usize];
                if *have == 0 {
                    return self.reject(id, Reject::NoMaterials);
                }
                *have -= 1;
                self.agents[t].hunger = (self.agents[t].hunger + tk.upkeep_gain()).min(MAX_STAT);
            }
            CommandKind::Hitch { worker, item } => {
                let t = worker.0 as usize;
                if !human || t >= self.agents.len() || !matches!(item, ItemKind::Cart | ItemKind::Plow) {
                    return;
                }
                if !matches!(self.agents[t].kind, AgentKind::Ox | AgentKind::Horse) || self.agents[t].inventory.get(*item) > 0 {
                    return self.reject(id, Reject::CannotHitch);
                }
                if dist2(ax, ay, self.agents[t].x, self.agents[t].y) > USE_RADIUS_MM * USE_RADIUS_MM {
                    return self.reject(id, Reject::TooFar);
                }
                if self.agents[idx].inventory.counts[*item as usize] == 0 {
                    return self.reject(id, Reject::NoMaterials);
                }
                self.agents[idx].inventory.counts[*item as usize] -= 1;
                self.agents[t].inventory.counts[*item as usize] += 1;
            }
            CommandKind::Design { inputs, output } => {
                // at a running computer only
                let live = self.electric_live();
                let at = self.buildings.iter().zip(&live).any(|(b, &on)| on && b.kind == BuildingKind::Computer && dist2(b.x, b.y, ax, ay) <= USE_RADIUS_MM * USE_RADIUS_MM);
                if !human || !at {
                    return self.reject(id, Reject::NeedsStation(BuildingKind::Computer));
                }
                match self.design_recipe(inputs, *output) {
                    Ok(text) => {
                        let base = self.custom_rules.as_ref().map_or_else(|| crate::rules::Rules::base_text().to_string(), |(t, _)| t.clone());
                        if self.set_custom_rules(format!("{base}{text}")).is_err() {
                            self.reject(id, Reject::Unbalanced)
                        }
                    }
                    Err(why) => self.reject(id, why),
                }
            }
            CommandKind::Drop { item, n } => {
                let have = self.agents[idx].inventory.get(*item);
                let n = (*n).min(have).min(MAX_DROP);
                if n == 0 || !kind_of_agent.can_harvest() {
                    return;
                }
                self.agents[idx].inventory.counts[*item as usize] -= n;
                let seed = self.seed;
                let tick = self.tick;
                for k in 0..n as i64 {
                    // spread round the feet, so they do not lie all on one spot
                    let h = crate::rng::hash2(seed ^ tick ^ 0xD0, id.0 as i32, k as i32);
                    let a = (h % 6283) as i64;
                    let r = 500 + (h >> 16) as i64 % 400;
                    let (dx, dy) = (r * isin_mrad(a + 1571) / 1000, r * isin_mrad(a) / 1000);
                    let z = crate::map::elevation_at_mm(seed, ax + dx, ay + dy) as i64 + 300;
                    self.throw_piece(*item, (ax + dx, ay + dy, z), (dx / 40, dy / 40, 10));
                }
            }
            CommandKind::Prospect => {
                if !human || self.agents[idx].inventory.get(ItemKind::ProspectorPick) == 0 {
                    return self.reject(id, Reject::NoMaterials);
                }
                let (tx, ty) = ((ax / 1000) as i32, (ay / 1000) as i32);
                let found = deposits_near(self.seed, tx, ty, 50);
                let mut kinds: Vec<ItemKind> = found.iter().map(|d| d.2).collect();
                kinds.sort_by_key(|k| *k as u32);
                kinds.dedup();
                let nearest = found.iter().min_by_key(|d| (d.0 - tx).pow(2) + (d.1 - ty).pow(2)).map(|d| (d.2, d.0 - tx, d.1 - ty));
                self.events.push(Event::Prospected { agent: id, kinds, nearest });
            }
            CommandKind::Repair { item } => {
                let Some(t) = rules_now.tool(*item).copied() else { return };
                let Some(mat) = t.repair else { return };
                let a = &mut self.agents[idx];
                if !human || a.inventory.get(*item) == 0 || a.wear_of(*item) == 0 {
                    return;
                }
                if a.inventory.get(mat) == 0 {
                    return self.reject(id, Reject::NoMaterials);
                }
                a.inventory.counts[mat as usize] -= 1;
                a.wear.retain(|w| w.0 != *item);
            }
            CommandKind::SetRoute { worker, route } => {
                let Some(w) = self.agents.get_mut(worker.0 as usize) else { return };
                if !w.kind.is_worker() {
                    return;
                }
                w.route = route.iter().copied().take(MAX_ROUTE_STEPS).collect();
                w.route_i = 0;
                w.route_wait = 0;
                w.route_try = 0;
                w.task = Task::Idle;
            }
        }
    }

    /// Rebuild the building obstacle set if buildings were added behind the sim's back (tests, loading).
    pub(crate) fn sync_obstacles(&mut self) {
        let rules_now = self.rules_arc();
        if self.obstacles.built_for == self.buildings.len() {
            return;
        }
        self.obstacles.clear();
        for b in &self.buildings {
            let r = rules_now.building(b.kind).radius_mm;
            self.obstacles.block_footprint(&self.map, b.x, b.y, r);
        }
        self.obstacles.built_for = self.buildings.len();
    }

    fn run_tasks(&mut self) {
        let rules_now = self.rules_arc();
        self.sync_obstacles();
        let stage = self.perception_level() as u32;
        let settings = self.settings;
        let humans: Vec<(i64, i64)> = self.agents.iter().filter(|a| a.kind == AgentKind::Human).map(|a| (a.x, a.y)).collect();
        let seed = self.seed;
        let tick = self.tick;
        // what the work this tick knocks over: (tree tile, cutter), and loose rocks (where, which way)
        let mut felled: Vec<(i32, i32, AgentId, i64, i64)> = Vec::new();
        let mut loosened: Vec<(i64, i64, i64, i64, u64)> = Vec::new();
        let mut launched: Vec<(AgentId, i64, i64)> = Vec::new();
        // pieces broken off trunks this tick (what, from where, which way), and who is looking for the next piece
        let mut thrown: Vec<(ItemKind, (i64, i64, i64), (i64, i64, i64))> = Vec::new();
        let mut seek: Vec<usize> = Vec::new();
        let ground = self.ground();
        let Self { map, nodes, node_seq, node_stamps, node_acc, agents, obstacles, events, air, bodies, .. } = self;
        let mut nav = Nav { map, obstacles, budget: PATHS_PER_TICK, ground };
        for (ai, a) in agents.iter_mut().enumerate() {
            // off the ground, nobody walks or works: the fall has them until they land
            if air.iter().any(|f| f.agent == a.id) {
                continue;
            }
            // a dog without orders trots after the nearest person once they get a good way off
            if a.kind == AgentKind::Dog && a.task == Task::Idle && a.route.is_empty() && a.hunger > 0 {
                let near = humans.iter().map(|&(hx, hy)| (dist2(a.x, a.y, hx, hy), hx, hy)).min();
                if let Some((d2, hx, hy)) = near.filter(|t| t.0 > DOG_FOLLOW_MM * DOG_FOLLOW_MM) {
                    let _ = d2;
                    a.task = Task::Move { x: hx, y: hy };
                }
            }
            // A worker without upkeep is too weak to do anything.
            if a.kind.is_worker() && a.hunger == 0 {
                continue;
            }
            if a.cave_view().is_some() {
                continue;
            }
            match a.task {
                Task::Idle | Task::Tame { .. } | Task::Hunt { .. } | Task::Craft { .. } => {}
                Task::Dig { .. } => a.task = Task::Idle,
                Task::Move { x, y } => {
                    if !matches!(advance(a, &mut nav, x, y), Step::Moved) {
                        a.task = Task::Idle;
                    }
                }
                Task::Split { body, progress } => {
                    let cap = a.capacity();
                    let Some(b) = bodies.iter_mut().find(|b| b.id == body && b.kind == crate::physics::BodyKind::Tree && b.wood > 0) else {
                        a.task = Task::Idle;
                        seek.push(ai);
                        continue;
                    };
                    // still coming down: stand clear until it lies still
                    if !b.lying() {
                        continue;
                    }
                    if a.inventory.is_full(cap) {
                        if a.kind == AgentKind::Human {
                            events.push(Event::Rejected(a.id, Reject::PackFull));
                        }
                        a.task = Task::Idle;
                        continue;
                    }
                    // a trunk that fell over the edge of the world is worked from the side still in it
                    let (cx, cy) = b.cut_point();
                    let (mut cx, mut cy) = (cx.clamp(400, map.w as i64 * TILE_MM - 400), cy.clamp(400, map.h as i64 * TILE_MM - 400));
                    // a tall trunk whose crown end lies in the water is worked from the last bit of it still on land
                    let mut back = 0;
                    while matches!(map.terrain_mm(cx, cy), None | Some(Terrain::Water)) && back < b.size as i64 {
                        cx -= b.dx as i64 * 500 / 1000;
                        cy -= b.dy as i64 * 500 / 1000;
                        back += 500;
                    }
                    let need = split_need(&a.inventory, stage as u8) * a.sleep.work_percent() / 100;
                    if dist2(a.x, a.y, cx, cy) > REACH_MM * REACH_MM {
                        if matches!(advance(a, &mut nav, cx, cy), Step::Blocked) {
                            if a.kind == AgentKind::Human {
                                events.push(Event::Rejected(a.id, Reject::Unreachable));
                            }
                            a.task = Task::Idle;
                        }
                    } else if progress + 1 >= need {
                        // a piece breaks off and flies clear, out to one side of the trunk
                        b.wood -= 1;
                        let h = crate::rng::hash2(seed ^ 0x5B11, body as i32, b.wood as i32);
                        let side = if h & 1 == 0 { 1 } else { -1 };
                        let (sx, sy) = (-(b.dy as i64) * side, b.dx as i64 * side);
                        let out = 9 + (h >> 8) as i64 % 10;
                        let back = (h >> 16) as i64 % 9 - 4;
                        let z = crate::map::elevation_at_mm(seed, cx, cy) as i64 + 250;
                        thrown.push((ItemKind::Wood, (cx, cy, z), (sx * out / 1000 + b.dx as i64 * back / 1000, sy * out / 1000 + b.dy as i64 * back / 1000, 30 + (h >> 24) as i64 % 14)));
                        // the crown end goes first: its leafy boughs come away as branches, to the other side
                        if b.wood * 3 >= b.full * 2 {
                            thrown.push((ItemKind::Branch, (cx, cy, z), (-sx * out / 1000, -sy * out / 1000, 34 + (h >> 20) as i64 % 10)));
                        }
                        events.push(Event::Chopped { agent: a.id });
                        if b.wood == 0 {
                            a.task = Task::Idle;
                            seek.push(ai);
                        } else {
                            a.task = Task::Split { body, progress: 0 };
                        }
                    } else {
                        a.task = Task::Split { body, progress: progress + 1 };
                    }
                }
                Task::Pick { body, progress } => {
                    let cap = a.capacity();
                    let Some(bi) = bodies.iter().position(|b| b.id == body && b.kind == crate::physics::BodyKind::Piece) else {
                        a.task = Task::Idle;
                        seek.push(ai);
                        continue;
                    };
                    let (px, py, _) = bodies[bi].pos_mm();
                    if a.inventory.is_full(cap) {
                        if a.kind == AgentKind::Human {
                            events.push(Event::Rejected(a.id, Reject::PackFull));
                        }
                        a.task = Task::Idle;
                    } else if dist2(a.x, a.y, px, py) > PICK_REACH_MM * PICK_REACH_MM {
                        if matches!(advance(a, &mut nav, px, py), Step::Blocked) {
                            a.task = Task::Idle;
                        }
                    } else if progress + 1 >= PICK_TICKS {
                        let item = ItemKind::ALL.get(bodies[bi].item as usize).copied().unwrap_or(ItemKind::Wood);
                        a.inventory.counts[item as usize] += 1;
                        if a.kind == AgentKind::Human {
                            events.push(Event::Gathered { agent: a.id, item });
                        }
                        bodies.remove(bi);
                        a.task = Task::Idle;
                        seek.push(ai);
                    } else {
                        a.task = Task::Pick { body, progress: progress + 1 };
                    }
                }
                Task::Walk { x, y } => match walk_free(a, &nav, x, y) {
                    Free::Moved => {}
                    Free::Arrived => a.task = Task::Idle,
                    Free::Launch { vx, vy } => launched.push((a.id, vx, vy)),
                    // a wall, water or a building straight ahead: find the way round it instead
                    Free::Blocked => {
                        if !matches!(advance(a, &mut nav, x, y), Step::Moved) {
                            a.task = Task::Idle;
                        }
                    }
                },
                Task::Fish { tx, ty, progress } => {
                    let (wx, wy) = (tx as i64 * TILE_MM + TILE_MM / 2, ty as i64 * TILE_MM + TILE_MM / 2);
                    if a.inventory.is_full(a.capacity()) {
                        events.push(Event::Rejected(a.id, Reject::PackFull));
                        a.task = Task::Idle;
                    } else if dist2(a.x, a.y, wx, wy) > 3_500 * 3_500 {
                        if matches!(advance(a, &mut nav, wx, wy), Step::Blocked) {
                            a.task = Task::Idle;
                        }
                    } else if progress + 1 >= FISH_CAST_TICKS {
                        // a cast: a rod lands a fish nearly half the time, a spear a quarter
                        let chance = if a.inventory.get(ItemKind::FishingRod) > 0 { 45 } else { 25 };
                        let roll = crate::rng::hash2(seed ^ 0xF15C, a.id.0 as i32, (tick / FISH_CAST_TICKS as u64) as i32) % 100;
                        if roll < chance {
                            a.inventory.counts[ItemKind::RawFish as usize] += 1;
                            events.push(Event::Caught { agent: a.id });
                        }
                        a.task = Task::Fish { tx, ty, progress: 0 };
                    } else {
                        a.task = Task::Fish { tx, ty, progress: progress + 1 };
                    }
                }
                Task::Drink { tx, ty } => {
                    let (wx, wy) = (tx as i64 * TILE_MM + TILE_MM / 2, ty as i64 * TILE_MM + TILE_MM / 2);
                    let empty_pots = a.inventory.counts[ItemKind::Pot as usize];
                    if a.thirst >= MAX_STAT && empty_pots == 0 {
                        a.task = Task::Idle;
                    } else if dist2(a.x, a.y, wx, wy) > REACH_MM * REACH_MM {
                        if matches!(advance(a, &mut nav, wx, wy), Step::Blocked) {
                            a.task = Task::Idle;
                        }
                    } else if a.thirst < MAX_STAT {
                        a.thirst = (a.thirst + DRINK_PER_TICK).min(MAX_STAT);
                    } else {
                        // drunk your fill: the empty pots go under the surface too
                        a.inventory.counts[ItemKind::Pot as usize] = 0;
                        a.inventory.counts[ItemKind::WaterPot as usize] += empty_pots;
                        a.task = Task::Idle;
                    }
                }
                Task::Gather { node, progress } => {
                    let cap = a.capacity();
                    let n = &mut nodes[node.0 as usize];
                    if n.amount == 0 || a.inventory.is_full(cap) {
                        if n.amount > 0 && a.kind == AgentKind::Human {
                            events.push(Event::Rejected(a.id, Reject::PackFull));
                        }
                        a.task = Task::Idle;
                        continue;
                    }
                    if let Err(why) = gate_check_in(&rules_now, n, a.kind, &a.inventory) {
                        if a.kind == AgentKind::Human {
                            events.push(Event::Rejected(a.id, why));
                        }
                        a.task = Task::Idle;
                        continue;
                    }
                    let (nx, ny) = n.center_mm();
                    // the tool doing the work (not for the loose stones on top) wears; a blunt one is three times slower
                    let tool = rules_now.gate(n.kind).filter(|g| !(g.loose > 0 && n.amount > n.kind.initial_amount().saturating_sub(g.loose))).and_then(|g| rules_now.best_tool(g.tool, |k| a.inventory.get(k) > 0)).copied();
                    let life = tool.map_or(0, |t| tool_life(&t, &settings));
                    let blunt = a.kind == AgentKind::Human && tool.is_some_and(|t| life > 0 && a.wear_of(t.item) >= life);
                    // handier with each evolutionary step: 10% slower at stage 0, 10% faster at stage 5
                    let need = (gather_ticks(n.kind, &a.inventory) * (110 - 4 * stage) / 100 * a.work_percent() / 100).max(1) * if blunt { 3 } else { 1 };
                    if dist2(a.x, a.y, nx, ny) > REACH_MM * REACH_MM {
                        if matches!(advance(a, &mut nav, nx, ny), Step::Blocked) {
                            if a.kind == AgentKind::Human {
                                events.push(Event::Rejected(a.id, Reject::Unreachable));
                            }
                            a.task = Task::Idle;
                        }
                    } else if progress + 1 >= need {
                        // deep in a cave the seam is mixed: every few swings turn up ore instead of plain stone
                        if n.kind == NodeKind::Tree {
                            // chopping a standing tree only brings it down; the wood is got from the trunk on the ground
                            events.push(Event::Chopped { agent: a.id });
                            *node_acc ^= node_contrib(node.0, n);
                            n.amount = n.amount.saturating_sub(NodeKind::Tree.initial_amount().div_ceil(FELL_CUTS));
                            *node_acc ^= node_contrib(node.0, n);
                            if n.amount == 0 {
                                *node_seq += 1;
                                node_stamps.insert(node_chunk(n.tx, n.ty), *node_seq);
                                felled.push((n.tx, n.ty, a.id, a.x, a.y));
                                a.task = Task::Idle;
                            } else {
                                a.task = Task::Gather { node, progress: 0 };
                            }
                            continue;
                        }
                        let item = match (n.kind, n.amount % 6) {
                            (NodeKind::CaveMouth, 0) => ItemKind::IronOre,
                            (NodeKind::CaveMouth, 3) => ItemKind::CopperOre,
                            (NodeKind::CaveMouth, 5) => ItemKind::TinOre,
                            // now and then a stone seam gives up a nodule of flint
                            (NodeKind::StoneOutcrop, 2) => ItemKind::Flint,
                            // deeper in some seams lies limestone, the flux of the blast furnace
                            (NodeKind::StoneOutcrop, 3) if crate::rng::hash2(seed ^ 0x11E5, node.0 as i32, 3).is_multiple_of(4) => ItemKind::Limestone,
                            // and at the bottom of some clay beds a pale clay that stands great heat
                            (NodeKind::ClayDeposit, 1) if crate::rng::hash2(seed ^ 0xF1C1, node.0 as i32, 1).is_multiple_of(3) => ItemKind::FireClay,
                            (NodeKind::ClayDeposit, 2) if crate::rng::hash2(seed ^ 0x5A4D, node.0 as i32, 2).is_multiple_of(2) => ItemKind::Sand,
                            // and once in a while one of the loose stones on top is a flint nodule
                            (NodeKind::StoneOutcrop, a) if a > 3 && crate::rng::hash2(seed ^ 0xF117, node.0 as i32, a as i32).is_multiple_of(8) => ItemKind::Flint,
                            // the tall grass is wild grain: the last armful of a tuft shakes out seed instead of fibre
                            (NodeKind::FiberPlant, 1) => {
                                // the wild crop of the place: lentils on dry warm land, flax where it is wet, else grain
                                let (warm, wet) = crate::map::climate(seed, n.tx, n.ty);
                                if cotton_tuft(seed, n.tx, n.ty, warm, wet) {
                                    ItemKind::Cotton
                                } else if wet > 550 && crate::rng::hash2(seed ^ 0x11C5, n.tx, n.ty).is_multiple_of(3) {
                                    // some flax tufts have gone to seed
                                    ItemKind::Linseed
                                } else if wet > 550 {
                                    ItemKind::Flax
                                } else if warm > 580 && wet < 480 {
                                    ItemKind::Lentil
                                } else {
                                    ItemKind::Seed
                                }
                            }
                            _ => n.kind.item(),
                        };
                        a.inventory.counts[item as usize] += 1;
                        if a.kind == AgentKind::Human {
                            events.push(Event::Gathered { agent: a.id, item });
                        }
                        if a.kind == AgentKind::Human && settings.difficulty != Difficulty::Creative {
                            let season = crate::time::season(tick, settings.season_days as u64);
                            if let Some(cause) = crate::body::gather_hazard(seed, a.id, tick, n.kind, season) {
                                a.suffer(cause);
                                events.push(if cause == Cause::Snake { Event::SnakeBit(a.id) } else { Event::Poisoned(a.id) });
                            }
                        }
                        // an apron-wearer's tools last longer: some strokes leave no mark
                        let spared = a.kind == AgentKind::Human && {
                            let save = a.inventory.gear().tool_save as u64;
                            save > 0 && crate::rng::hash2(seed ^ 0xA9F0, a.id.0 as i32, (tick % 1_000_000) as i32) % 100 < save
                        };
                        if let Some(t) = tool.filter(|_| a.kind == AgentKind::Human && life > 0 && !spared)
                            && a.add_wear(t.item) == life {
                                events.push(Event::ToolBlunt { agent: a.id, item: t.item });
                            }
                        *node_acc ^= node_contrib(node.0, n);
                        n.amount -= 1;
                        *node_acc ^= node_contrib(node.0, n);
                        if n.amount == 0 {
                            *node_seq += 1;
                            node_stamps.insert(node_chunk(n.tx, n.ty), *node_seq);
                        }
                        // breaking rock on a steep face sends a stone off down it now and then
                        if matches!(n.kind, NodeKind::StoneOutcrop | NodeKind::IronOutcrop | NodeKind::CopperOutcrop | NodeKind::TinOutcrop) {
                            let h = crate::rng::hash2(seed ^ 0x1005E, node.0 as i32, tick as i32);
                            let (dx, dy, drop) = steepest_drop(seed, n.tx, n.ty);
                            if drop >= LOOSE_ROCK_DROP_MM && h % 100 < 45 {
                                let (cx, cy) = n.center_mm();
                                loosened.push((cx + dx as i64 * 300, cy + dy as i64 * 300, dx as i64 * 6, dy as i64 * 6, h));
                            }
                        }
                        a.task = Task::Gather { node, progress: 0 };
                    } else {
                        a.task = Task::Gather { node, progress: progress + 1 };
                    }
                }
            }
        }
        for (tx, ty, by, cx, cy) in felled {
            let log = self.fell_tree(tx, ty, by, cx, cy);
            // whoever brought it down goes on to break it up
            if let Some(a) = self.agents.iter_mut().find(|a| a.id == by) {
                a.task = Task::Split { body: log, progress: 0 };
            }
        }
        for (item, at, v) in thrown {
            self.throw_piece(item, at, v);
        }
        for ai in seek {
            self.seek_piece(ai);
        }
        for (x, y, vx, vy, salt) in loosened {
            self.loose_rock(x, y, vx, vy, salt);
        }
        for (id, vx, vy) in launched {
            self.launch(id, vx, vy);
        }
    }

    /// Go on to the nearest piece lying about that nobody else is already after, if any is near.
    fn seek_piece(&mut self, ai: usize) {
        let a = &self.agents[ai];
        if !matches!(a.task, Task::Idle) || a.inventory.is_full(a.capacity()) {
            return;
        }
        let taken: Vec<u32> = self.agents.iter().filter_map(|o| if let Task::Pick { body, .. } = o.task { Some(body) } else { None }).collect();
        let near = self
            .bodies
            .iter()
            .filter(|b| b.kind == crate::physics::BodyKind::Piece && !taken.contains(&b.id))
            .map(|b| (dist2(a.x, a.y, b.x / crate::physics::Q, b.y / crate::physics::Q), b.id))
            .filter(|(d, _)| *d <= PICK_AROUND_MM * PICK_AROUND_MM)
            .min();
        if let Some((_, body)) = near {
            self.agents[ai].task = Task::Pick { body, progress: 0 };
        }
    }

    fn run_taming(&mut self) {
        let ground = self.ground();
        for i in 0..self.agents.len() {
            let Task::Tame { wild, progress } = self.agents[i].task else { continue };
            let Some(wi) = self.wild.iter().position(|w| w.id == wild) else {
                self.agents[i].task = Task::Idle;
                continue;
            };
            let (wx, wy) = (self.wild[wi].x, self.wild[wi].y);
            let a = &mut self.agents[i];
            if dist2(a.x, a.y, wx, wy) > TAME_RANGE_MM * TAME_RANGE_MM {
                if matches!(advance(a, &mut Nav { map: &self.map, obstacles: &self.obstacles, budget: PATHS_PER_TICK, ground }, wx, wy), Step::Blocked) {
                    a.task = Task::Idle;
                }
                continue;
            }
            // The animal stands still while someone is feeding it.
            if self.wild[wi].trust == 0 {
                self.wild[wi].trust = 1;
            }
            if progress + 1 < TAME_TICKS {
                a.task = Task::Tame { wild, progress: progress + 1 };
                continue;
            }
            let berries = &mut a.inventory.counts[ItemKind::Berries as usize];
            if *berries == 0 {
                a.task = Task::Idle;
                let aid = a.id;
                self.events.push(Event::Rejected(aid, Reject::NoMaterials));
                continue;
            }
            *berries -= 1;
            self.wild[wi].trust = (self.wild[wi].trust + TAME_GAIN).min(100);
            if self.wild[wi].trust >= 100 {
                a.task = Task::Idle;
                let w = self.wild.remove(wi);
                if let Some(kind) = w.species.tamed() {
                    self.spawn_worker(kind, w.x, w.y);
                    self.events.push(Event::Tamed(kind));
                }
            } else {
                a.task = Task::Tame { wild, progress: 0 };
            }
        }
    }

    fn run_hunting(&mut self) {
        let ground = self.ground();
        for i in 0..self.agents.len() {
            let Task::Hunt { wild, progress, chase } = self.agents[i].task else { continue };
            let Some(wi) = self.wild.iter().position(|w| w.id == wild) else {
                self.agents[i].task = Task::Idle;
                continue;
            };
            let (wx, wy) = (self.wild[wi].x, self.wild[wi].y);
            let a = &mut self.agents[i];
            if a.inventory.get(ItemKind::Spear) == 0 {
                a.task = Task::Idle;
                continue;
            }
            if chase >= HUNT_GIVE_UP_TICKS {
                a.task = Task::Idle;
                let aid = a.id;
                self.events.push(Event::Rejected(aid, Reject::Escaped));
                continue;
            }
            let range = SPEAR_RANGE_MM * a.range_percent() / 100;
            if dist2(a.x, a.y, wx, wy) > range * range {
                if matches!(advance(a, &mut Nav { map: &self.map, obstacles: &self.obstacles, budget: PATHS_PER_TICK, ground }, wx, wy), Step::Blocked) {
                    a.task = Task::Idle;
                } else {
                    a.task = Task::Hunt { wild, progress: 0, chase: chase + 1 };
                }
                continue;
            }
            if progress + 1 < HUNT_TICKS {
                a.task = Task::Hunt { wild, progress: progress + 1, chase: chase + 1 };
                continue;
            }
            // the throw lands: 2 to 4 pieces of meat, as many as the hunter can carry
            let roll = crate::rng::hash2(self.seed ^ 0x5555, wild as i32, (self.tick % 1_000_000) as i32) % 3;
            let room = a.capacity().saturating_sub(a.inventory.load());
            // a knife skins the kill: the full share of meat and the hide; bare hands tear off a little meat
            let knife = a.inventory.get(ItemKind::Knife) > 0 || a.inventory.get(ItemKind::CopperKnife) > 0;
            let meat = if knife { 2 + roll as u16 } else { 1 }.min(room);
            a.inventory.counts[ItemKind::RawMeat as usize] += meat;
            if knife && meat > 0 && room > meat {
                a.inventory.counts[ItemKind::Hide as usize] += 1;
            }
            a.task = Task::Idle;
            let aid = a.id;
            let prey = self.wild.remove(wi);
            self.events.push(Event::Killed { wild: prey.id, species: prey.species, x: prey.x, y: prey.y });
            self.events.push(Event::Hunted { agent: aid, meat });
        }
    }

    fn run_crafting(&mut self) {
        for a in &mut self.agents {
            if let Task::Craft { recipe, step, done, hits, idle, salt, score, stack, n } = a.task {
                a.task = if idle >= CRAFT_IDLE_LIMIT {
                    self.events.push(Event::CraftAbandoned(a.id));
                    Task::Idle
                } else {
                    Task::Craft { recipe, step, done, hits, idle: idle + 1, salt, score, stack, n }
                };
            }
        }
    }

    fn run_routes(&mut self) {
        let rules_now = self.rules_arc();
        let Self { nodes, node_rows, buildings, agents, map, .. } = self;
        for a in agents.iter_mut() {
            if !a.kind.is_worker() || a.route.is_empty() || a.task != Task::Idle || a.hunger == 0 {
                continue;
            }
            if a.route_i as usize >= a.route.len() {
                a.route_i = 0;
            }
            let mut done = false;
            match a.route[a.route_i as usize] {
                RouteStep::Wait { ticks } => {
                    if a.route_wait >= ticks {
                        done = true;
                    } else {
                        a.route_wait += 1;
                    }
                }
                RouteStep::Harvest { kind, x, y, radius_mm } => {
                    if !a.kind.can_harvest() || a.inventory.is_full(a.capacity()) || a.route_try >= ROUTE_HARVEST_TRIES {
                        done = true;
                    } else if let Some(node) = nearest_node(nodes, node_rows, (map.w, map.h), kind, (x, y, radius_mm), (a.x, a.y)) {
                        a.route_try += 1;
                        a.task = Task::Gather { node, progress: 0 };
                    } else {
                        done = true;
                    }
                }
                RouteStep::Deposit { building } | RouteStep::Collect { building, .. } => {
                    let step = a.route[a.route_i as usize];
                    let Some(b) = buildings.get_mut(building as usize) else {
                        a.route_i = (a.route_i + 1) % a.route.len() as u32;
                        continue;
                    };
                    let reach = USE_RADIUS_MM - 500;
                    if dist2(a.x, a.y, b.x, b.y) <= reach * reach {
                        match step {
                            RouteStep::Deposit { .. } => deposit_into(&rules_now, &mut a.inventory, b, None),
                            RouteStep::Collect { item, .. } => {
                                let cap = a.capacity();
                                collect_from(&mut a.inventory, cap, b, item)
                            }
                            _ => {}
                        }
                        done = true;
                    } else if a.route_try >= ROUTE_WALK_TRIES {
                        done = true;
                    } else {
                        a.route_try += 1;
                        a.task = Task::Move { x: b.x, y: b.y };
                    }
                }
            }
            if done {
                a.route_i = (a.route_i + 1) % a.route.len() as u32;
                a.route_wait = 0;
                a.route_try = 0;
            }
        }
    }

    fn run_buildings(&mut self) {
        let rules_now = self.rules_arc();
        let recipes = &rules_now.recipes;
        let mut spawns: Vec<(AgentKind, i64, i64, u8)> = Vec::new();
        let gins: Vec<(i64, i64)> = self.buildings.iter().filter(|b| b.kind == BuildingKind::AnimalGin).map(|b| (b.x, b.y)).collect();
        let mut mills: Vec<(i64, i64)> = self.buildings.iter().filter(|b| b.kind == BuildingKind::Windmill).map(|b| (b.x, b.y)).collect();
        // steam: engines and boilers under steam, and the engines a boiler feeds
        let steam: Vec<(i64, i64)> = self.buildings.iter().enumerate().filter(|(i, b)| b.steaming() || (b.kind == BuildingKind::SteamEngine && is_power_source(&self.buildings, *i))).map(|(_, b)| (b.x, b.y)).collect();
        let steam_only: Vec<(i64, i64)> = steam.clone();
        // electric motors on a live grid drive machines like a wheel does
        let (live, fed) = self.electric_state();
        let motors: Vec<(i64, i64)> = self.buildings.iter().zip(&live).filter(|(b, on)| **on && b.kind == BuildingKind::ElectricMotor).map(|(b, _)| (b.x, b.y)).collect();
        // compressors on a live grid blow strong air for any furnace or converter within 3 m
        let air: Vec<(i64, i64)> = self.buildings.iter().zip(&live).filter(|(b, on)| **on && b.kind == BuildingKind::Compressor).map(|(b, _)| (b.x, b.y)).collect();
        let mut motor_worked = false;
        if live.iter().zip(&self.buildings).any(|(on, b)| *on && b.kind == BuildingKind::Dynamo) && self.milestones & Milestone::Electricity.bit() == 0 {
            self.milestones |= Milestone::Electricity.bit();
            self.events.push(Event::Milestone(Milestone::Electricity));
        }
        if live.iter().zip(&self.buildings).any(|(on, b)| *on && b.kind == BuildingKind::Computer) && self.milestones & Milestone::ComputerOn.bit() == 0 {
            self.milestones |= Milestone::ComputerOn.bit();
            self.events.push(Event::Milestone(Milestone::ComputerOn));
        }
        if live.iter().zip(&self.buildings).any(|(on, b)| *on && b.kind == BuildingKind::ElectricLamp) && self.milestones & Milestone::ElectricLight.bit() == 0 {
            self.milestones |= Milestone::ElectricLight.bit();
            self.events.push(Event::Milestone(Milestone::ElectricLight));
        }
        let mut steam_worked = false;
        let wind_only = mills.clone();
        mills.extend(steam.iter().copied());
        mills.extend(motors.iter().copied());
        let mut wind_worked = false;
        let mut animal_milled = false;
        let mut water_forged = false;
        // bloomeries with a working bellows beside them (worked by hand, by an animal at a gin or by water)
        let blown: Vec<(i64, i64)> = self
            .buildings
            .iter()
            .filter(|b| b.kind == BuildingKind::Bellows)
            .filter(|bl| {
                let near = |px: i64, py: i64, r: i64| dist2(px, py, bl.x, bl.y) <= r * r;
                self.agents.iter().any(|a| a.kind == AgentKind::Human && near(a.x, a.y, 2_500))
                    || self.buildings.iter().enumerate().any(|(wi, w)| is_power_source(&self.buildings, wi) && near(w.x, w.y, 8_000))
                    || motors.iter().any(|&(mx, my)| near(mx, my, 8_000))
                    || self.buildings.iter().filter(|g| g.kind == BuildingKind::AnimalGin && near(g.x, g.y, 6_000)).any(|g| self.agents.iter().any(|a| matches!(a.kind, AgentKind::Ox | AgentKind::Horse) && dist2(a.x, a.y, g.x, g.y) <= PEN_RADIUS_MM * PEN_RADIUS_MM))
            })
            .map(|b| (b.x, b.y))
            .chain(air.iter().copied())
            .collect();
        // bellows driven by machinery (never by hand): the strong blast a converter needs
        let strong_blown: Vec<(i64, i64)> = self
            .buildings
            .iter()
            .filter(|b| b.kind == BuildingKind::Bellows)
            .filter(|bl| {
                let near = |px: i64, py: i64, r: i64| dist2(px, py, bl.x, bl.y) <= r * r;
                self.buildings.iter().enumerate().any(|(wi, w)| is_power_source(&self.buildings, wi) && near(w.x, w.y, 8_000))
                    || motors.iter().any(|&(mx, my)| near(mx, my, 8_000))
                    || self.buildings.iter().filter(|g| g.kind == BuildingKind::AnimalGin && near(g.x, g.y, 6_000)).any(|g| self.agents.iter().any(|a| matches!(a.kind, AgentKind::Ox | AgentKind::Horse) && dist2(a.x, a.y, g.x, g.y) <= PEN_RADIUS_MM * PEN_RADIUS_MM))
            })
            .map(|b| (b.x, b.y))
            .chain(air.iter().copied())
            .collect();
        let wheels: Vec<(i64, i64)> =
            self.buildings.iter().filter(|b| b.kind == BuildingKind::WaterWheel).map(|b| (b.x, b.y)).collect();
        let air_c = (crate::time::ambient_x10(self.tick, self.settings.season_days as u64) / 10) as i16;
        let winter = self.season() == 3;
        let realistic = self.settings.difficulty == Difficulty::Realistic;
        let tick = self.tick;
        let second = self.tick.is_multiple_of(crate::time::TICKS_PER_SECOND);
        // a drying rack stands in the open: rain and snow slow its drying to half
        let wet_sky = !matches!(self.weather(), crate::time::Weather::Clear);
        for (i, b) in self.buildings.iter_mut().enumerate() {
            let powered = false; // water wheels drive machines through the power checks below, not a speed-up aura
            let ploughed = b.kind == BuildingKind::Field && b.job.is_some() && plow_team_at(&self.agents, b.x, b.y);
            if b.kind.burns() {
                b.fuel = b.fuel.saturating_sub(1);
            }
            // a fire-based station only works while it burns
            let lit = !b.kind.burns() || b.fuel > 0;
            // heat: a source climbs toward its ceiling while it burns or works, and cools toward the air otherwise
            let bdef = rules_now.building(b.kind);
            // a bloomery without air from a working bellows within 3 m never gets past 1000 °C; a converter needs a bellows
            // driven by machinery
            let ceiling = match b.kind.requirement() {
                Some(Requirement::Blast) if !blown.iter().any(|&(x, y)| dist2(x, y, b.x, b.y) <= 3_000 * 3_000) => bdef.heat_max.min(1000),
                Some(Requirement::StrongBlast) if !strong_blown.iter().any(|&(x, y)| dist2(x, y, b.x, b.y) <= 3_000 * 3_000) => bdef.heat_max.min(1000),
                _ => bdef.heat_max,
            };
            // a grid machine with a dead line stands cold and still
            let grid_dead = b.kind.needs_grid() && !live[i];
            if second && bdef.heat_max > 0 {
                let working = if b.kind.burns() { b.fuel > 0 } else { b.job.is_some() && !grid_dead };
                if working && b.temp < ceiling {
                    b.temp = (b.temp + bdef.heat_rate.max(1)).min(ceiling);
                } else if working && b.temp > ceiling {
                    b.temp = (b.temp - 10).max(ceiling);
                } else if !working && b.temp > air_c {
                    b.temp = (b.temp - ((b.temp - air_c) / 40).max(1)).max(air_c);
                } else if !working {
                    b.temp = air_c;
                }
            }
            let hot_enough = b.job.as_ref().is_none_or(|j| b.temp >= recipes[j.recipe as usize].heat);
            // fields: nothing grows in winter (a hard winter kills the crop); the soil rests while the field lies
            // empty, and manure worked in restores it
            let mut growing = true;
            if b.kind == BuildingKind::Field {
                if winter && b.job.is_some() {
                    growing = false;
                    if realistic {
                        b.job = None;
                        self.events.push(Event::CropFrozen { building: i as u32 });
                    }
                }
                if b.job.is_none() && tick.is_multiple_of(600) && b.fertility < 1000 {
                    b.fertility += 1;
                }
                if b.input[ItemKind::Manure as usize] > 0 && b.fertility <= 750 {
                    b.input[ItemKind::Manure as usize] -= 1;
                    b.fertility += 250;
                }
                // chemical fertiliser lifts the soil above its ordinary best: half as much again at the next harvest
                if b.input[ItemKind::Fertilizer as usize] > 0 && b.fertility < FERTILIZED_SOIL {
                    b.input[ItemKind::Fertilizer as usize] -= 1;
                    b.fertility = FERTILIZED_SOIL;
                }
            }
            // penned animals leave dung behind
            if b.kind == BuildingKind::Pen && tick.is_multiple_of(6000) && tick > 0 {
                let r2 = PEN_RADIUS_MM * PEN_RADIUS_MM;
                if self.agents.iter().any(|a| matches!(a.kind, AgentKind::Ox | AgentKind::Horse | AgentKind::Dog) && dist2(a.x, a.y, b.x, b.y) <= r2) {
                    b.output[ItemKind::Manure as usize] += 1;
                }
            }
            // a mill turns only with a hand at it or an animal walking a gin beside it: power against its resistance
            // power at a spot: a person working it (1), an animal walking a gin within 6 m (3 each), a water wheel
            // within 8 m (3 each)
            let power_at = |x: i64, y: i64, hands_ok: bool| -> (u32, u32, u32) {
                let near = |px: i64, py: i64, r: i64| dist2(px, py, x, y) <= r * r;
                let hands = if hands_ok { self.agents.iter().filter(|a| a.kind == AgentKind::Human && near(a.x, a.y, 2_500)).count() as u32 } else { 0 };
                let animals = gins
                    .iter()
                    .filter(|&&(gx, gy)| near(gx, gy, 6_000))
                    .map(|&(gx, gy)| self.agents.iter().filter(|a| matches!(a.kind, AgentKind::Ox | AgentKind::Horse) && dist2(a.x, a.y, gx, gy) <= PEN_RADIUS_MM * PEN_RADIUS_MM).count() as u32)
                    .sum::<u32>();
                let water = wheels.iter().chain(mills.iter()).filter(|&&(wx, wy)| near(wx, wy, 8_000)).count() as u32;
                (hands, animals, water)
            };
            let mut mill_power = 1u32;
            let mut by_animal = false;
            let mut by_water = false;
            if matches!(b.kind, BuildingKind::HandMill | BuildingKind::StoneMortar) {
                let (hands, animals, water) = power_at(b.x, b.y, true);
                by_animal = animals > 0;
                by_water = water > 0;
                mill_power = (hands + 3 * animals + 3 * water).min(3);
            }
            if matches!(b.kind, BuildingKind::TripHammer | BuildingKind::RollingMill) || b.kind.needs_power() {
                let (_, animals, water) = power_at(b.x, b.y, false);
                by_water = water > 0;
                mill_power = (3 * animals + 3 * water).min(3);
            }
            // grid machines run at full speed on a live line (twice that with a compressor's oxygen at an arc furnace)
            if b.kind.needs_grid() {
                mill_power = if grid_dead { 0 } else if b.kind == BuildingKind::ArcFurnace && air.iter().any(|&(cx, cy)| dist2(cx, cy, b.x, b.y) <= 3_000 * 3_000) { 6 } else { 3 };
            }
            // a steam hammer wants steam itself: a wheel or the wind will not lift it
            if b.kind == BuildingKind::SteamHammer {
                mill_power = if steam_only.iter().any(|&(sx, sy)| dist2(sx, sy, b.x, b.y) <= 8_000 * 8_000) { 3 } else { 0 };
            }
            let sky_ok = b.kind != BuildingKind::DryingRack || !wet_sky || tick.is_multiple_of(2);
            if let Some(job) = b.job.as_mut().filter(|_| lit && hot_enough && growing && mill_power > 0 && sky_ok) {
                job.remaining = job.remaining.saturating_sub(if powered { 2 } else { 1 } * if ploughed { 2 } else { 1 } * mill_power);
                if job.remaining == 0 && by_animal && self.milestones & Milestone::AnimalPower.bit() == 0 {
                    animal_milled = true;
                }
                if job.remaining == 0 && by_water && b.kind == BuildingKind::TripHammer {
                    water_forged = true;
                }
                // a machine finished its work with a windmill driving it (directly, or through its bellows)
                let machine = matches!(b.kind, BuildingKind::HandMill | BuildingKind::TripHammer | BuildingKind::RollingMill | BuildingKind::Bloomery | BuildingKind::BlastFurnace) || b.kind.needs_power();
                if job.remaining == 0 && machine && wind_only.iter().any(|&(mx, my)| dist2(mx, my, b.x, b.y) <= 12_000 * 12_000) {
                    wind_worked = true;
                }
                if job.remaining == 0 && machine && steam.iter().any(|&(mx, my)| dist2(mx, my, b.x, b.y) <= 12_000 * 12_000) {
                    steam_worked = true;
                }
                if job.remaining == 0 && machine && motors.iter().any(|&(mx, my)| dist2(mx, my, b.x, b.y) <= 8_000 * 8_000) {
                    motor_worked = true;
                }
                if job.remaining == 0 {
                    let def = &recipes[job.recipe as usize];
                    if def.mine {
                        let seed = self.seed;
                        if let Some(d) = deposits_near(seed, (b.x / 1000) as i32, (b.y / 1000) as i32, 4).first() {
                            let n = 1 + d.3 as u16;
                            b.output[d.2 as usize] += n;
                        }
                    }
                    if let Some(al) = &def.alloy {
                        // whatever ore was loaded melts together; the share of the base metal decides what comes out
                        let (base, add) = (b.input[al.base as usize] as u32, b.input[al.add as usize] as u32);
                        b.input[al.base as usize] = 0;
                        b.input[al.add as usize] = 0;
                        let ingots = ((base + add) / al.ores_per_ingot.max(1)) as u16;
                        if ingots > 0 {
                            let share = base * 100 / (base + add);
                            let (lo, hi) = if realistic { (al.lo_realistic, al.hi_realistic) } else { (al.lo, al.hi) };
                            let out = if (lo as u32..=hi as u32).contains(&share) { al.output } else { al.bad };
                            b.output[out as usize] += ingots;
                            self.produced[out as usize] += ingots as u32;
                        }
                    }
                    for (k, o) in def.outputs.iter().enumerate() {
                        // a field's crop follows its soil (the seed kept back does not); each harvest tires it
                        let n = if b.kind == BuildingKind::Field && k == 0 { (o.n as u32 * b.fertility as u32 / 1000).max(1) as u16 } else { o.n };
                        b.output[o.item as usize] += n;
                        self.produced[o.item as usize] += n as u32;
                    }
                    if b.kind == BuildingKind::Field {
                        b.fertility = b.fertility.saturating_sub(150).max(300);
                    }
                    if let Some(kind) = def.spawns {
                        // the young is a generation further from the wild than the best of its parents
                        let r2 = PEN_RADIUS_MM * PEN_RADIUS_MM;
                        let parents = self.agents.iter().filter(|a| a.kind == kind && dist2(a.x, a.y, b.x, b.y) <= r2).map(|a| a.generation).max().unwrap_or(0);
                        spawns.push((kind, b.x, b.y, parents.saturating_add(1).min(10)));
                    }
                    b.job = None;
                    self.events.push(Event::JobDone { building: i as u32 });
                }
            }
            if b.job.is_none() && lit
                && let Some(ri) = b.auto {
                    let def = &recipes[ri as usize];
                    // a pen breeds only while a pair of that kind is in it
                    let pair = b.kind != BuildingKind::Pen || def.spawns.is_none_or(|k| pair_in_pen(&self.agents, k, b.x, b.y));
                    if pair && def.inputs.iter().all(|c| b.input[c.item as usize] >= c.n) {
                        for c in &def.inputs {
                            b.input[c.item as usize] -= c.n;
                        }
                        b.job = Some(Job { recipe: ri, remaining: def.ticks });
                    }
                }
        }
        if motor_worked && self.milestones & Milestone::ElectricMotor.bit() == 0 {
            self.milestones |= Milestone::ElectricMotor.bit();
            self.events.push(Event::Milestone(Milestone::ElectricMotor));
        }
        if steam_worked && self.milestones & Milestone::SteamPower.bit() == 0 {
            self.milestones |= Milestone::SteamPower.bit();
            self.events.push(Event::Milestone(Milestone::SteamPower));
        }
        if wind_worked && self.milestones & Milestone::WindPower.bit() == 0 {
            self.milestones |= Milestone::WindPower.bit();
            self.events.push(Event::Milestone(Milestone::WindPower));
        }
        self.run_conveyors();
        self.run_grid_storage(&live, &fed);
        self.run_rails();
        self.run_robots(&live);
        if water_forged && self.milestones & Milestone::Mechanism.bit() == 0 {
            self.milestones |= Milestone::Mechanism.bit();
            self.events.push(Event::Milestone(Milestone::Mechanism));
        }
        if animal_milled {
            self.milestones |= Milestone::AnimalPower.bit();
            self.events.push(Event::Milestone(Milestone::AnimalPower));
        }
        for (kind, x, y, generation) in spawns {
            // Step out of the door if there is room, otherwise appear on the spot.
            let (sx, sy) = if self.map.terrain_mm(x + 1600, y).is_some_and(|t| t != Terrain::Water) {
                (x + 1600, y)
            } else {
                (x, y)
            };
            let id = self.spawn_worker(kind, sx, sy);
            self.agents[id.0 as usize].generation = generation;
            self.events.push(Event::WorkerReady(kind));
        }
    }

    fn run_wildlife(&mut self) {
        let (seed, tick) = (self.seed, self.tick);
        let people: Vec<(i64, i64)> =
            self.agents.iter().filter(|a| a.kind == AgentKind::Human).map(|a| (a.x, a.y)).collect();
        let active = self.active_chunks();
        if self.wild_index.len != self.wild.len() {
            self.wild_index.rebuild(&self.wild);
        }
        // only animals in active chunks are touched, in ascending index order
        let mut idx: Vec<u32> = active.iter().filter_map(|c| self.wild_index.buckets.get(c)).flatten().copied().collect();
        idx.sort_unstable();
        let before: Vec<(i32, i32)> = idx.iter().map(|&i| chunk_of(self.wild[i as usize].x, self.wild[i as usize].y)).collect();
        let busy = self.run_wolves(&idx);
        // a chase moves a wolf too: a stale index would differ from that of a peer who joined later
        for (&wi, &from) in idx.iter().zip(&before) {
            let to = chunk_of(self.wild[wi as usize].x, self.wild[wi as usize].y);
            if from != to {
                self.wild_index.moved(wi, from, to);
            }
        }
        for (k, &wi) in idx.iter().enumerate() {
            if busy[k] {
                continue;
            }
            let w = &mut self.wild[wi as usize];
            let before = chunk_of(w.x, w.y);
            w.wander(seed, tick, &self.map, &people);
            let after = chunk_of(w.x, w.y);
            if before != after {
                self.wild_index.moved(wi, before, after);
            }
        }
    }

    /// Chunks near any person or worker, sorted. Wildlife elsewhere stays frozen, so the cost of a tick
    /// depends on how much the team is doing, not on how big the world is.
    fn active_chunks(&self) -> Vec<(i32, i32)> {
        let mut near: Vec<(i32, i32)> = self.agents.iter().map(|a| chunk_of(a.x, a.y)).collect();
        near.sort_unstable();
        near.dedup();
        let mut out = Vec::with_capacity(near.len() * 121);
        for (cx, cy) in near {
            for dy in -ACTIVE_CHUNKS..=ACTIVE_CHUNKS {
                for dx in -ACTIVE_CHUNKS..=ACTIVE_CHUNKS {
                    out.push((cx + dx, cy + dy));
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Wolves stalk the nearest person and bite, unless a lit fire is close. Returns which wolves
    /// moved on their own this tick (so they do not also wander).
    fn run_wolves(&mut self, idx: &[u32]) -> Vec<bool> {
        let tick = self.tick;
        let mut fires: Vec<(i64, i64)> =
            self.buildings.iter().filter(|b| b.kind.burns() && b.fuel > 0).map(|b| (b.x, b.y)).collect();
        // a tamed dog keeps watch: wolves keep away from it much as from a fire (it scares them where it stands)
        fires.extend(self.agents.iter().filter(|a| a.kind == AgentKind::Dog).map(|a| (a.x, a.y)));
        // by day wolves keep to themselves unless you walk right into them; dusk and night is their hunt
        // the very first day is a grace period: a newcomer learns before the pack hunts
        let aggro = if tick < crate::time::TICKS_PER_DAY || crate::time::daylight_permille(tick) >= 500 { WOLF_DAY_AGGRO_MM } else { WOLF_AGGRO_MM };
        let mut busy = vec![false; idx.len()];
        let mut bites: Vec<usize> = Vec::new();
        let sheltered: Vec<bool> = self.agents.iter().map(|a| self.sleeps_sheltered(a)).collect();
        for (k, &wi) in idx.iter().enumerate() {
            let w = &mut self.wild[wi as usize];
            if w.species != WildSpecies::Wolf {
                continue;
            }
            let wi = k;
            let step_dir = |w: &mut Wild, map: &Map, tx: i64, ty: i64, away: bool| {
                let (dx, dy) = if away { (w.x - tx, w.y - ty) } else { (tx - w.x, ty - w.y) };
                let len = ((dx * dx + dy * dy) as u64).isqrt().max(1) as i64;
                let (nx, ny) = (w.x + dx * WOLF_STEP_MM / len, w.y + dy * WOLF_STEP_MM / len);
                if !matches!(map.terrain_mm(nx, ny), None | Some(Terrain::Water)) {
                    w.x = nx;
                    w.y = ny;
                }
            };
            // after a bite a wolf draws off for a few seconds before it comes again (a wolf's count of its own
            // backing off is kept in its trust, which a wolf never otherwise has)
            if w.trust < 0 {
                w.trust += 1;
                if let Some(&(hx, hy)) = self.agents.iter().filter(|a| a.kind == AgentKind::Human).map(|a| (a.x, a.y)).collect::<Vec<_>>().iter().min_by_key(|&&(x, y)| dist2(x, y, w.x, w.y)) {
                    step_dir(w, &self.map, hx, hy, true);
                }
                w.settle();
                busy[wi] = true;
                continue;
            }
            let scare = fires
                .iter()
                .map(|&(fx, fy)| (dist2(fx, fy, w.x, w.y), fx, fy))
                .filter(|&(d, _, _)| d < FIRE_SCARE_MM * FIRE_SCARE_MM)
                .min();
            if let Some((_, fx, fy)) = scare {
                step_dir(w, &self.map, fx, fy, true);
                w.settle();
                busy[wi] = true;
                continue;
            }
            let target = self
                .agents
                .iter()
                .enumerate()
                .filter(|(i, a)| a.kind == AgentKind::Human && a.cave_view().is_none() && !sheltered[*i])
                .map(|(i, a)| (dist2(a.x, a.y, w.x, w.y), i, a.x, a.y))
                .min();
            if let Some((d2, ai, ax, ay)) = target.filter(|t| t.0 < aggro * aggro) {
                busy[wi] = true;
                if d2 > WOLF_BITE_RANGE_MM * WOLF_BITE_RANGE_MM {
                    step_dir(w, &self.map, ax, ay, false);
                    w.settle();
                } else if tick % WOLF_BITE_EVERY == w.id as u64 % WOLF_BITE_EVERY {
                    bites.push(ai);
                    w.trust = -WOLF_DRAW_OFF_TICKS;
                }
            }
        }
        // the first two days a newcomer is still learning: the bites are half as bad
        let mercy = if self.tick < 2 * crate::time::TICKS_PER_DAY { 2 } else { 1 };
        for ai in bites {
            let a = &mut self.agents[ai];
            let bite = a.inventory.gear().bite;
            a.hurt(crate::rules::Gear::cut(WOLF_BITE_DAMAGE / mercy, bite), Cause::Wolf);
            a.injury += crate::rules::Gear::cut(WOLF_BITE_BLEED / mercy, bite);
            let id = a.id;
            self.events.push(Event::Bitten(id));
        }
        busy
    }

    /// Rivers carry whoever is in them along: a swimmer fully, a wader half as much.
    fn run_currents(&mut self) {
        for a in self.agents.iter_mut().filter(|a| a.kind == AgentKind::Human && a.health > 0 && a.passage.is_none() && !self.air.iter().any(|f| f.agent == a.id)) {
            let (tx, ty) = (a.x.div_euclid(TILE_MM) as i32, a.y.div_euclid(TILE_MM) as i32);
            let depth = crate::map::water_depth(&self.map, tx, ty);
            if depth == 0 {
                continue;
            }
            let (cx, cy) = crate::map::current_mm(&self.map, tx, ty);
            let (cx, cy) = if depth == 2 { (cx, cy) } else { (cx / 2, cy / 2) };
            if self.map.terrain_mm(a.x + cx, a.y + cy).is_some() {
                a.x += cx;
                a.y += cy;
                a.z = i64::from(crate::map::elevation_at_mm(self.seed, a.x, a.y));
            }
        }
    }

    /// Once a game minute of the machine ages: boilers burst, wet live machines shock, refineries fume.
    pub(crate) fn run_hazards(&mut self) {
        if self.tick == 0 || !self.tick.is_multiple_of(HAZARD_EVERY) || self.settings.difficulty == Difficulty::Creative {
            return;
        }
        let (seed, tick) = (self.seed, self.tick);
        let risky = self.settings.difficulty == Difficulty::Realistic;
        let rain = self.weather() == crate::time::Weather::Rain;
        let live = if rain { self.electric_state().0 } else { Vec::new() };
        let burst: Vec<bool> = self.buildings.iter().enumerate().map(|(i, b)| b.steaming() && hash2(seed ^ 0xB015, i as i32, tick as i32) % 200 == 0).collect();
        for a in self.agents.iter_mut().filter(|a| a.kind == AgentKind::Human && a.health > 0 && a.cave_view().is_none()) {
            let near = |b: &Building, mm: i64| dist2(a.x, a.y, b.x, b.y) <= mm * mm;
            let exploded = self.buildings.iter().zip(&burst).any(|(b, on)| *on && near(b, 3_000));
            let wet_wire = self.buildings.iter().zip(&live).any(|(b, on)| *on && b.kind != BuildingKind::Pole && near(b, 1_500));
            let fuming = self.buildings.iter().any(|b| b.kind == BuildingKind::Refinery && b.job.is_some() && near(b, 2_000));
            let id = a.id.0 as i32;
            let roll = move |tag: u64| hash2(seed ^ tag, id, tick as i32);
            let mut strike = |a: &mut Agent, cause, harm, part: Option<BodyPart>, event: fn(AgentId) -> Event| {
                a.hurt(harm, cause);
                // the fever is the time left to treat the eye or ear
                if let Some(part) = part {
                    a.sick = a.sick.max(a.sickness(3_600));
                    if risky {
                        a.body.endanger(part, roll(0xE7E) as usize);
                    }
                }
                self.events.push(event(a.id));
            };
            if exploded {
                strike(a, Cause::Explosion, 3_000, Some(BodyPart::Ear), Event::Exploded);
            }
            if wet_wire && roll(0x2A9).is_multiple_of(50) {
                strike(a, Cause::Shock, 2_000, None, Event::Shocked);
            }
            if fuming && roll(0xF03E).is_multiple_of(50) {
                strike(a, Cause::Chemical, 500, Some(BodyPart::Eye), Event::Fumes);
            }
        }
    }

    fn run_needs(&mut self) {
        if self.settings.difficulty == Difficulty::Creative {
            // the sandbox: nothing wears a person down, and nothing kills them
            let settings = self.settings;
            for a in self.agents.iter_mut().filter(|a| a.kind == AgentKind::Human) {
                a.health = a.health_cap(&settings).max(1);
                a.hunger = MAX_STAT;
                a.thirst = MAX_STAT;
                a.warmth = MAX_STAT;
                a.stamina = MAX_STAT;
                a.injury = 0;
                a.sick = 0;
                a.broken = 0;
            }
        }
        let rules_now = self.rules_arc();
        let tick = self.tick;
        let settings_now = self.settings;
        let ambient = ambient_x10(tick, self.settings.season_days as u64);
        let sky = crate::time::weather(self.seed, tick, self.settings.season_days as u64);
        let spawn = self.spawn_mm;
        let defs = &*rules_now;
        let heat: Vec<(i64, i64, i64, bool)> = self
            .buildings
            .iter()
            .filter_map(|b| match b.kind {
                k if k.burns() && b.fuel > 0 => Some((b.x, b.y, FIRE_WARM_RADIUS_MM, true)),
                BuildingKind::Shelter => Some((b.x, b.y, defs.building(b.kind).radius_mm + SHELTER_EXTRA_MM, false)),
                _ => None,
            })
            .collect();
        let mut died = Vec::new();
        let mut infected = Vec::new();
        let mut lost = Vec::new();
        let risky = settings_now.difficulty == Difficulty::Realistic;
        let mut overheating = Vec::new();
        let seed = self.seed;
        {
            let natural_water: Vec<bool> = if self.agents.iter().any(|a| a.cave_view().is_some_and(|c| c.elevation_m() <= -60)) {
                self.agents.iter().map(|a| a.cave_view().map(|c| c.natural_tile()).is_some_and(|tile| self.natural_cave_flooded(tile))).collect()
            } else { Vec::new() };
            let Self { agents, buildings, .. } = self;
            for (ai, a) in agents.iter_mut().enumerate() {
                if a.kind.is_worker() {
                    if tick.is_multiple_of(a.kind.upkeep_decay_ticks()) {
                        a.hunger = (a.hunger - 1).max(0);
                    }
                    // Hungry workers help themselves from a nearby depot.
                    if a.hunger < WORKER_FEED_BELOW
                        && let Some(item) = a.kind.upkeep_item() {
                            let r2 = DEPOT_FEED_RADIUS_MM * DEPOT_FEED_RADIUS_MM;
                            if let Some(b) = buildings.iter_mut().find(|b| {
                                b.kind == BuildingKind::Depot
                                    && b.output[item as usize] > 0
                                    && dist2(b.x, b.y, a.x, a.y) <= r2
                            }) {
                                b.output[item as usize] -= 1;
                                a.hunger = (a.hunger + a.kind.upkeep_gain()).min(MAX_STAT);
                            }
                        }
                    continue;
                }
                if tick.is_multiple_of(13) {
                    a.hunger = (a.hunger - 1).max(0);
                }
                if tick.is_multiple_of(6) {
                    a.thirst = (a.thirst - 1).max(0);
                }
                // out in the rain or snow without cover the cold bites harder
                // (a fire keeps the rain off no one who lies down beside it)
                let asleep = a.is_asleep();
                let covered = a.cave_view().is_some() || heat.iter().any(|&(hx, hy, r, fire)| !(fire && asleep) && dist2(hx, hy, a.x, a.y) <= r * r);
                let gear = a.inventory.gear();
                let wet = if covered { 0 } else { (match sky { crate::time::Weather::Clear => 0, crate::time::Weather::Rain => 30, crate::time::Weather::Snow => 50 } - gear.dry).max(0) };
                let worn = gear.warmth;
                let mut target = ((ambient + worn - wet) * MAX_STAT / 150).clamp(0, MAX_STAT);
                for &(hx, hy, r, fire) in &heat {
                    if dist2(hx, hy, a.x, a.y) <= r * r {
                        target = target.max(if fire && asleep { MAX_STAT - wet * MAX_STAT / 150 } else if fire { MAX_STAT } else { SHELTER_WARMTH_FLOOR });
                    }
                }
                a.warmth = if a.warmth > target { (a.warmth - a.chill(tick)).max(target) } else { (a.warmth + 3).min(target) };

                if tick.is_multiple_of(10) {
                    // the one that reaches zero is named at death: thirst before hunger before cold
                    a.hurt((a.thirst == 0) as i32, Cause::Thirst);
                    a.hurt((a.hunger == 0) as i32, Cause::Hunger);
                    a.hurt((a.warmth < 500) as i32, Cause::Cold);
                }
                let warm_spot = heat.iter().any(|&(hx, hy, r, _)| dist2(hx, hy, a.x, a.y) <= r * r);
                let heal = if warm_spot { 3 } else { 1 };
                // swimming: it costs breath and the water chills; out of breath, you go under
                let depth = if natural_water.get(ai) == Some(&true) { 2 } else if a.cave_view().is_some() {
                    0
                } else if a.kind == AgentKind::Human {
                    crate::map::water_depth(&self.map, a.x.div_euclid(TILE_MM) as i32, a.y.div_euclid(TILE_MM) as i32)
                } else {
                    0
                };
                if depth == 2 {
                    a.stamina = (a.stamina - SPRINT_DRAIN / 2).max(0);
                    a.sprint = false;
                    a.warmth = (a.warmth - 2).max(0);
                    if a.stamina == 0 && tick.is_multiple_of(2) {
                        a.hurt(5, Cause::Drowning);
                    }
                } else if depth == 1 && tick.is_multiple_of(3) {
                    a.warmth = (a.warmth - 1).max(0);
                }
                // out in the summer sun with too little water
                if ambient >= HEAT_AMBIENT_X10 && a.thirst < HEAT_THIRST && !covered && depth == 0 && tick.is_multiple_of(10) {
                    a.hurt(1, Cause::Heat);
                    if tick.is_multiple_of(600) {
                        overheating.push(a.id);
                    }
                }
                a.body.traits.fade();
                // breath: running burns it, standing or walking brings it back
                if depth == 2 {
                } else if a.sprint && matches!(a.task, Task::Move { .. } | Task::Gather { .. } | Task::Hunt { .. }) {
                    a.stamina = (a.stamina - crate::rules::Gear::cut(SPRINT_DRAIN * 1000, -a.inventory.gear().tire) / 1000).max(0);
                    if tick.is_multiple_of(3) {
                        a.thirst = (a.thirst - 1).max(0);
                    }
                    if a.stamina == 0 {
                        a.sprint = false;
                    }
                } else {
                    a.stamina = (a.stamina + if a.sleep.tired() > 0 { TIRED_REGEN } else { SPRINT_REGEN }).min(MAX_STAT);
                }
                if a.broken > 0 {
                    a.broken = (a.broken - heal).max(0);
                }
                if a.injury > 0 {
                    a.injury = (a.injury - heal).max(0);
                    if tick.is_multiple_of(6) {
                        a.hurt(1, Cause::Bleeding);
                    }
                    // a wound that closes by itself, never cleaned or bound, may fester
                    if a.injury == 0 && crate::rng::hash2(seed ^ 0x1FEC, a.id.0 as i32, (tick % 1_000_000) as i32) % 100 < INFECTION_PCT {
                        a.sick += a.sickness(5_000);
                        if risky {
                            a.body.fester(seed, tick);
                        }
                        infected.push(a.id);
                    }
                }
                if a.sick > 0 {
                    a.sick = (a.sick - heal).max(0);
                    if tick.is_multiple_of(30) {
                        a.hurt(1, Cause::Sickness);
                    }
                    if tick.is_multiple_of(12) {
                        a.hunger = (a.hunger - 1).max(0);
                    }
                }
                if let Some(part) = a.body.settle(a.broken == 0, a.sick == 0, risky, seed ^ u64::from(a.id.0), tick) {
                    a.sprint &= a.can_run();
                    lost.push((a.id, part));
                }
                // what was eaten lately fades; a lopsided diet caps how healthy the body gets
                if a.kind == AgentKind::Human && tick.is_multiple_of(120) {
                    for g in a.nutrition.iter_mut() {
                        *g = g.saturating_sub(1);
                    }
                }
                let cap = a.health_cap(&settings_now);
                if tick.is_multiple_of(20) && a.injury == 0 && a.sick == 0 && a.hunger > 3000 && a.thirst > 3000 && a.warmth > 3000 && a.health < cap {
                    a.health = (a.health + 1).min(cap);
                }
                if a.health <= 0 {
                    // only the dev demo lowers health without `hurt`
                    died.push((a.id, a.body.last_cause.unwrap_or(Cause::Blow)));
                }
            }
        }
        self.events.extend(overheating.into_iter().map(Event::Overheating));
        self.events.extend(lost.into_iter().map(|(id, part)| Event::LimbLost(id, part)));
        for id in infected {
            self.events.push(Event::WoundInfected(id));
        }
        for (id, cause) in died {
            // Hardcore/save-reload is decided by the front end; the sim itself respawns with nothing.
            let fresh = Agent::new(id, self.seed, spawn.0, spawn.1);
            let old = std::mem::replace(&mut self.agents[id.0 as usize], fresh).body;
            let (seed, tick, difficulty) = (self.seed, self.tick, self.settings.difficulty);
            let body = &mut self.agents[id.0 as usize].body;
            body.traits = old.traits;
            body.born_tick = tick;
            self.events.push(Event::Died(id, cause));
            // only a life of a day or more teaches anything: dying on purpose over and over draws nothing
            if tick.saturating_sub(old.born_tick) >= TICKS_PER_DAY
                && let Some(kind) = body.traits.on_death(seed, id, tick, difficulty)
            {
                self.events.push(Event::TraitGained(id, kind));
            }
            self.clear_wolves_around(spawn);
        }
    }

    #[cfg(test)]
    pub(crate) fn reindex_wild(&mut self) {
        self.wild_index.rebuild(&self.wild);
    }

    /// A fresh start must not be a wolf's dinner: predators that were camping where someone respawns
    /// are driven out to well beyond their sight.
    fn clear_wolves_around(&mut self, (sx, sy): (i64, i64)) {
        let keep_out = WOLF_AGGRO_MM * 2;
        let dirs: [(i64, i64); 8] = [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)];
        let mut moved = false;
        for wi in 0..self.wild.len() {
            let w = &self.wild[wi];
            if w.species != WildSpecies::Wolf || dist2(w.x, w.y, sx, sy) >= keep_out * keep_out {
                continue;
            }
            let (dx, dy) = (w.x - sx, w.y - sy);
            let first = dirs.iter().enumerate().min_by_key(|(_, d)| (d.0 * 1000 - dx.signum() * 1000).pow(2) + (d.1 * 1000 - dy.signum() * 1000).pow(2)).map(|(i, _)| i).unwrap_or(0);
            for k in 0..8 {
                let d = dirs[(first + k) % 8];
                let (nx, ny) = (sx + d.0 * keep_out * 12 / 10, sy + d.1 * keep_out * 12 / 10);
                if !matches!(self.map.terrain_mm(nx, ny), None | Some(Terrain::Water)) {
                    self.wild[wi].x = nx;
                    self.wild[wi].y = ny;
                    moved = true;
                    break;
                }
            }
        }
        if moved {
            self.wild_index.rebuild(&self.wild);
        }
    }

    fn run_discoveries(&mut self) {
        let mut best = [0u16; ItemKind::COUNT];
        let mut person_full = false;
        for a in &self.agents {
            for (i, c) in a.inventory.counts.iter().enumerate() {
                best[i] = best[i].max(*c);
            }
            person_full |= a.kind == AgentKind::Human && a.inventory.is_full(a.capacity());
        }
        for (i, c) in best.iter().enumerate() {
            if *c > 0 {
                self.mark_seen(ItemKind::ALL[i]);
            }
        }
        let n = |k: ItemKind| best[k as usize];
        let has_campfire = self.buildings.iter().any(|b| b.kind == BuildingKind::Campfire);
        if n(ItemKind::Stone) >= 2 {
            self.discover(Discovery::SharpStone);
        }
        if n(ItemKind::SharpStone) >= 1 && n(ItemKind::Branch) >= 1 {
            self.discover(Discovery::StoneAxe);
        }
        if n(ItemKind::Branch) >= 2 && n(ItemKind::Fiber) >= 1 {
            self.discover(Discovery::Clamp);
        }
        if n(ItemKind::Wood) >= 3 {
            self.discover(Discovery::Fire);
        }
        // known once there is wood enough to build one (it costs ten): no finding it out only to be told it cannot be
        if self.knows(Discovery::Fire) && n(ItemKind::Wood) >= 10 {
            self.discover(Discovery::Shelter);
        }
        if has_campfire && n(ItemKind::Wood) >= 5 {
            self.discover(Discovery::Kiln);
        }
        if n(ItemKind::Clay) >= 1 && n(ItemKind::Stone) >= 2 {
            self.discover(Discovery::Furnace);
        }
        // iron wants a hotter, longer fire than copper: as in history it only comes after bronze is worked
        if n(ItemKind::IronOre) >= 1 && self.knows(Discovery::Furnace) && self.knows(Discovery::Bronzework) {
            self.discover(Discovery::Smelting);
        }
        if person_full {
            self.discover(Discovery::Depot);
        }
        if self.knows(Discovery::StoneAxe) && n(ItemKind::Wood) >= 6 {
            self.discover(Discovery::Workbench);
        }
        if n(ItemKind::SharpStone) >= 1 && n(ItemKind::Branch) >= 1 && n(ItemKind::Fiber) >= 1 {
            self.discover(Discovery::Spear);
        }
        if n(ItemKind::RawMeat) >= 1 && self.knows(Discovery::Fire) {
            self.discover(Discovery::Cooking);
        }
        if n(ItemKind::Fiber) >= 4 || n(ItemKind::Hide) >= 1 {
            self.discover(Discovery::Clothing);
        }
        if n(ItemKind::Herb) >= 1 {
            self.discover(Discovery::Medicine);
        }
        if self.knows(Discovery::Ironwork) && n(ItemKind::Wood) >= 4 {
            self.discover(Discovery::Mechanics);
        }
        if n(ItemKind::IronBloom) >= 1 && self.knows(Discovery::Workbench) {
            self.discover(Discovery::Ironwork);
        }
        if n(ItemKind::IronBloom) >= 1 {
            self.discover(Discovery::Workshop);
        }
        // the first metal: copper and tin melt in the clay furnace, no iron needed
        if n(ItemKind::CopperOre) >= 1 && n(ItemKind::TinOre) >= 1 && self.knows(Discovery::Furnace) {
            self.discover(Discovery::Alloying);
        }
        if n(ItemKind::Bronze) >= 1 && self.knows(Discovery::Workbench) {
            self.discover(Discovery::Bronzework);
        }
        if n(ItemKind::Stone) >= 2 && n(ItemKind::Branch) >= 1 && self.knows(Discovery::SharpStone) {
            self.discover(Discovery::Hammer);
        }
        if self.knows(Discovery::Electricity) && n(ItemKind::Sand) >= 1 && n(ItemKind::Coke) >= 1 {
            self.discover(Discovery::Electronics);
        }
        if self.knows(Discovery::Bronzework) {
            self.discover(Discovery::Geology);
        }
        if self.knows(Discovery::Spear) || n(ItemKind::RawFish) >= 1 {
            self.discover(Discovery::Fishing);
        }
        if n(ItemKind::CircuitBoard) >= 1 || n(ItemKind::Chip) >= 2 {
            self.discover(Discovery::Computing);
        }
        if self.knows(Discovery::Steam) && n(ItemKind::CopperIngot) >= 1 {
            self.discover(Discovery::Electricity);
        }
        if self.knows(Discovery::Steelmaking) && (n(ItemKind::Coal) >= 1 || n(ItemKind::Sand) >= 1) {
            self.discover(Discovery::Steam);
        }
        if self.knows(Discovery::Ironwork) && (n(ItemKind::Limestone) >= 1 || n(ItemKind::FireClay) >= 1) {
            self.discover(Discovery::Steelmaking);
        }
        if n(ItemKind::CopperOre) >= 1 && self.knows(Discovery::Pottery) && self.knows(Discovery::Fire) {
            self.discover(Discovery::Casting);
        }
        if n(ItemKind::Seed) >= 1 && self.knows(Discovery::StoneAxe) {
            self.discover(Discovery::Farming);
        }
        if n(ItemKind::Grain) >= 1 && self.knows(Discovery::Fire) {
            self.discover(Discovery::Milling);
        }
        if n(ItemKind::Clay) >= 2 && self.knows(Discovery::Fire) && self.knows(Discovery::Farming) {
            self.discover(Discovery::Pottery);
        }
        if n(ItemKind::Fiber) >= 6 && self.knows(Discovery::Clothing) && self.knows(Discovery::Farming) {
            self.discover(Discovery::Weaving);
        }
        // industry: each opens when its raw stuff is in hand among people who can use it
        if self.knows(Discovery::Steelmaking) && (n(ItemKind::Limestone) >= 1 || n(ItemKind::FireClay) >= 1) {
            self.discover(Discovery::Masonry);
        }
        if self.knows(Discovery::Masonry) && n(ItemKind::Lime) >= 1 {
            self.discover(Discovery::Cement);
        }
        if self.knows(Discovery::Steelmaking) && n(ItemKind::PigIron) >= 1 {
            self.discover(Discovery::Foundry);
        }
        if self.knows(Discovery::Steam) && self.knows(Discovery::Foundry) && n(ItemKind::Steel) >= 1 {
            self.discover(Discovery::Converter);
        }
        if self.knows(Discovery::Steam) && n(ItemKind::CastIronPart) >= 1 {
            self.discover(Discovery::Machining);
        }
        // life and craft: each opens from what is in hand among people who can use it
        let has_rack = self.buildings.iter().any(|b| b.kind == BuildingKind::DryingRack);
        if self.knows(Discovery::Pottery) && n(ItemKind::Plank) >= 2 {
            self.discover(Discovery::Throwing);
        }
        if self.knows(Discovery::Mechanics) && (n(ItemKind::Linseed) >= 1 || n(ItemKind::Seed) >= 6) {
            self.discover(Discovery::OilPressing);
        }
        if self.knows(Discovery::Pottery) && n(ItemKind::Hide) >= 2 {
            self.discover(Discovery::Tanning);
        }
        if self.knows(Discovery::Fire) && (n(ItemKind::Berries) >= 3 || n(ItemKind::RawMeat) >= 2 || n(ItemKind::RawFish) >= 2) {
            self.discover(Discovery::Curing);
        }
        if self.knows(Discovery::Curing) && has_rack {
            self.discover(Discovery::Smoking);
        }
        if self.knows(Discovery::Weaving) && n(ItemKind::Fiber) >= 8 {
            self.discover(Discovery::Ropemaking);
        }
        if self.knows(Discovery::Pottery) && n(ItemKind::Rope) >= 1 {
            self.discover(Discovery::Wells);
        }
        if self.knows(Discovery::Weaving) && self.knows(Discovery::Pottery) && n(ItemKind::Fiber) >= 10 {
            self.discover(Discovery::Felting);
        }
        if self.knows(Discovery::Mechanics) && n(ItemKind::Rope) >= 1 {
            self.discover(Discovery::Hoisting);
        }
        if n(ItemKind::Glass) >= 1 {
            self.discover(Discovery::Glassblowing);
        }
        if self.knows(Discovery::Weaving) && self.knows(Discovery::Pottery) && n(ItemKind::Cloth) >= 1 {
            self.discover(Discovery::Papermaking);
        }
        if self.knows(Discovery::Mechanics) && self.knows(Discovery::Papermaking) && n(ItemKind::Paper) >= 2 {
            self.discover(Discovery::Printing);
        }
        if n(ItemKind::Cotton) >= 1 || (self.knows(Discovery::Mechanics) && self.knows(Discovery::Weaving) && n(ItemKind::Thread) >= 2) {
            self.discover(Discovery::Ginning);
        }
        if self.knows(Discovery::Machining) && n(ItemKind::Thread) >= 1 {
            self.discover(Discovery::Spinning);
        }
        if self.knows(Discovery::Mechanics) && (n(ItemKind::CopperIngot) >= 1 || n(ItemKind::Sheet) >= 1 || n(ItemKind::Steel) >= 1) {
            self.discover(Discovery::Drawing);
        }
        // electricity and the late age
        let has_dynamo = self.buildings.iter().any(|b| b.kind == BuildingKind::Dynamo);
        if self.knows(Discovery::Electricity) && has_dynamo {
            self.discover(Discovery::HeavyCurrent);
        }
        if self.knows(Discovery::HeavyCurrent) && (n(ItemKind::Steel) >= 1 || n(ItemKind::PigIron) >= 1 || n(ItemKind::CopperIngot) >= 2 || n(ItemKind::Bauxite) >= 1) {
            self.discover(Discovery::ArcSmelting);
        }
        if self.knows(Discovery::Steam) && (n(ItemKind::Tar) >= 1 || n(ItemKind::Oil) >= 1 || n(ItemKind::Lime) >= 2) {
            self.discover(Discovery::Chemistry);
        }
        if self.knows(Discovery::Electronics) && n(ItemKind::Silicon) >= 1 {
            self.discover(Discovery::Semiconductors);
        }
        if self.knows(Discovery::Electronics) && (n(ItemKind::Transistor) >= 1 || n(ItemKind::CircuitBoard) >= 1 || n(ItemKind::Chip) >= 1) {
            self.discover(Discovery::Automation);
        }
        let has_animal = self.agents.iter().any(|a| matches!(a.kind, AgentKind::Dog | AgentKind::Ox | AgentKind::Horse));
        let has_draught = self.agents.iter().any(|a| matches!(a.kind, AgentKind::Ox | AgentKind::Horse));
        if has_draught && self.knows(Discovery::Bronzework) {
            self.discover(Discovery::Draught);
        }
        if has_animal && n(ItemKind::Wood) >= 4 && self.knows(Discovery::Farming) {
            self.discover(Discovery::Husbandry);
        }
    }

    /// The camp draws company: a person who lingers at a burning fire eventually draws a stray dog
    /// out of the dark, once. Chance is a pure function of seed and time, so every peer agrees.
    fn run_camp(&mut self) {
        const VISIT_RADIUS_MM: i64 = 6_000;
        if !self.tick.is_multiple_of(60) || self.milestone_done(Milestone::Visitor) || self.milestone_done(Milestone::Companion) {
            return;
        }
        let Some(fire) = self.buildings.iter().find(|b| b.kind == BuildingKind::Campfire && b.active()) else { return };
        let (fx, fy) = (fire.x, fire.y);
        let near = self.agents.iter().any(|a| a.kind == AgentKind::Human && dist2(a.x, a.y, fx, fy) <= VISIT_RADIUS_MM * VISIT_RADIUS_MM);
        if !near || !crate::rng::hash2(self.seed ^ 0xD06, (self.tick / 60) as i32, 0).is_multiple_of(40) {
            return;
        }
        let ang = (crate::rng::hash2(self.seed ^ 0xD07, (self.tick / 60) as i32, 1) % 6283) as f32 / 1000.0;
        let (x, y) = (fx + (ang.cos() * 11_000.0) as i64, fy + (ang.sin() * 11_000.0) as i64);
        if matches!(self.map.terrain_mm(x, y), None | Some(Terrain::Water)) {
            return; // try again next second; the dark was in the water
        }
        let id = self.wild.iter().map(|w| w.id).max().map_or(0, |m| m + 1);
        self.wild.push(crate::wildlife::Wild::new(id, crate::wildlife::WildSpecies::Dog, x, y));
        self.milestones |= Milestone::Visitor.bit();
        self.events.push(Event::Milestone(Milestone::Visitor));
    }

    /// What each item is worth: 1 for what is gathered, and for what is made the least its inputs cost (plus a little
    /// for the work) shared over what comes out. Used by the design table to keep new recipes honest.
    pub fn item_values(&self) -> [u32; ItemKind::COUNT] {
        let rules = self.rules();
        let mut v = [u32::MAX; ItemKind::COUNT];
        let made: std::collections::HashSet<usize> = rules.recipes.iter().flat_map(|r| r.outputs.iter().map(|o| o.item as usize)).collect();
        for k in 0..ItemKind::COUNT {
            if !made.contains(&k) {
                v[k] = 1;
            }
        }
        for _ in 0..12 {
            let mut changed = false;
            for r in rules.recipes.iter().filter(|r| r.discovery != Discovery::Retired && r.alloy.is_none()) {
                let mut cost: u64 = (r.ticks as u64 / 600).min(50) + r.steps.len() as u64;
                if r.inputs.iter().any(|c| v[c.item as usize] == u32::MAX) {
                    continue;
                }
                cost += r.inputs.iter().map(|c| v[c.item as usize] as u64 * c.n as u64).sum::<u64>();
                let outs: u64 = r.outputs.iter().map(|o| o.n as u64).sum::<u64>().max(1);
                let each = (cost / outs).max(1) as u32;
                for o in &r.outputs {
                    if each < v[o.item as usize] {
                        v[o.item as usize] = each;
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        for x in v.iter_mut() {
            if *x == u32::MAX {
                *x = 1;
            }
        }
        v
    }

    /// The design table: a new hand recipe from known things, as TOML to add to this world's rules. It may not give
    /// more than it takes by value, and every item in it must have been seen.
    pub fn design_recipe(&self, inputs: &[(ItemKind, u16)], output: (ItemKind, u16)) -> Result<String, Reject> {
        if inputs.is_empty() || inputs.len() > 4 || output.1 == 0 || inputs.iter().any(|&(_, n)| n == 0 || n > 20) || output.1 > 20 {
            return Err(Reject::Unbalanced);
        }
        if inputs.iter().any(|&(k, _)| !self.has_seen(k)) || !self.has_seen(output.0) {
            return Err(Reject::Unbalanced);
        }
        let v = self.item_values();
        let take: u64 = inputs.iter().map(|&(k, n)| v[k as usize] as u64 * n as u64).sum();
        let give = v[output.0 as usize] as u64 * output.1 as u64;
        if give > take {
            return Err(Reject::Unbalanced);
        }
        let n = self.rules().recipes.iter().filter(|r| r.id.starts_with("own_")).count() + 1;
        let snake = |k: ItemKind| serde_json_like(k);
        let ins: Vec<String> = inputs.iter().map(|&(k, c)| format!("{{ item = \"{}\", n = {c} }}", snake(k))).collect();
        Ok(format!(
            "\n[[recipe]]\nid = \"own_{n}\"\nname = \"Kendi tarifim {n}\"\ninputs = [{}]\noutputs = [{{ item = \"{}\", n = {} }}]\nticks = 0\ndiscovery = \"computing\"\n",
            ins.join(", "),
            snake(output.0),
            output.1
        ))
    }

    /// The loop: a new world grown from this one. Its seed is this world's state, it keeps the settings and the rules
    /// written here, and what was built here stands in it as ruins around the new spawn. The newcomer starts with
    /// nothing, as an ape, and the tribe has forgotten everything.
    pub fn next_cycle(&self) -> World {
        let mut w = World::with_size(crate::map::tag_seed_new_world(self.hash(), self.map.w.max(self.map.h)), self.map.w, self.map.h);
        w.settings = self.settings;
        if let Some((text, rules)) = &self.custom_rules {
            w.custom_rules = Some((text.clone(), std::sync::Arc::clone(rules)));
        }
        let (ox, oy) = self.spawn_mm;
        let (nx, ny) = w.spawn_mm;
        for b in self.buildings.iter().filter(|b| b.kind != BuildingKind::Ruin) {
            let (x, y) = (nx + (b.x - ox), ny + (b.y - oy));
            let on_land = w.map.terrain_mm(x, y).is_some_and(|t| t != Terrain::Water);
            if on_land && dist2(x, y, nx, ny) >= 4_000 * 4_000 && w.buildings.iter().all(|r| dist2(r.x, r.y, x, y) >= 1_800 * 1_800) {
                // the old kind is kept in the fuel field of a ruin (ruins never burn)
                w.buildings.push(Building { fuel: b.kind as u32, ..Building::new(BuildingKind::Ruin, x, y) });
            }
        }
        w.spawn_agent(nx, ny);
        w
    }

    /// Is there power at (x, y): a water wheel, windmill or working steam engine within 8 m, or an animal walking a
    /// gin within 6 m?
    pub fn powered_at(&self, x: i64, y: i64) -> bool {
        if self.mech_powered_at(x, y) {
            return true;
        }
        let live = self.electric_live();
        self.buildings.iter().zip(&live).any(|(b, &on)| on && b.kind == BuildingKind::ElectricMotor && dist2(b.x, b.y, x, y) <= 8_000 * 8_000)
    }

    /// Is a compressor on a live grid within 3 m of (x, y)? Its blast serves any furnace or converter there.
    pub fn compressor_near(&self, x: i64, y: i64) -> bool {
        let live = self.electric_live();
        self.buildings.iter().zip(&live).any(|(c, &on)| on && c.kind == BuildingKind::Compressor && dist2(c.x, c.y, x, y) <= 3_000 * 3_000)
    }

    /// Is there a crane within reach of a building site at (x, y)? It makes heavy buildings cheaper.
    pub fn crane_near(&self, x: i64, y: i64) -> bool {
        self.buildings.iter().any(|b| b.kind == BuildingKind::Crane && dist2(b.x, b.y, x, y) <= CRANE_REACH_MM * CRANE_REACH_MM)
    }

    /// Does the machine at `i` have what it needs round it (see `BuildingKind::requirement`)? Machines without a
    /// requirement are always ready. The panel reads this to say why a machine stands still.
    pub fn requirement_met(&self, i: usize) -> bool {
        let Some(b) = self.buildings.get(i) else { return false };
        let near = |px: i64, py: i64, r: i64| dist2(px, py, b.x, b.y) <= r * r;
        match b.kind.requirement() {
            None => true,
            Some(Requirement::Power) => self.powered_at(b.x, b.y),
            Some(Requirement::Grid) => self.electric_live().get(i).copied().unwrap_or(false),
            Some(Requirement::Steam) => self.buildings.iter().enumerate().any(|(j, w)| (w.steaming() || w.kind == BuildingKind::SteamEngine) && is_power_source(&self.buildings, j) && near(w.x, w.y, 8_000)),
            Some(r @ (Requirement::Blast | Requirement::StrongBlast)) => {
                self.compressor_near(b.x, b.y)
                    || self.buildings.iter().filter(|bl| bl.kind == BuildingKind::Bellows && near(bl.x, bl.y, 3_000)).any(|bl| {
                        self.powered_at(bl.x, bl.y)
                            || (r == Requirement::Blast && self.agents.iter().any(|a| a.kind == AgentKind::Human && dist2(a.x, a.y, bl.x, bl.y) <= 2_500 * 2_500))
                    })
            }
        }
    }

    /// Which buildings are on a live grid: a dynamo turned by mechanical power feeds it, and grid buildings within reach
    /// of a live one (12 m, or 36 m for a transformer at either end) are live too. When the dynamos stop, accumulators
    /// that still hold charge keep their wires live.
    pub fn electric_live(&self) -> Vec<bool> {
        self.electric_state().0
    }

    /// The live grid, and which of its buildings are live by a dynamo (the accumulators among them charge) rather than
    /// by an accumulator's stored charge (those drain).
    pub fn electric_state(&self) -> (Vec<bool>, Vec<bool>) {
        let n = self.buildings.len();
        let mut live = vec![false; n];
        let mut todo: Vec<usize> = Vec::new();
        for (i, b) in self.buildings.iter().enumerate() {
            if b.kind == BuildingKind::Dynamo && self.mech_powered_at(b.x, b.y) {
                live[i] = true;
                todo.push(i);
            }
        }
        self.spread_grid(&mut live, &mut todo);
        let fed = live.clone();
        // a dark grid with a charged accumulator on it lights up from the accumulator
        for i in 0..n {
            if !live[i] && self.buildings[i].kind == BuildingKind::Accumulator && self.buildings[i].fuel > 0 {
                live[i] = true;
                todo.push(i);
                self.spread_grid(&mut live, &mut todo);
            }
        }
        (live, fed)
    }

    fn spread_grid(&self, live: &mut [bool], todo: &mut Vec<usize>) {
        while let Some(i) = todo.pop() {
            let (x, y, reach) = (self.buildings[i].x, self.buildings[i].y, self.buildings[i].kind.grid_reach_mm());
            for (j, c) in self.buildings.iter().enumerate() {
                let r = reach.max(c.kind.grid_reach_mm());
                if !live[j] && c.kind.on_grid() && dist2(c.x, c.y, x, y) <= r * r {
                    live[j] = true;
                    todo.push(j);
                }
            }
        }
    }

    /// Mechanical power at (x, y): water wheel, windmill or steam within 8 m, or an animal at a gin within 6 m.
    fn mech_powered_at(&self, x: i64, y: i64) -> bool {
        let near = |px: i64, py: i64, r: i64| dist2(px, py, x, y) <= r * r;
        self.buildings.iter().enumerate().any(|(i, w)| is_power_source(&self.buildings, i) && near(w.x, w.y, 8_000))
            || self.buildings.iter().filter(|g| g.kind == BuildingKind::AnimalGin && near(g.x, g.y, 6_000)).any(|g| self.agents.iter().any(|a| matches!(a.kind, AgentKind::Ox | AgentKind::Horse) && dist2(a.x, a.y, g.x, g.y) <= PEN_RADIUS_MM * PEN_RADIUS_MM))
    }

    /// Accumulators, once a second: one on a grid a dynamo feeds takes on charge; one holding the grid up alone gives it off.
    fn run_grid_storage(&mut self, live: &[bool], fed: &[bool]) {
        if !self.tick.is_multiple_of(TICKS_PER_SECOND_U64) {
            return;
        }
        for (i, b) in self.buildings.iter_mut().enumerate().filter(|(_, b)| b.kind == BuildingKind::Accumulator) {
            if fed[i] {
                b.fuel = (b.fuel + ACCUMULATOR_CHARGE).min(ACCUMULATOR_CAP);
            } else if live[i] && b.fuel > 0 {
                b.fuel -= 1;
            }
        }
    }

    /// The railway a track's wagon runs to: the nearest other one within range.
    pub fn rail_partner(&self, i: usize) -> Option<usize> {
        let a = self.buildings.get(i)?;
        self.buildings.iter().enumerate().filter(|(j, b)| *j != i && b.kind == BuildingKind::Railway && dist2(a.x, a.y, b.x, b.y) <= RAIL_RANGE_MM * RAIL_RANGE_MM).min_by_key(|(_, b)| dist2(a.x, a.y, b.x, b.y)).map(|(j, _)| j)
    }

    /// Railways, once a second: a powered track loads what the stations within 6 m have made into its wagon, and every few
    /// seconds (more the farther it goes) the wagon runs to the nearest other track and tips its load into the depot within
    /// 12 m of it. A wagon with no depot to go to keeps its load. The load lives in the track's own `output`.
    fn run_rails(&mut self) {
        if !self.tick.is_multiple_of(TICKS_PER_SECOND_U64) || !self.buildings.iter().any(|b| b.kind == BuildingKind::Railway) {
            return;
        }
        let rails: Vec<usize> = self.buildings.iter().enumerate().filter(|(_, b)| b.kind == BuildingKind::Railway).map(|(i, _)| i).collect();
        let second = self.tick / TICKS_PER_SECOND_U64;
        for ri in rails {
            let (rx, ry) = (self.buildings[ri].x, self.buildings[ri].y);
            if !self.powered_at(rx, ry) {
                continue;
            }
            let near = |x: i64, y: i64, r: i64| dist2(x, y, rx, ry) <= r * r;
            // load
            let mut load = [0u16; ItemKind::COUNT];
            for (j, b) in self.buildings.iter_mut().enumerate() {
                if j != ri && !matches!(b.kind, BuildingKind::Depot | BuildingKind::Cellar | BuildingKind::Cooler | BuildingKind::Railway | BuildingKind::Conveyor) && near(b.x, b.y, 6_000) {
                    for (k, n) in b.output.iter_mut().enumerate() {
                        load[k] += std::mem::take(n);
                    }
                }
            }
            for (k, n) in load.iter().enumerate() {
                self.buildings[ri].output[k] += n;
            }
            // run
            let Some(pj) = self.rail_partner(ri) else { continue };
            let (px, py) = (self.buildings[pj].x, self.buildings[pj].y);
            let trip = RAIL_TRIP_BASE_S + (dist2(rx, ry, px, py) as f64).sqrt() as u64 / 10_000;
            if !(second + ri as u64).is_multiple_of(trip) || self.buildings[ri].output_total() == 0 {
                continue;
            }
            let Some(depot) = self.buildings.iter().enumerate().filter(|(_, b)| b.kind == BuildingKind::Depot && dist2(b.x, b.y, px, py) <= 12_000 * 12_000).min_by_key(|(_, b)| dist2(b.x, b.y, px, py)).map(|(j, _)| j) else { continue };
            let cargo = std::mem::replace(&mut self.buildings[ri].output, [0; ItemKind::COUNT]);
            for (k, n) in cargo.iter().enumerate() {
                self.buildings[depot].output[k] += n;
            }
            if self.milestones & Milestone::BeltLine.bit() == 0 {
                self.milestones |= Milestone::BeltLine.bit();
                self.events.push(Event::Milestone(Milestone::BeltLine));
            }
        }
    }

    /// Assembly robots, once a second, on a live grid: the robot runs a chain of recipes by itself. It pulls whatever its
    /// chosen recipe (or, without one, the first it could start) lacks from the output of the machines within 6 m, and hands
    /// its own output on to any neighbouring machine that is set to make something from it.
    fn run_robots(&mut self, live: &[bool]) {
        if !self.tick.is_multiple_of(TICKS_PER_SECOND_U64) {
            return;
        }
        let robots: Vec<usize> = self.buildings.iter().enumerate().filter(|(i, b)| b.kind == BuildingKind::AssemblyRobot && live[*i]).map(|(i, _)| i).collect();
        if robots.is_empty() {
            return;
        }
        let rules_now = self.rules_arc();
        let recipes = &rules_now.recipes;
        for ri in robots {
            let (rx, ry) = (self.buildings[ri].x, self.buildings[ri].y);
            let near: Vec<usize> = (0..self.buildings.len()).filter(|&j| j != ri && dist2(self.buildings[j].x, self.buildings[j].y, rx, ry) <= ROBOT_REACH_MM * ROBOT_REACH_MM).collect();
            // which recipe it works: the one set on it, else the first of its own it can be fed for
            let chosen = self.buildings[ri].auto.or_else(|| {
                let stocked: Vec<u16> = {
                    let mut have = self.buildings[ri].input;
                    for &j in &near {
                        if !matches!(self.buildings[j].kind, BuildingKind::AssemblyRobot) {
                            for (k, n) in self.buildings[j].output.iter().enumerate() {
                                have[k] = have[k].saturating_add(*n);
                            }
                        }
                    }
                    recipes.iter().enumerate().filter(|(_, r)| r.station == Some(BuildingKind::AssemblyRobot) && r.inputs.iter().all(|c| have[c.item as usize] >= c.n)).map(|(i, _)| i as u16).collect()
                };
                stocked.first().copied()
            });
            if let Some(rec) = chosen {
                if self.buildings[ri].auto.is_none() {
                    self.buildings[ri].auto = Some(rec);
                }
                // pull what is missing
                for c in &recipes[rec as usize].inputs {
                    let mut need = (c.n * 2).saturating_sub(self.buildings[ri].input[c.item as usize]);
                    for &j in &near {
                        if need == 0 {
                            break;
                        }
                        if self.buildings[j].kind == BuildingKind::AssemblyRobot {
                            continue;
                        }
                        let take = self.buildings[j].output[c.item as usize].min(need);
                        self.buildings[j].output[c.item as usize] -= take;
                        self.buildings[ri].input[c.item as usize] += take;
                        need -= take;
                    }
                }
            }
            // hand on: what a neighbouring machine is set to make something from
            for &j in &near {
                let Some(want) = self.buildings[j].auto.map(|a| &recipes[a as usize]) else { continue };
                if self.buildings[j].kind == BuildingKind::AssemblyRobot {
                    continue;
                }
                for c in &want.inputs {
                    let take = self.buildings[ri].output[c.item as usize].min(STATION_INPUT_CAP.saturating_sub(self.buildings[j].input[c.item as usize]));
                    self.buildings[ri].output[c.item as usize] -= take;
                    self.buildings[j].input[c.item as usize] += take;
                }
            }
        }
    }

    /// What the telegraph or radio at `i` reports: every depot, cellar or cooler held by another station of the same kind
    /// that is on the grid (telegraph: on the same live wires; radio: within radio range), as (building index, stored goods).
    /// Empty when the set is dark.
    pub fn remote_depots(&self, i: usize) -> Vec<(usize, u32)> {
        let Some(b) = self.buildings.get(i) else { return Vec::new() };
        if !matches!(b.kind, BuildingKind::Telegraph | BuildingKind::Radio) {
            return Vec::new();
        }
        let live = self.electric_live();
        if !live.get(i).copied().unwrap_or(false) {
            return Vec::new();
        }
        let range = if b.kind == BuildingKind::Radio { RADIO_RANGE_MM } else { i64::MAX / 4 };
        // the other sets of the same kind that are live too (a telegraph needs the same wires, which is what live means here)
        let sets: Vec<usize> = self.buildings.iter().enumerate().filter(|(j, o)| *j != i && o.kind == b.kind && live[*j] && dist2(o.x, o.y, b.x, b.y) <= range.saturating_mul(range).min(i64::MAX / 4)).map(|(j, _)| j).collect();
        let reach = 15_000i64;
        let mut out = Vec::new();
        for (j, d) in self.buildings.iter().enumerate() {
            if matches!(d.kind, BuildingKind::Depot | BuildingKind::Cellar | BuildingKind::Cooler) && sets.iter().any(|&s| dist2(self.buildings[s].x, self.buildings[s].y, d.x, d.y) <= reach * reach) {
                out.push((j, d.output.iter().map(|&n| n as u32).sum()));
            }
        }
        out
    }

    /// Does the machine at `i` stand working right now? `live` is `electric_live()` (taken once for a whole frame).
    pub fn working_with(&self, i: usize, live: &[bool]) -> bool {
        let Some(b) = self.buildings.get(i) else { return false };
        match b.kind {
            BuildingKind::Compressor | BuildingKind::Cooler | BuildingKind::Telegraph | BuildingKind::Radio | BuildingKind::Transformer => live.get(i).copied().unwrap_or(false),
            BuildingKind::Accumulator => live.get(i).copied().unwrap_or(false) && b.fuel > 0,
            BuildingKind::SteamPump => self.requirement_met(i),
            BuildingKind::Railway => b.output_total() > 0 && self.powered_at(b.x, b.y),
            _ => {
                let gated = matches!(b.kind.requirement(), Some(Requirement::Power | Requirement::Steam | Requirement::StrongBlast | Requirement::Grid));
                b.active() && (!gated || if b.kind.needs_grid() { live.get(i).copied().unwrap_or(false) } else { self.requirement_met(i) })
            }
        }
    }

    /// Powered belts, once a second: everything the stations within 3 m have made goes to the nearest depot within
    /// 12 m. Power is a water wheel or windmill within 8 m, or an animal at a gin within 6 m.
    fn run_conveyors(&mut self) {
        if !self.tick.is_multiple_of(TICKS_PER_SECOND_U64) {
            return;
        }
        let belts: Vec<(i64, i64)> = self.buildings.iter().filter(|b| b.kind == BuildingKind::Conveyor).map(|b| (b.x, b.y)).collect();
        let mut moved_any = false;
        for (cx, cy) in belts {
            let near = |x: i64, y: i64, r: i64| dist2(x, y, cx, cy) <= r * r;
            let water = self.buildings.iter().enumerate().any(|(i, w)| is_power_source(&self.buildings, i) && near(w.x, w.y, 8_000));
            let animal = self.buildings.iter().filter(|g| g.kind == BuildingKind::AnimalGin && near(g.x, g.y, 6_000)).any(|g| self.agents.iter().any(|a| matches!(a.kind, AgentKind::Ox | AgentKind::Horse) && dist2(a.x, a.y, g.x, g.y) <= PEN_RADIUS_MM * PEN_RADIUS_MM));
            if !water && !animal {
                continue;
            }
            let Some(depot) = self.buildings.iter().enumerate().filter(|(_, b)| b.kind == BuildingKind::Depot && near(b.x, b.y, 12_000)).min_by_key(|(_, b)| dist2(b.x, b.y, cx, cy)).map(|(i, _)| i) else { continue };
            let mut load = [0u16; ItemKind::COUNT];
            for b in self.buildings.iter_mut().filter(|b| !matches!(b.kind, BuildingKind::Depot | BuildingKind::Conveyor) && dist2(b.x, b.y, cx, cy) <= 3_000 * 3_000) {
                for (i, n) in b.output.iter_mut().enumerate() {
                    load[i] += std::mem::take(n);
                }
            }
            if load.iter().any(|&n| n > 0) {
                moved_any = true;
                for (i, n) in load.iter().enumerate() {
                    self.buildings[depot].output[i] += n;
                }
            }
        }
        if moved_any && self.milestones & Milestone::BeltLine.bit() == 0 {
            self.milestones |= Milestone::BeltLine.bit();
            self.events.push(Event::Milestone(Milestone::BeltLine));
        }
    }

    /// Every in-game hour a share of each food stack goes bad and turns to manure: how much is a pure function of
    /// seed and time (the fraction left over is rounded by a hash), so peers agree and nothing new is saved. Winter
    /// halves it, each storage jar in a depot slows it there, and the realistic setting doubles it.
    fn run_spoilage(&mut self) {
        const HOUR: u64 = TICKS_PER_DAY / 24;
        if !self.tick.is_multiple_of(HOUR) || self.tick == 0 {
            return;
        }
        let rules_now = self.rules_arc();
        if rules_now.perish.is_empty() {
            return;
        }
        let mut scale: u32 = if self.season() == 3 { 500 } else { 1000 };
        if self.settings.difficulty == Difficulty::Realistic {
            scale *= 2;
        }
        let (seed, tick) = (self.seed, self.tick);
        let live = self.electric_live();
        let spoil = |counts: &mut [u16; ItemKind::COUNT], salt: i32, jar_slow: u32, mut gone: Option<&mut Vec<(ItemKind, u16)>>| {
            for p in &rules_now.perish {
                let c = counts[p.item as usize] as u64;
                if c == 0 {
                    continue;
                }
                // expected loss this hour, in thousandths of a unit
                let x = c * p.per_day as u64 * scale as u64 / 1000 / jar_slow as u64 / 24;
                let roll = crate::rng::hash2(seed ^ 0x5B011, salt.wrapping_mul(97).wrapping_add(p.item as i32), (tick / HOUR) as i32) % 1000;
                let lost = ((x / 1000) + (roll < x % 1000) as u64).min(c) as u16;
                if lost > 0 {
                    counts[p.item as usize] -= lost;
                    counts[ItemKind::Manure as usize] += lost;
                    if let Some(g) = gone.as_mut() {
                        g.push((p.item, lost));
                    }
                }
            }
        };
        let mut spoiled = Vec::new();
        for a in self.agents.iter_mut() {
            let mut gone = Vec::new();
            spoil(&mut a.inventory.counts, a.id.0 as i32, 1, Some(&mut gone));
            if a.kind == AgentKind::Human {
                spoiled.extend(gone.into_iter().map(|(k, n)| (a.id, k, n)));
            }
        }
        for (i, b) in self.buildings.iter_mut().enumerate() {
            // storage jars in a depot: each one slows the spoiling there, up to four
            let jars = match b.kind {
                BuildingKind::Depot => b.output[ItemKind::LargePot as usize].min(4) as u32,
                // a cellar: cool and dark, five times slower
                BuildingKind::Cellar => 4,
                // a cooler on a live grid: three times the cellar's keeping (a dead one is just a box)
                BuildingKind::Cooler if live.get(i).copied().unwrap_or(false) => 14,
                _ => 0,
            };
            spoil(&mut b.input, 100_000 + i as i32 * 2, 1, None);
            spoil(&mut b.output, 100_001 + i as i32 * 2, 1 + jars, None);
        }
        for (agent, item, n) in spoiled {
            self.events.push(Event::Spoiled { agent, item, n });
        }
    }

    fn run_milestones(&mut self) {
        let has_building = |k: BuildingKind| self.buildings.iter().any(|b| b.kind == k);
        let has_agent = |f: fn(AgentKind) -> bool| self.agents.iter().any(|a| f(a.kind));
        let made = |k: ItemKind| self.produced[k as usize] > 0;
        let conditions = [
            (Milestone::FirstFire, has_building(BuildingKind::Campfire)),
            (Milestone::Shelter, has_building(BuildingKind::Shelter)),
            (Milestone::Companion, has_agent(|k| matches!(k, AgentKind::Dog | AgentKind::Ox | AgentKind::Horse))),
            (Milestone::Charcoal, made(ItemKind::Charcoal)),
            (Milestone::Iron, made(ItemKind::IronBloom)),
            (Milestone::IronTools, made(ItemKind::IronAxe) && made(ItemKind::IronPickaxe)),
            // set when a water-driven trip hammer finishes its work (run_buildings)
            (Milestone::Mechanism, false),
            (Milestone::Automaton, has_agent(|k| k == AgentKind::Bot)),
        ];
        for (m, ok) in conditions {
            if ok && !self.milestone_done(m) {
                self.milestones |= m.bit();
                self.events.push(Event::Milestone(m));
            }
        }
        let bronze = [
            (Milestone::Bronze, made(ItemKind::Bronze)),
            (Milestone::BronzeTools, made(ItemKind::BronzeAxe) && made(ItemKind::BronzePickaxe)),
            (Milestone::Wheel, made(ItemKind::Cart)),
            (Milestone::Plow, made(ItemKind::Plow)),
        ];
        for (m, ok) in bronze {
            if ok && !self.milestone_done(m) {
                self.milestones |= m.bit();
                self.events.push(Event::Milestone(m));
            }
        }
        let copper = [
            (Milestone::FirstMetal, made(ItemKind::CopperIngot) || made(ItemKind::CopperAxeHead) || made(ItemKind::CopperPickHead) || made(ItemKind::CopperKnifeHead)),
            (Milestone::CopperTools, made(ItemKind::CopperAxe) && made(ItemKind::CopperPickaxe)),
        ];
        for (m, ok) in copper {
            if ok && !self.milestone_done(m) {
                self.milestones |= m.bit();
                self.events.push(Event::Milestone(m));
            }
        }
        if self.milestone_done(Milestone::FirstMetal) && self.milestone_done(Milestone::CopperTools) && !self.milestone_done(Milestone::CopperAge) {
            self.milestones |= Milestone::CopperAge.bit();
            self.events.push(Event::Milestone(Milestone::CopperAge));
        }
        let steel = [
            (Milestone::Steel, made(ItemKind::Steel)),
            (Milestone::CardBot, self.agents.iter().any(|a| a.kind == AgentKind::Bot && !a.route.is_empty())),
        ];
        for (m, ok) in steel {
            if ok && !self.milestone_done(m) {
                self.milestones |= m.bit();
                self.events.push(Event::Milestone(m));
            }
        }
        let steam_goals = [(Milestone::Coal, self.has_seen(ItemKind::Coal)), (Milestone::Glass, made(ItemKind::Glass))];
        for (m, ok) in steam_goals {
            if ok && !self.milestone_done(m) {
                self.milestones |= m.bit();
                self.events.push(Event::Milestone(m));
            }
        }
        let electronics = [
            (Milestone::Silicon, made(ItemKind::Silicon)),
            // a chip carries its transistors and stands in for the board, so the chip path to a computer counts as well
            (Milestone::Transistor, made(ItemKind::Transistor) || made(ItemKind::Chip)),
            (Milestone::CircuitBoard, made(ItemKind::CircuitBoard) || made(ItemKind::Chip)),
            (Milestone::DesignWritten, self.custom_rules.is_some()),
        ];
        for (m, ok) in electronics {
            if ok && !self.milestone_done(m) {
                self.milestones |= m.bit();
                self.events.push(Event::Milestone(m));
            }
        }
        if [Milestone::Silicon, Milestone::Transistor, Milestone::CircuitBoard].iter().all(|m| self.milestone_done(*m)) && !self.milestone_done(Milestone::ElectronicsAge) {
            self.milestones |= Milestone::ElectronicsAge.bit();
            self.events.push(Event::Milestone(Milestone::ElectronicsAge));
        }
        if [Milestone::ComputerOn, Milestone::DesignWritten].iter().all(|m| self.milestone_done(*m)) && !self.milestone_done(Milestone::ComputerAge) {
            self.milestones |= Milestone::ComputerAge.bit();
            self.events.push(Event::Milestone(Milestone::ComputerAge));
        }
        let electric_age = [Milestone::Electricity, Milestone::ElectricMotor, Milestone::ElectricLight].iter().all(|m| self.milestone_done(*m));
        if electric_age && !self.milestone_done(Milestone::ElectricAge) {
            self.milestones |= Milestone::ElectricAge.bit();
            self.events.push(Event::Milestone(Milestone::ElectricAge));
        }
        let steam_age = [Milestone::Coal, Milestone::SteamPower, Milestone::DrainMine, Milestone::Glass].iter().all(|m| self.milestone_done(*m));
        if steam_age && !self.milestone_done(Milestone::SteamAge) {
            self.milestones |= Milestone::SteamAge.bit();
            self.events.push(Event::Milestone(Milestone::SteamAge));
        }
        let steel_age = [Milestone::Steel, Milestone::WindPower, Milestone::BeltLine, Milestone::Automaton, Milestone::CardBot].iter().all(|m| self.milestone_done(*m));
        if steel_age && !self.milestone_done(Milestone::SteelAge) {
            self.milestones |= Milestone::SteelAge.bit();
            self.events.push(Event::Milestone(Milestone::SteelAge));
        }
        let neolithic = [(Milestone::Harvest, made(ItemKind::Grain)), (Milestone::Bread, made(ItemKind::Bread))];
        for (m, ok) in neolithic {
            if ok && !self.milestone_done(m) {
                self.milestones |= m.bit();
                self.events.push(Event::Milestone(m));
            }
        }
        // the first winter is over (spring of the second year) and someone came through it fed
        let year = TICKS_PER_DAY * self.settings.season_days as u64 * 4;
        let wintered = self.tick >= year && self.agents.iter().any(|a| a.kind == AgentKind::Human && a.hunger > 0);
        if wintered && !self.milestone_done(Milestone::Winter) {
            self.milestones |= Milestone::Winter.bit();
            self.events.push(Event::Milestone(Milestone::Winter));
        }
        let farmers = self.milestone_done(Milestone::Harvest) && self.milestone_done(Milestone::Bread) && made(ItemKind::Pot) && self.milestone_done(Milestone::Winter);
        if farmers && !self.milestone_done(Milestone::NeolithicAge) {
            self.milestones |= Milestone::NeolithicAge.bit();
            self.events.push(Event::Milestone(Milestone::NeolithicAge));
        }
        let bronze_age = [Milestone::Bronze, Milestone::BronzeTools, Milestone::Wheel, Milestone::Plow, Milestone::AnimalPower].iter().all(|m| self.milestone_done(*m));
        if bronze_age && !self.milestone_done(Milestone::BronzeAge) {
            self.milestones |= Milestone::BronzeAge.bit();
            self.events.push(Event::Milestone(Milestone::BronzeAge));
        }
        // the automaton belongs to the steel and mechanical age now
        let all = conditions.iter().filter(|(m, _)| *m != Milestone::Automaton).all(|(m, _)| self.milestone_done(*m));
        if all && !self.milestone_done(Milestone::IronAge) {
            self.milestones |= Milestone::IronAge.bit();
            self.events.push(Event::Milestone(Milestone::IronAge));
        }
    }

    /// Advance one fixed step. Commands must be in a deterministic order (sorted by the caller/lockstep layer).
    pub fn step(&mut self, commands: &[Command]) {
        self.grow_chunks();
        for c in commands {
            if c.kind == CommandKind::Join {
                self.join_player();
            } else {
                self.apply_command(c);
            }
        }
        self.run_tasks();
        self.run_natural_cave_tasks();
        // A walker changes contact at the lip after either movement pass has taken its step.
        self.run_cave_gaps();
        self.run_physics();
        self.run_taming();
        self.run_hunting();
        self.run_crafting();
        self.run_caves();
        self.run_routes();
        self.run_buildings();
        self.run_wildlife();
        self.run_hazards();
        self.run_needs();
        self.run_surface();
        self.run_currents();
        self.run_spoilage();
        self.run_discoveries();
        self.run_camp();
        self.run_milestones();
        self.run_journal();
        // last: every harm of this tick has been done
        self.run_sleep();
        self.tick += 1;
    }

    /// Cheap state hash for desync detection / determinism tests (word-wise multiply-xorshift).
    pub fn hash(&self) -> u64 {
        let mut h: u64 = 0xcbf29ce484222325;
        // one multiply per value (FNV over bytes was 8x slower and the hash covers every animal)
        let mut feed = |v: u64| {
            h = (h ^ v).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            h ^= h >> 32;
        };
        feed(self.seed);
        feed(self.settings.season_days as u64 | (self.settings.difficulty as u64) << 8);
        if let Some((_, r)) = &self.custom_rules {
            feed(r.checksum);
        }
        feed(self.map.w as u64);
        feed(self.map.h as u64);
        feed(self.tick);
        feed(self.known);
        feed(self.milestones);
        // the upper half only once items beyond 64 have been seen, so older states keep their hash
        feed(self.seen as u64);
        if self.seen >> 64 != 0 {
            feed((self.seen >> 64) as u64);
        }
        if self.seen_hi != 0 {
            feed(self.seen_hi as u64);
            feed((self.seen_hi >> 64) as u64);
        }
        for p in self.produced {
            feed(p as u64);
        }
        feed(self.node_acc);
        // only once something has burned, so a world that never saw fire keeps the hash it had
        for (&(tx, ty), b) in &self.burn {
            feed((tx as u32 as u64) << 32 | ty as u32 as u64);
            feed(b.born ^ b.until << 1 ^ b.fire as u64);
        }
        for b in &self.buildings {
            feed(b.kind as u64);
            feed(b.x as u64);
            feed(b.y as u64);
            feed(b.fuel as u64);
            if let Some(j) = &b.job {
                feed(1 + j.recipe as u64);
                feed(j.remaining as u64);
            }
            feed(b.auto.map_or(0, |r| 1 + r as u64));
            feed(b.temp as u64 | (b.fertility as u64) << 16);
            for c in b.input {
                feed(c as u64);
            }
            for c in b.output {
                feed(c as u64);
            }
        }
        for w in &self.wild {
            feed(w.id as u64);
            feed(w.x as u64);
            feed(w.y as u64);
            feed(w.trust as u64);
        }
        for a in &self.agents {
            feed(a.id.0 as u64);
            feed(a.kind as u64);
            feed(a.x as u64);
            feed(a.y as u64);
            feed(a.health as u64);
            feed(a.hunger as u64);
            feed(a.injury as u64);
            feed(a.broken as u64);
            // nothing is fed for an untouched body, so a format-33 save still matches its stored hash
            if a.body != Default::default() {
                for byte in postcard::to_allocvec(&a.body).expect("serialize body") {
                    feed(u64::from(byte));
                }
            }
            if a.sleep != Default::default() {
                feed(0x51EE_0000_0000 | u64::from(a.sleep.awake) << 1 | u64::from(a.sleep.asleep));
            }
            feed(a.stamina as u64 | (a.sprint as u64) << 32);
            feed(a.path.len() as u64 | (a.generation as u64) << 40);
            for &(k, n) in &a.wear {
                feed((k as u64) << 16 | n as u64);
            }
            feed(a.nutrition[0] as u64 | (a.nutrition[1] as u64) << 16 | (a.nutrition[2] as u64) << 32);
            if let Task::Craft { step, done, hits, score, stack, n, .. } = a.task {
                feed(0xC0DE_0000 | (done as u64) << 8 | hits as u64 | (score as u64) << 20 | (step as u64) << 40);
                for (c, w) in stack.iter().take(n as usize) {
                    feed((*c as u8 as u64) << 8 | *w as u64);
                }
            }
            if let Some(c) = a.cave_view() {
                feed(0xCA7E_0000 | c.leaving as u64 | (c.light as u64) << 24);
                feed(a.z as u64);
                if let Some(route) = &a.walk_route {
                    for f in &route.remaining {
                        feed((f.x as u64) << 32 | f.y as u32 as u64);
                        feed(f.z_mm as u64);
                    }
                }
            }
            if let Some(z) = a.floor_target { feed(0xCA7E_F100 ^ z as u64); }
            if let Some(p) = a.after_entry {
                for v in [p.x_mm, p.y_mm, p.z_mm] { feed(v as u64); }
            }
            if let Some(command) = &a.after_surface {
                for byte in postcard::to_allocvec(command).expect("serialize pending command") {
                    feed(u64::from(byte));
                }
            }
            if let Some(&(px, py)) = a.path.last() {
                feed((px as u64) << 32 | py as u64 & 0xffff_ffff);
            }
            feed(a.sick as u64);
            feed(a.thirst as u64);
            feed(a.warmth as u64);
            feed(a.route.len() as u64);
            feed(a.route_i as u64);
            for c in a.inventory.counts {
                feed(c as u64);
            }
        }
        for tile in &self.dug_cave {
            feed(0xCA7E_2026);
            feed((tile.x as u64) << 32 | tile.y as u32 as u64);
            feed(tile.z as u16 as u64);
        }
        for tile in &self.cave_rubble {
            feed(0xCA7E_2027);
            feed((tile.x as u64) << 32 | tile.y as u32 as u64);
            feed(tile.z as u16 as u64);
        }
        for f in &self.air {
            feed(f.agent.0 as u64);
            for v in [f.x, f.y, f.z, f.vx, f.vy, f.vz, f.top] {
                feed(v as u64);
            }
        }
        for b in &self.bodies {
            feed(b.kind as u64 | (b.age as u64) << 8 | (b.rest as u64) << 40);
            feed(b.id as u64 | (b.wood as u64) << 32 | (b.item as u64) << 48);
            for v in [b.x, b.y, b.z, b.vx, b.vy, b.vz, b.angle, b.spin] {
                feed(v as u64);
            }
        }
        h
    }
}

/// An item's name as the rules file spells it (snake case).
fn serde_json_like(k: ItemKind) -> String {
    let name = format!("{k:?}");
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_uppercase() && i > 0 {
            out.push('_');
        }
        out.extend(c.to_lowercase());
    }
    out
}

/// Hidden deposits: one at most in each 24-tile cell, placed and filled from the seed alone (no map change, nothing
/// saved). Kind by chance: iron (some of it bauxite), copper, tin, coal, or rock oil; richness 1..=3.
pub fn deposit_in_cell(seed: u64, cx: i32, cy: i32) -> Option<(i32, i32, ItemKind, u8)> {
    let h = crate::rng::hash2(seed ^ 0xDE905, cx, cy);
    if h % 100 >= 35 {
        return None;
    }
    let tx = cx * 24 + ((h >> 8) % 20) as i32 + 2;
    let ty = cy * 24 + ((h >> 16) % 20) as i32 + 2;
    let mut kind = [ItemKind::IronOre, ItemKind::CopperOre, ItemKind::TinOre, ItemKind::Coal, ItemKind::Coal, ItemKind::Oil][((h >> 24) % 6) as usize];
    // a third of the iron beds are red bauxite, aluminium's ore (the rest of the map is as it was)
    if kind == ItemKind::IronOre && (h >> 36).is_multiple_of(3) {
        kind = ItemKind::Bauxite;
    }
    Some((tx, ty, kind, 1 + ((h >> 28) % 3) as u8))
}

/// Deposits whose centre is within `r` tiles of (tx, ty).
pub fn deposits_near(seed: u64, tx: i32, ty: i32, r: i32) -> Vec<(i32, i32, ItemKind, u8)> {
    let mut out = Vec::new();
    for cy in (ty - r).div_euclid(24)..=(ty + r).div_euclid(24) {
        for cx in (tx - r).div_euclid(24)..=(tx + r).div_euclid(24) {
            if let Some(d) = deposit_in_cell(seed, cx, cy)
                && (d.0 - tx).pow(2) + (d.1 - ty).pow(2) <= r * r {
                    out.push(d);
                }
        }
    }
    out
}

/// sin of an angle in milliradians, as permille (integer, deterministic; a parabola fit, good to about 6 permille).
fn isin_mrad(a: i64) -> i64 {
    let a = a.rem_euclid(6283);
    let (a, sign) = if a > 3141 { (a - 3141, -1) } else { (a, 1) };
    // 4x(pi-x)/pi^2 scaled
    sign * 4 * a * (3141 - a) / (3141 * 3141 / 1000)
}

/// The nearest water tile within `r` tiles of (x, y) mm, if any.
pub fn nearest_water_tile(w: &World, x: i64, y: i64, r: i32) -> Option<(i32, i32)> {
    let (tx, ty) = (x.div_euclid(TILE_MM) as i32, y.div_euclid(TILE_MM) as i32);
    for k in 0..=r {
        for dy in -k..=k {
            for dx in -k..=k {
                if dx.abs().max(dy.abs()) == k && w.map.terrain(tx + dx, ty + dy) == Some(Terrain::Water) {
                    return Some((tx + dx, ty + dy));
                }
            }
        }
    }
    None
}
