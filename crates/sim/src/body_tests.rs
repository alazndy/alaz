use crate::body::{BodyPart, BodyState, Cause, PartState};
use crate::command::{AgentId, Command, CommandKind};
use crate::map::NodeKind;
use crate::time::TICKS_PER_DAY;
use crate::traits::{ActiveTrait, Trait, Traits, MAX_TRAITS};
use crate::world::*;
use crate::AgentKind;

fn person() -> World {
    let mut w = World::new(3);
    w.spawn_agent(w.spawn_mm.0, w.spawn_mm.1);
    w
}

#[test]
fn hurt_records_what_did_it_and_later_harm_does_not_rewrite_a_death() {
    let mut w = person();
    let a = &mut w.agents[0];
    a.hurt(0, Cause::Fire);
    assert_eq!(a.body.last_cause, None);
    a.hurt(100, Cause::Wolf);
    assert_eq!((a.health, a.body.last_cause), (MAX_STAT - 100, Some(Cause::Wolf)));
    a.hurt(MAX_STAT, Cause::Fall);
    a.hurt(1, Cause::Thirst);
    assert_eq!(a.body.last_cause, Some(Cause::Fall));
}

#[test]
fn death_says_why_and_the_new_body_starts_clean() {
    let mut w = person();
    w.tick = 100;
    w.agents[0].health = 1;
    w.agents[0].hunger = 0;
    w.agents[0].thirst = 0;
    for _ in 0..20 {
        w.step(&[]);
    }
    assert!(w.take_events().iter().any(|e| matches!(e, Event::Died(_, Cause::Thirst))));
    let born = w.agents[0].body.born_tick;
    assert!(born > 0);
    assert_eq!(w.agents[0].body, BodyState { born_tick: born, ..BodyState::default() });
}

#[test]
fn a_broken_arm_halves_the_load_and_a_broken_leg_does_not() {
    let mut w = person();
    let a = &mut w.agents[0];
    let whole = a.capacity();
    a.fracture(BodyPart::Leg, 0);
    assert!(a.leg_broken() && !a.arm_broken());
    assert_eq!(a.capacity(), whole);
    a.fracture(BodyPart::Arm, 1);
    assert!(a.arm_broken() && !a.leg_broken());
    assert_eq!(a.capacity(), whole / 2);
    assert_eq!(a.body.parts[BodyPart::Arm as usize], [PartState::Sound, PartState::Broken]);
}

#[test]
fn a_bone_that_has_knit_is_sound_again() {
    let mut w = person();
    w.agents[0].fracture(BodyPart::Arm, 0);
    w.agents[0].broken = 1;
    w.step(&[]);
    assert_eq!(w.agents[0].body.parts, BodyState::default().parts);
    assert!(!w.agents[0].arm_broken());
}

#[test]
fn a_broken_arm_still_lets_one_run_and_a_broken_leg_does_not() {
    for (part, runs) in [(BodyPart::Arm, true), (BodyPart::Leg, false)] {
        let mut w = person();
        w.agents[0].fracture(part, 0);
        let agent = w.agents[0].id;
        w.step(&[Command { agent, kind: CommandKind::SetSprint { on: true } }]);
        assert_eq!(w.agents[0].sprint, runs, "{part:?}");
    }
}

#[test]
fn workers_only_ever_break_a_leg() {
    let mut w = person();
    w.agents[0].kind = AgentKind::Ox;
    w.agents[0].fracture(BodyPart::Arm, 0);
    assert!(w.agents[0].leg_broken());
}

#[test]
fn a_save_keeps_the_body_and_a_format_33_save_still_loads() {
    let mut w = person();
    w.step(&[]);
    let old = crate::save::format_33_for_tests(&w);
    let loaded = World::from_bytes(&old).unwrap();
    assert_eq!(loaded.hash(), w.hash());
    assert_eq!(loaded.agents[0].body, BodyState::default());

    w.agents[0].fracture(BodyPart::Arm, 1);
    w.agents[0].hurt(10, Cause::Blow);
    let loaded = World::from_bytes(&w.to_bytes()).unwrap();
    assert_eq!(loaded.agents[0].body, w.agents[0].body);
    assert_eq!(loaded.hash(), w.hash());
}

fn with_trait(kind: Trait) -> World {
    let mut w = person();
    w.agents[0].body.traits.active.push(ActiveTrait { kind, fades_in: None });
    w
}

#[test]
fn a_death_draws_the_same_trait_everywhere_at_most_three_and_never_opposites() {
    let (mut a, mut b) = (Traits::default(), Traits::default());
    let mut seen = std::collections::BTreeSet::new();
    for tick in 0..400 {
        let got = a.on_death(7, AgentId(0), tick, Difficulty::Realistic).unwrap();
        assert_eq!(b.on_death(7, AgentId(0), tick, Difficulty::Realistic), Some(got));
        seen.insert(got as u8);
        assert!(a.active.len() <= MAX_TRAITS);
        assert!(a.has(got));
        for t in &a.active {
            assert_eq!(a.active.iter().filter(|o| o.kind as u8 / 2 == t.kind as u8 / 2).count(), 1, "{:?}", a.active);
            assert_eq!(t.fades_in, None);
        }
    }
    assert_eq!(seen.len(), 8, "every trait can be drawn");
}

