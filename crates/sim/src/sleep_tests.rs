use crate::body::Cause;
use crate::buildings::{Building, BuildingKind};
use crate::command::{AgentId, Command, CommandKind};
use crate::map::ItemKind;
use crate::sleep::{Bed, WakeCause, AWAKE_MAX, FIRE_REST_FLOOR};
use crate::time::{minute_of_day, tick_of_minute, TICKS_PER_DAY};
use crate::wildlife::{Wild, WildSpecies};
use crate::world::*;

const ME: AgentId = AgentId(0);
const HOUR: u64 = TICKS_PER_DAY / 24;

/// One person at the start, on the evening of the third day, with this building two metres away.
fn evening(bed: Option<BuildingKind>) -> World {
    let mut w = World::new(3);
    w.wild.clear();
    let (x, y) = w.spawn_mm;
    w.spawn_agent(x, y);
    if let Some(kind) = bed {
        w.buildings.push(Building { fuel: if kind.burns() { FIRE_FUEL_MAX } else { 0 }, ..Building::new(kind, x + 2_000, y) });
    }
    w.tick = 2 * TICKS_PER_DAY + tick_of_minute(20 * 60);
    w
}

fn sleep(w: &mut World, id: AgentId, on: bool) {
    w.step(&[Command { agent: id, kind: CommandKind::Sleep { on } }]);
}

fn woke(w: &mut World) -> Option<WakeCause> {
    w.take_events().iter().find_map(|e| match e {
        Event::Woke(ME, why) => Some(*why),
        _ => None,
    })
}

#[test]
fn sleep_needs_the_night_and_a_shelter_or_a_fire() {
    let mut w = evening(None);
    assert_eq!(w.can_sleep(ME), Err(Reject::NoBed));
    sleep(&mut w, ME, true);
    assert!(!w.agents[0].is_asleep());
    assert!(w.take_events().contains(&Event::Rejected(ME, Reject::NoBed)));
    for (kind, bed) in [(BuildingKind::Shelter, Bed::Shelter), (BuildingKind::Campfire, Bed::Fire)] {
        let mut w = evening(Some(kind));
        assert_eq!(w.can_sleep(ME), Ok(bed));
        for (minute, ok) in [(19 * 60 + 59, false), (20 * 60, true), (0, true), (5 * 60 + 59, true), (6 * 60, false), (12 * 60, false)] {
            // a tick inside the minute, not on its edge
            w.tick = 2 * TICKS_PER_DAY + tick_of_minute(minute) + 1;
            assert_eq!(w.can_sleep(ME).is_ok(), ok, "{kind:?} at minute {minute}");
        }
        sleep(&mut w, ME, true);
        assert!(w.take_events().contains(&Event::Rejected(ME, Reject::NotNight)));
        w.tick = 2 * TICKS_PER_DAY + tick_of_minute(21 * 60);
        sleep(&mut w, ME, true);
        assert!(w.agents[0].is_asleep());
    }
    // a fire that has gone out is no bed
    let mut w = evening(Some(BuildingKind::Campfire));
    w.buildings[0].fuel = 0;
    assert_eq!(w.can_sleep(ME), Err(Reject::NoBed));
}

#[test]
fn the_morning_wakes_and_a_night_in_a_shelter_rests_fully() {
    let mut w = evening(Some(BuildingKind::Shelter));
    w.agents[0].sleep.awake = AWAKE_MAX;
    w.agents[0].health = 4_000;
    // the design's night: eight hours, 22:00 to 06:00
    w.tick = 2 * TICKS_PER_DAY + tick_of_minute(22 * 60);
    sleep(&mut w, ME, true);
    let mut why = None;
    for _ in 0..8 * HOUR + 10 {
        w.step(&[]);
        why = why.or(woke(&mut w));
        if why.is_some() {
            break;
        }
    }
    assert_eq!(why, Some(WakeCause::Morning));
    assert_eq!(minute_of_day(w.tick - 1), 6 * 60);
    // (the tick of waking already counts)
    assert_eq!(w.agents[0].sleep.awake, 1);
    let healed = w.agents[0].health - 4_000;
    assert!((3_500..5_500).contains(&healed), "part of the health comes back, got {healed}");
}

