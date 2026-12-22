//! Sleep: where and when a person can sleep, what a night gives back, and what staying awake costs.
//! The night is never skipped. When everyone playing sleeps, the clock's owner runs more ticks a second
//! (`NIGHT_SPEED`); the ticks themselves are the same, so every peer still computes the same night.

use crate::agents::AgentKind;
use crate::buildings::BuildingKind;
use crate::command::AgentId;
use crate::time::{minute_of_day, TICKS_PER_DAY};
use crate::world::{dist2, Agent, Difficulty, Event, Reject, Task, World, FIRE_WARM_RADIUS_MM, SHELTER_EXTRA_MM};
use serde::{Deserialize, Serialize};

/// How many times faster the night runs while everyone sleeps: 20:00 to 06:00 (36,000 ticks) in 25 seconds.
pub const NIGHT_SPEED: u32 = 24;
const DAY: u32 = TICKS_PER_DAY as u32;
/// Being awake longer than this tires no further.
pub const AWAKE_MAX: u32 = 3 * DAY;
/// Eight hours in a shelter clear even the longest wakefulness.
const REST_PER_TICK: u32 = AWAKE_MAX / (DAY / 3);
/// By a fire the rest is half as fast, and never better than half a day awake.
pub const FIRE_REST_FLOOR: u32 = DAY / 2;
/// In a shelter one more point of health comes back every this many ticks: about 29% in eight hours.
const SHELTER_HEAL_TICKS: u64 = 10;

/// What save format 37 adds for one agent.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SleepState {
    /// Ticks since the last full rest, at most `AWAKE_MAX`.
    pub awake: u32,
    pub(crate) asleep: bool,
    /// Hurt during this tick; always false between ticks.
    #[serde(skip)]
    pub(crate) startled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bed {
    Shelter,
    Fire,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WakeCause {
    Morning,
    Hurt,
    /// The fire went out, or the shelter is gone.
    NoBed,
}

impl SleepState {
    /// 0 rested, 1 after a day awake, 2 after more than two.
    pub fn tired(&self) -> u8 {
        u8::from(self.awake >= DAY) + u8::from(self.awake > 2 * DAY)
    }

    /// How long work takes, percent.
    pub fn work_percent(&self) -> u32 {
        [100, 115, 130][self.tired() as usize]
    }
}

/// 20:00 to 06:00.
pub fn is_night(tick: u64) -> bool {
    !(6 * 60..20 * 60).contains(&minute_of_day(tick))
}

impl Agent {
    pub fn is_asleep(&self) -> bool {
        self.sleep.asleep
    }
}

impl World {
    /// Where a person at this agent's place would lie, if anywhere. The shelter wins over a fire beside it.
    pub fn bed(&self, a: &Agent) -> Option<Bed> {
        if a.cave_view().is_some() {
            return None;
        }
        let reach = self.rules().building(BuildingKind::Shelter).radius_mm + SHELTER_EXTRA_MM;
        let roof = self.buildings.iter().any(|b| b.kind == BuildingKind::Shelter && dist2(b.x, b.y, a.x, a.y) <= reach * reach);
        if roof {
            Some(Bed::Shelter)
        } else {
            self.near_fire(a.x, a.y, FIRE_WARM_RADIUS_MM).then_some(Bed::Fire)
        }
    }

    /// Asleep under a roof: no wolf gets in.
    pub(crate) fn sleeps_sheltered(&self, a: &Agent) -> bool {
        a.is_asleep() && self.bed(a) == Some(Bed::Shelter)
    }

    /// Could this person lie down now, and where?
    pub fn can_sleep(&self, agent: AgentId) -> Result<Bed, Reject> {
        let a = self.agents.get(agent.0 as usize).filter(|a| a.kind == AgentKind::Human).ok_or(Reject::NoBed)?;
        if !is_night(self.tick) {
            return Err(Reject::NotNight);
        }
        self.bed(a).ok_or(Reject::NoBed)
    }

    pub(crate) fn do_sleep(&mut self, idx: usize, on: bool) {
        let id = self.agents[idx].id;
        if !on {
            self.agents[idx].sleep.asleep = false;
            return;
        }
        if matches!(self.agents[idx].task, Task::Craft { .. }) || self.airborne(id).is_some() {
            return;
        }
        if let Err(why) = self.can_sleep(id) {
            self.events.push(Event::Rejected(id, why));
            return;
        }
        let a = &mut self.agents[idx];
        a.task = Task::Idle;
        a.sprint = false;
        a.seated = None;
        a.sleep.asleep = true;
    }

    /// Do all of these players sleep? Then the owner of the clock may run the night fast. The caller names who is
    /// playing: the body of someone who left stays in the world and must not hold the night.
    pub fn all_asleep(&self, players: impl IntoIterator<Item = AgentId>) -> bool {
        let mut any = false;
        for id in players {
            if !self.agents.get(id.0 as usize).is_some_and(Agent::is_asleep) {
                return false;
            }
            any = true;
        }
        any
    }

    /// Rest whoever sleeps, tire whoever does not, and wake those whose sleep is over.
    pub(crate) fn run_sleep(&mut self) {
        let tick = self.tick;
        let night = is_night(tick);
        for i in 0..self.agents.len() {
            let a = &self.agents[i];
            if a.kind != AgentKind::Human {
                continue;
            }
            let bed = if a.is_asleep() { self.bed(a) } else { None };
            let settings = self.settings;
            let a = &mut self.agents[i];
            let startled = std::mem::take(&mut a.sleep.startled);
            if a.sleep.asleep {
                let over = if startled {
                    Some(WakeCause::Hurt)
                } else if !night {
                    Some(WakeCause::Morning)
                } else if bed.is_none() {
                    Some(WakeCause::NoBed)
                } else {
                    None
                };
                if let Some(why) = over {
                    a.sleep.asleep = false;
                    let id = a.id;
                    self.events.push(Event::Woke(id, why));
                }
            }
            let a = &mut self.agents[i];
            let s = &mut a.sleep;
            if settings.difficulty == Difficulty::Creative {
                s.awake = 0;
            } else if !s.asleep {
                s.awake = (s.awake + 1).min(AWAKE_MAX);
            } else if bed == Some(Bed::Shelter) {
                s.awake = s.awake.saturating_sub(REST_PER_TICK);
                if tick.is_multiple_of(SHELTER_HEAL_TICKS) && a.injury == 0 && a.sick == 0 && a.hunger > 0 && a.thirst > 0 {
                    a.health = (a.health + 1).min(a.health_cap(&settings)).max(a.health);
                }
            } else if s.awake > FIRE_REST_FLOOR {
                // half of an odd number: the odd ticks carry the rest
                let rest = (REST_PER_TICK + (tick % 2) as u32) / 2;
                s.awake = s.awake.saturating_sub(rest).max(FIRE_REST_FLOOR);
            }
        }
    }
}