#[test]
fn traits_fade_only_in_forgiving_and_creative_draws_none() {
    let mut t = Traits::default();
    assert_eq!(t.on_death(1, AgentId(0), 5, Difficulty::Creative), None);
    assert!(t.active.is_empty());
    t.on_death(1, AgentId(0), 5, Difficulty::Forgiving).unwrap();
    assert_eq!(t.active[0].fades_in, Some(12 * TICKS_PER_DAY as u32));
    t.active[0].fades_in = Some(2);
    t.fade();
    assert_eq!(t.active.len(), 1);
    t.fade();
    assert!(t.active.is_empty());
}

#[test]
fn only_a_life_of_a_day_or_more_teaches_something_and_traits_are_carried_over() {
    for (lived, gained) in [(TICKS_PER_DAY / 2, 0), (TICKS_PER_DAY * 2, 1)] {
        let mut w = person();
        w.tick = lived;
        w.agents[0].health = 1;
        w.agents[0].thirst = 0;
        for _ in 0..20 {
            w.step(&[]);
        }
        assert_eq!(w.agents[0].body.traits.active.len(), gained);
        let learned = w.take_events().iter().filter(|e| matches!(e, Event::TraitGained(..))).count();
        assert_eq!(learned, gained);
    }
    let mut w = with_trait(Trait::Clumsy);
    w.agents[0].health = 1;
    w.agents[0].thirst = 0;
    for _ in 0..20 {
        w.step(&[]);
    }
    assert!(w.agents[0].body.traits.has(Trait::Clumsy));
}

#[test]
fn traits_change_bites_falls_and_sickness() {
    for (kind, cause, left) in [
        (Trait::Alert, Cause::Wolf, 700),
        (Trait::ThinSkin, Cause::Wolf, 1_300),
        (Trait::GoatFoot, Cause::Fall, 700),
        (Trait::Clumsy, Cause::Fall, 1_300),
        (Trait::Alert, Cause::Fire, 1_000),
    ] {
        let mut w = with_trait(kind);
        w.agents[0].hurt(1_000, cause);
        assert_eq!(MAX_STAT - w.agents[0].health, left, "{kind:?} {cause:?}");
    }
    assert_eq!(person().agents[0].sickness(1_000), 1_000);
    assert_eq!(with_trait(Trait::IronStomach).agents[0].sickness(1_000), 600);
    assert_eq!(with_trait(Trait::WeakStomach).agents[0].sickness(1_000), 1_400);
}

#[test]
fn thick_blood_cools_slower_and_the_chilly_faster() {
    let loss = |mut w: World| {
        // 03:00 of the first day: the coldest hour
        w.tick = (0..TICKS_PER_DAY).step_by(600).min_by_key(|&t| crate::time::ambient_x10(t, 6)).unwrap();
        for _ in 0..100 {
            w.step(&[]);
        }
        MAX_STAT - w.agents[0].warmth
    };
    assert_eq!(loss(person()), 100);
    assert_eq!(loss(with_trait(Trait::ThickBlood)), 50);
    assert_eq!(loss(with_trait(Trait::Chilly)), 150);
}

#[test]
fn snakes_hide_in_warm_grass_and_bad_berries_grow_all_year() {
    use crate::body::gather_hazard;
    let count = |node, season| (0..20_000).filter_map(|t| gather_hazard(3, AgentId(0), t, node, season)).collect::<Vec<_>>();
    for (node, season, cause) in [(NodeKind::FiberPlant, 0, Cause::Snake), (NodeKind::HerbPatch, 1, Cause::Snake), (NodeKind::BerryBush, 3, Cause::PoisonPlant)] {
        let hits = count(node, season);
        assert!((100..300).contains(&hits.len()) && hits.iter().all(|&c| c == cause), "{node:?} {}", hits.len());
    }
    assert!(count(NodeKind::FiberPlant, 2).is_empty());
    assert!(count(NodeKind::StoneOutcrop, 1).is_empty());
}

#[test]
fn a_thirsty_walker_overheats_on_a_summer_afternoon() {
    for (thirst, hit) in [(1_000, true), (MAX_STAT, false)] {
        let mut w = person();
        let days = w.settings.season_days as u64;
        w.tick = (days * TICKS_PER_DAY..).step_by(600).find(|&t| crate::time::ambient_x10(t, days) >= 260).unwrap();
        w.agents[0].thirst = thirst;
        for _ in 0..50 {
            w.step(&[]);
        }
        assert_eq!(w.agents[0].body.last_cause == Some(Cause::Heat), hit);
    }
}