#[test]
fn a_night_by_the_fire_rests_half() {
    for (awake, after) in [(AWAKE_MAX, AWAKE_MAX / 2), (2 * FIRE_REST_FLOOR, FIRE_REST_FLOOR), (FIRE_REST_FLOOR / 2, FIRE_REST_FLOOR / 2)] {
        let mut w = evening(Some(BuildingKind::Campfire));
        w.agents[0].sleep.awake = awake;
        sleep(&mut w, ME, true);
        for _ in 1..8 * HOUR {
            w.step(&[]);
            w.agents[0].thirst = MAX_STAT;
        }
        assert!(w.agents[0].is_asleep());
        assert_eq!(w.agents[0].sleep.awake, after, "from {awake}");
    }
}

#[test]
fn the_button_a_command_and_harm_all_wake() {
    let mut w = evening(Some(BuildingKind::Shelter));
    sleep(&mut w, ME, true);
    // letting go of the sprint key is not getting up
    w.step(&[Command { agent: ME, kind: CommandKind::SetSprint { on: false } }]);
    assert!(w.agents[0].is_asleep());
    w.take_events();
    sleep(&mut w, ME, false);
    assert!(!w.agents[0].is_asleep());
    assert_eq!(woke(&mut w), None, "someone who gets up is not told they woke");

    sleep(&mut w, ME, true);
    let (x, y) = (w.agents[0].x, w.agents[0].y);
    w.step(&[Command { agent: ME, kind: CommandKind::Walk { x: x - 4_000, y } }]);
    assert!(!w.agents[0].is_asleep());

    let mut w = evening(Some(BuildingKind::Shelter));
    sleep(&mut w, ME, true);
    w.agents[0].hurt(50, Cause::Blow);
    w.step(&[]);
    assert!(!w.agents[0].is_asleep());
    assert_eq!(woke(&mut w), Some(WakeCause::Hurt));

    // bleeding harms every few ticks: no sleeping through it
    let mut w = evening(Some(BuildingKind::Shelter));
    w.agents[0].injury = 2_000;
    sleep(&mut w, ME, true);
    for _ in 0..12 {
        w.step(&[]);
    }
    assert!(!w.agents[0].is_asleep());
}

#[test]
fn a_fire_that_burns_out_wakes_the_sleeper() {
    let mut w = evening(Some(BuildingKind::Campfire));
    w.buildings[0].fuel = 300;
    sleep(&mut w, ME, true);
    for _ in 0..700 {
        w.step(&[]);
    }
    assert!(!w.agents[0].is_asleep());
    assert_eq!(woke(&mut w), Some(WakeCause::NoBed));
}

#[test]
fn staying_awake_tires_in_two_steps() {
    let mut w = evening(None);
    let a = &mut w.agents[0];
    let cap = a.health_cap(&w.settings);
    for (awake, work, cap_now) in [(0, 100, cap), (TICKS_PER_DAY as u32 - 1, 100, cap), (TICKS_PER_DAY as u32, 115, cap), (2 * TICKS_PER_DAY as u32, 115, cap), (2 * TICKS_PER_DAY as u32 + 1, 130, cap * 90 / 100)] {
        a.sleep.awake = awake;
        assert_eq!((a.work_percent(), a.health_cap(&w.settings)), (work, cap_now), "awake {awake}");
    }
    // breath comes back more slowly
    let regain = |awake: u32| {
        let mut w = evening(None);
        w.agents[0].sleep.awake = awake;
        w.agents[0].stamina = 1_000;
        for _ in 0..100 {
            w.step(&[]);
        }
        w.agents[0].stamina - 1_000
    };
    assert!(regain(TICKS_PER_DAY as u32) < regain(0));
    // time awake is counted, up to a limit
    let mut w = evening(None);
    w.agents[0].sleep.awake = AWAKE_MAX - 5;
    for _ in 0..10 {
        w.step(&[]);
    }
    assert_eq!(w.agents[0].sleep.awake, AWAKE_MAX);
}

#[test]
fn the_sandbox_knows_no_tiredness_but_can_sleep() {
    let mut w = evening(Some(BuildingKind::Shelter));
    w.settings.difficulty = Difficulty::Creative;
    w.agents[0].sleep.awake = AWAKE_MAX;
    sleep(&mut w, ME, true);
    assert_eq!(w.agents[0].sleep.awake, 0);
    assert!(w.agents[0].is_asleep());
}

