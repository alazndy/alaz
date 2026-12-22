//! Traits drawn at random on death, good or bad. Design: `docs/design/body-and-traits.md`.

use crate::command::AgentId;
use crate::rng::hash2;
use crate::time::TICKS_PER_DAY;
use crate::world::Difficulty;
use serde::{Deserialize, Serialize};

pub const MAX_TRAITS: usize = 3;
/// How long a trait lasts in Forgiving.
const FADE_TICKS: u32 = 12 * TICKS_PER_DAY as u32;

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

impl Trait {
    pub const ALL: [Trait; 8] = [
        Trait::Alert,
        Trait::ThinSkin,
        Trait::ThickBlood,
        Trait::Chilly,
        Trait::IronStomach,
        Trait::WeakStomach,
        Trait::GoatFoot,
        Trait::Clumsy,
    ];
}

impl Traits {
    pub fn has(&self, kind: Trait) -> bool {
        self.active.iter().any(|t| t.kind == kind)
    }

    /// Draw one trait for this death, the same on every peer; does nothing in Creative.
    pub fn on_death(&mut self, seed: u64, agent: AgentId, tick: u64, difficulty: Difficulty) -> Option<Trait> {
        if difficulty == Difficulty::Creative {
            return None;
        }
        let kind = Trait::ALL[hash2(seed ^ 0x7121, agent.0 as i32, tick as i32) as usize % Trait::ALL.len()];
        let fades_in = (difficulty == Difficulty::Forgiving).then_some(FADE_TICKS);
        let new = ActiveTrait { kind, fades_in };
        // the same trait or its opposite gives up its place
        if let Some(old) = self.active.iter_mut().find(|t| t.kind as u8 / 2 == kind as u8 / 2) {
            *old = new;
        } else {
            if self.active.len() >= MAX_TRAITS {
                let gone = hash2(seed ^ 0x60E, agent.0 as i32, tick as i32) as usize % self.active.len();
                self.active.remove(gone);
            }
            self.active.push(new);
        }
        Some(kind)
    }

    /// One tick of fading.
    pub fn fade(&mut self) {
        self.active.retain_mut(|t| match &mut t.fades_in {
            Some(left) => {
                *left = left.saturating_sub(1);
                *left > 0
            }
            None => true,
        });
    }
}
