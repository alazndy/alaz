//! Traits drawn at random on death, good or bad. Design: `docs/design/body-and-traits.md`.

use crate::command::AgentId;
use crate::world::Difficulty;
use serde::{Deserialize, Serialize};

pub const MAX_TRAITS: usize = 3;

/// Saved: add new traits at the end. Good and bad alternate, so `n ^ 1` is the opposite of `n`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Trait {
    Alert,
    ThinSkin,
    ThickBlood,
    Chilly,
    IronStomach,
    WeakStomach,
    GoatFoot,
    Clumsy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveTrait {
    pub kind: Trait,
    /// Ticks until it is forgotten; `None` never fades (Realistic).
    pub fades_in: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Traits {
    /// At most `MAX_TRAITS`, never a trait together with its opposite.
    pub active: Vec<ActiveTrait>,
}

impl Traits {
    /// Draw one trait for this death, the same on every peer; does nothing in Creative.
    pub fn on_death(&mut self, _seed: u64, _agent: AgentId, _tick: u64, _difficulty: Difficulty) {
        todo!("awaits design approval")
    }

    /// One tick of fading.
    pub fn fade(&mut self) {
        todo!("awaits design approval")
    }
}
