//! What hurts a body and which parts of it are damaged. Design: `docs/design/body-and-traits.md`.

use crate::agents::AgentKind;
use crate::command::AgentId;
use crate::map::NodeKind;
use crate::rng::hash2;
use crate::traits::{Trait, Traits};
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
    /// Gone for this life. Realistic only.
    Lost,
    /// A broken bone held by a splint: it knits with no risk.
    Splinted,
    /// Lost, with a wooden leg or hook hand fitted.
    Fitted,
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
        let t = &self.body.traits;
        let percent = match cause {
            Cause::Wolf if t.has(Trait::Alert) => 70,
            Cause::Wolf if t.has(Trait::ThinSkin) => 130,
            Cause::Fall if t.has(Trait::GoatFoot) => 70,
            Cause::Fall if t.has(Trait::Clumsy) => 130,
            _ => 100,
        };
        let amount = amount * percent / 100;
        if amount <= 0 {
            return;
        }
        if self.health > 0 {
            self.body.last_cause = Some(cause);
        }
        self.health -= amount;
    }

    /// How long an illness of `ticks` lasts in this body.
    pub fn sickness(&self, ticks: i32) -> i32 {
        if self.body.traits.has(Trait::IronStomach) {
            ticks * 60 / 100
        } else if self.body.traits.has(Trait::WeakStomach) {
            ticks * 140 / 100
        } else {
            ticks
        }
    }

    /// Warmth lost on this tick while cooling.
    pub(crate) fn chill(&self, tick: u64) -> i32 {
        let even = tick.is_multiple_of(2) as i32;
        if self.body.traits.has(Trait::ThickBlood) {
            even
        } else if self.body.traits.has(Trait::Chilly) {
            1 + even
        } else {
            1
        }
    }

    /// A snake's bite or a bad berry: a blow and an illness.
    pub(crate) fn suffer(&mut self, cause: Cause) {
        let (harm, sick) = match cause {
            Cause::Snake => (1_500, 3_600),
            _ => (800, 5_400),
        };
        self.hurt(harm, cause);
        self.sick = self.sick.max(self.sickness(sick));
    }

    /// A break that knit bare, or a festering limb whose fever ran out untreated: it may be lost.
    pub(crate) fn risk_loss(&mut self, _part: BodyPart, _side: usize, _seed: u64, _tick: u64) -> bool {
        todo!("phase 2a: awaits design approval")
    }

    /// Fit a wooden leg or hook hand to a lost limb; false if there is none to fit.
    pub fn fit(&mut self, _part: BodyPart) -> bool {
        todo!("phase 2a: awaits design approval")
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

/// What bites back while gathering, one time in a hundred: snakes in the grass of spring and summer, bad berries
/// all year.
pub fn gather_hazard(seed: u64, agent: AgentId, tick: u64, node: NodeKind, season: u8) -> Option<Cause> {
    let cause = match node {
        NodeKind::FiberPlant | NodeKind::HerbPatch if season < 2 => Cause::Snake,
        NodeKind::BerryBush => Cause::PoisonPlant,
        _ => return None,
    };
    hash2(seed ^ 0x5AA4E, agent.0 as i32, tick as i32).is_multiple_of(100).then_some(cause)
}
