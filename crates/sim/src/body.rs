//! What hurts a body and which parts of it are damaged. Design: `docs/design/body-and-traits.md`.

use crate::agents::AgentKind;
use crate::traits::Traits;
use crate::world::{Agent, BREAK_TICKS};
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

impl BodyState {
    /// Every broken part is sound again.
    pub fn mend(&mut self) {
        for side in self.parts.iter_mut().flatten() {
            if *side == PartState::Broken {
                *side = PartState::Sound;
            }
        }
    }
}

impl Agent {
    /// The only place health goes down; remembers why. Harm to someone already dead keeps the first cause.
    pub fn hurt(&mut self, amount: i32, cause: Cause) {
        if amount <= 0 {
            return;
        }
        if self.health > 0 {
            self.body.last_cause = Some(cause);
        }
        self.health -= amount;
    }

    /// Break a bone. Only people break arms; a worker's break is always a leg.
    pub fn fracture(&mut self, part: BodyPart, side: usize) {
        let part = if self.kind == AgentKind::Human { part } else { BodyPart::Leg };
        self.body.mend();
        self.body.parts[part as usize][side & 1] = PartState::Broken;
        self.broken = BREAK_TICKS;
        if part == BodyPart::Leg {
            self.sprint = false;
        }
    }

    pub fn arm_broken(&self) -> bool {
        self.broken > 0 && self.body.parts[BodyPart::Arm as usize].contains(&PartState::Broken)
    }

    /// A break with no part recorded (a save from before format 34) is a leg.
    pub fn leg_broken(&self) -> bool {
        self.broken > 0 && !self.arm_broken()
    }
}
