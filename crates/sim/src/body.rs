//! What hurts a body and which parts of it are damaged. Design: `docs/design/body-and-traits.md`.

use crate::agents::AgentKind;
use crate::command::AgentId;
use crate::map::{ItemKind, NodeKind};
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
    Collapse,
    Explosion,
    Shock,
    Chemical,
}

/// A paired body part: the value is the index into `BodyState::parts`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BodyPart {
    Arm,
    Leg,
    Eye,
    Ear,
}

impl BodyPart {
    pub const ALL: [BodyPart; 4] = [BodyPart::Arm, BodyPart::Leg, BodyPart::Eye, BodyPart::Ear];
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
            if matches!(*side, PartState::Broken | PartState::Splinted) {
                *side = PartState::Sound;
            }
        }
    }

    fn replace(&mut self, from: PartState, to: PartState) {
        for side in self.parts.iter_mut().flatten() {
            if *side == from {
                *side = to;
            }
        }
    }

    /// A splint holds every break.
    pub fn splint(&mut self) {
        self.replace(PartState::Broken, PartState::Splinted);
    }

    /// Medicine clears a fester.
    pub fn treat(&mut self) {
        self.replace(PartState::Injured, PartState::Sound);
    }

    /// Put one side of a part at stake until its fever is treated; a part already gone is safe.
    pub fn endanger(&mut self, part: BodyPart, side: usize) {
        let pair = &mut self.parts[part as usize];
        if !pair.iter().any(|s| matches!(s, PartState::Lost | PartState::Fitted)) && pair[side & 1] == PartState::Sound {
            pair[side & 1] = PartState::Injured;
        }
    }

    /// A wound turns bad: a sound part is at stake until it is treated.
    pub fn fester(&mut self, seed: u64, tick: u64) {
        let roll = hash2(seed ^ 0xFE57, 0, tick as i32);
        let side = &mut self.parts[(roll % 4) as usize][(roll >> 2 & 1) as usize];
        if *side == PartState::Sound {
            *side = PartState::Injured;
        }
    }

    /// A break that knit bare, or a festering limb whose fever ran out untreated: lost three times in ten,
    /// sound otherwise. Never a second arm or a second leg.
    pub fn risk_loss(&mut self, part: BodyPart, side: usize, seed: u64, tick: u64) -> bool {
        let pair = &mut self.parts[part as usize];
        let spared = pair.iter().any(|s| matches!(s, PartState::Lost | PartState::Fitted));
        let lost = !spared && hash2(seed ^ 0x105E, (part as i32) << 1 | side as i32, tick as i32) % 100 < 30;
        pair[side] = if lost { PartState::Lost } else { PartState::Sound };
        lost
    }

    /// Settle what has run its course this tick. `risky` is Realistic. Returns a limb lost just now.
    pub(crate) fn settle(&mut self, knit: bool, fever_over: bool, risky: bool, seed: u64, tick: u64) -> Option<BodyPart> {
        let mut gone = None;
        for part in BodyPart::ALL {
            for side in 0..2 {
                let state = self.parts[part as usize][side];
                let due = (knit && state == PartState::Broken) || (fever_over && state == PartState::Injured);
                if due && risky && self.risk_loss(part, side, seed, tick) {
                    gone = Some(part);
                } else if due {
                    self.parts[part as usize][side] = PartState::Sound;
                }
            }
        }
        if knit {
            self.mend();
        }
        gone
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
        self.sleep.startled = true;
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

    /// The state of a lost arm or leg (`Lost` or `Fitted`), if one is gone.
    pub fn limb(&self, part: BodyPart) -> Option<PartState> {
        self.body.parts[part as usize].into_iter().find(|s| matches!(s, PartState::Lost | PartState::Fitted))
    }

    /// Which side of a part is gone (0 left, 1 right) and whether an aid sits on it.
    pub fn side_lost(&self, part: BodyPart) -> Option<(usize, bool)> {
        let pair = self.body.parts[part as usize];
        pair.iter().position(|s| matches!(s, PartState::Lost | PartState::Fitted)).map(|i| (i, pair[i] == PartState::Fitted))
    }

    /// Spear throw range, percent: one eye judges distance badly.
    pub fn range_percent(&self) -> i64 {
        match self.limb(BodyPart::Eye) {
            Some(PartState::Fitted) => 90,
            Some(_) => 75,
            None => 100,
        }
    }

    /// Walking speed, percent.
    pub fn gait(&self) -> i64 {
        match self.limb(BodyPart::Leg) {
            _ if self.leg_broken() => 55,
            Some(PartState::Fitted) => 90,
            Some(_) if self.inventory.get(ItemKind::Crutch) > 0 => 70,
            Some(_) => 45,
            None => 100,
        }
    }

    /// Running and jumping need two legs, one of which may be wooden.
    pub fn can_run(&self) -> bool {
        !self.leg_broken() && self.limb(BodyPart::Leg) != Some(PartState::Lost)
    }

    /// Share of the normal load the arms can carry, percent.
    pub fn load_percent(&self) -> u16 {
        match self.limb(BodyPart::Arm) {
            _ if self.arm_broken() => 50,
            Some(PartState::Fitted) => 80,
            Some(_) => 50,
            None => 100,
        }
    }

    /// How long gathering takes, percent: a lost arm, and too little sleep.
    pub fn work_percent(&self) -> u32 {
        let arms = match self.limb(BodyPart::Arm) {
            Some(PartState::Fitted) => 110,
            Some(_) => 130,
            None => 100,
        };
        arms * self.sleep.work_percent() / 100
    }

    /// Fit a wooden leg or hook hand to a lost limb; false if there is none to fit.
    pub fn fit(&mut self, part: BodyPart) -> bool {
        let lost = self.body.parts[part as usize].iter_mut().find(|s| **s == PartState::Lost);
        lost.map(|s| *s = PartState::Fitted).is_some()
    }

    /// Break a bone. Only people break arms; a worker's break is always a leg.
    pub fn fracture(&mut self, part: BodyPart, side: usize) {
        let part = if self.kind == AgentKind::Human { part } else { BodyPart::Leg };
        self.body.mend();
        // a side that is gone cannot break: the other one does
        let gone = matches!(self.body.parts[part as usize][side & 1], PartState::Lost | PartState::Fitted);
        self.body.parts[part as usize][(side ^ usize::from(gone)) & 1] = PartState::Broken;
        self.broken = BREAK_TICKS;
        if part == BodyPart::Leg {
            self.sprint = false;
        }
    }

    pub fn arm_broken(&self) -> bool {
        let arm = self.body.parts[BodyPart::Arm as usize];
        self.broken > 0 && (arm.contains(&PartState::Broken) || arm.contains(&PartState::Splinted))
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

/// A rockfall deep in a cave is one time in ten a cave-in.
pub fn collapses(depth: u8, salt: u64) -> bool {
    depth >= 2 && (salt / 2).is_multiple_of(10)
}