#[test]
fn a_wolf_cannot_reach_someone_asleep_in_a_shelter() {
    let bitten = |asleep: bool| {
        let mut w = evening(Some(BuildingKind::Shelter));
        let (x, y) = (w.agents[0].x, w.agents[0].y);
        w.wild = vec![Wild::new(0, WildSpecies::Wolf, x - 1_000, y)];
        w.reindex_wild();
        if asleep {
            sleep(&mut w, ME, true);
        }
        for _ in 0..2_000 {
            w.step(&[]);
        }
        w.take_events().iter().any(|e| matches!(e, Event::Bitten(ME)))
    };
    assert!(bitten(false), "awake outside the same shelter, the wolf bites");
    assert!(!bitten(true));
}

#[test]
fn rain_wets_a_sleeper_by_the_fire_but_not_in_a_shelter() {
    let warmth = |kind: BuildingKind| {
        let mut w = evening(Some(kind));
        let days = w.settings.season_days as u64;
        // a rainy night, whichever comes first
        w.tick = (1..200u64)
            .map(|d| d * TICKS_PER_DAY + tick_of_minute(21 * 60))
            .find(|&t| crate::time::weather(w.seed, t, days) == crate::time::Weather::Rain)
            .expect("a rainy night");
        sleep(&mut w, ME, true);
        w.agents[0].warmth = MAX_STAT;
        for _ in 0..1_000 {
            w.step(&[]);
        }
        assert!(w.agents[0].is_asleep());
        w.agents[0].warmth
    };
    assert!(warmth(BuildingKind::Campfire) < MAX_STAT);
    // a shelter keeps to its own floor, rain or not
    assert!(warmth(BuildingKind::Shelter) >= SHELTER_WARMTH_FLOOR);
}

#[test]
fn the_night_runs_only_when_everyone_playing_sleeps() {
    let mut w = evening(Some(BuildingKind::Shelter));
    let (x, y) = w.spawn_mm;
    let other = w.spawn_agent(x, y + 500);
    let gone = w.spawn_agent(x, y - 500);
    assert!(!w.all_asleep([ME, other]));
    sleep(&mut w, ME, true);
    assert!(!w.all_asleep([ME, other]), "one is still up");
    sleep(&mut w, other, true);
    assert!(w.all_asleep([ME, other]), "a player who left ({gone:?}) does not hold the night");
    assert!(!w.all_asleep([ME, other, gone]));
    assert!(!w.all_asleep([]));
    // one still up: the sleeper rests all the same
    let before = 50_000;
    w.agents[0].sleep.awake = before;
    sleep(&mut w, other, false);
    w.step(&[]);
    assert!(w.agents[0].sleep.awake < before);
    assert!(w.agents[1].sleep.awake > 0);
}

#[test]
fn a_save_in_the_middle_of_the_night_goes_on_the_same() {
    let mut w = evening(Some(BuildingKind::Shelter));
    w.agents[0].sleep.awake = 100_000;
    w.agents[0].inventory.counts[ItemKind::Wood as usize] = 3;
    sleep(&mut w, ME, true);
    for _ in 0..50 {
        w.step(&[]);
    }
    let mut b = World::from_bytes(&w.to_bytes()).expect("load");
    assert_eq!(b.agents[0].sleep, w.agents[0].sleep);
    assert!(b.agents[0].is_asleep());
    for _ in 0..500 {
        w.step(&[]);
        b.step(&[]);
    }
    assert_eq!(w.hash(), b.hash());
    let before = w.hash();
    w.agents[0].sleep.awake += 1;
    assert_ne!(before, w.hash(), "tiredness is part of the state");
}

/// Written by the build that used format 36, after 200 ticks, with a lost eye.
#[test]
fn a_format_36_save_loads_rested_and_keeps_its_body() {
    let mut w = World::from_bytes(include_bytes!("../testdata/format_36.alz")).expect("format 36");
    let a = &w.agents[0];
    assert_eq!((a.health, a.body.last_cause), (MAX_STAT, Some(Cause::Wolf)));
    assert!(a.side_lost(crate::body::BodyPart::Eye).is_some());
    assert_eq!((a.sleep.awake, a.is_asleep()), (0, false));
    assert_eq!(w.tick, 200);
    w.step(&[]);
    // and it is written again in the new format
    let again = World::from_bytes(&w.to_bytes()).expect("format 37");
    assert_eq!(again.hash(), w.hash());
}
