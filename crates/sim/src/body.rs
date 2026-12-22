//! What hurts a body and which parts of it are damaged. Design: `docs/design/body-and-traits.md`.

use crate::traits::Traits;
use crate::world::Agent;
use serde::{Deserialize, Serialize};

/// Why health went down. Saved: add new causes at the end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cause {
    Hunger,
    Thirst,
    Cold,
    Wolf,
    Bleeding,
    Sickness,
    Fall,
    Drowning,
    Fire,
    Blow,
    Heat,
    Snake,
    PoisonPlant,
}

/// A paired body part: the value is the index into `BodyState::parts`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BodyPart {
    Arm,
    Leg,
    Eye,
    Ear,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PartState {
    #[default]
    Sound,
    Injured,
    Broken,
    /// Not produced before phase 2, and never in Forgiving.
    Lost,
}

/// Everything save format 34 adds for one agent.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BodyState {
    /// `[part][side]`, side 0 left and 1 right.
    pub parts: [[PartState; 2]; 4],
    pub last_cause: Option<Cause>,
    pub traits: Traits,
    /// Tick of the last respawn: a death teaches a trait only after a full day alive.
    pub born_tick: u64,
}

impl Agent {
    /// The only place health goes down; remembers why.
    pub fn hurt(&mut self, _amount: i32, _cause: Cause) {
        todo!("awaits design approval")
    }
}
