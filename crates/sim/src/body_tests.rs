use crate::body::{BodyPart, BodyState, Cause, PartState};
use crate::command::{Command, CommandKind};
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
    w.agents[0].health = 1;
    w.agents[0].hunger = 0;
    w.agents[0].thirst = 0;
    for _ in 0..20 {
        w.step(&[]);
    }
    assert!(w.take_events().iter().any(|e| matches!(e, Event::Died(_, Cause::Thirst))));
    assert_eq!(w.agents[0].body, BodyState::default());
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
