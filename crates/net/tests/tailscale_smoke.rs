//! Throwaway two-role relay check. Not committed.
use alaz_net::{apply_turn, relay_address, Client, Host, RelayStatus};
use alaz_sim::World;
use std::time::{Duration, Instant};

fn world() -> World {
    let mut w = World::new(5);
    let (sx, sy) = w.spawn_mm;
    w.spawn_agent(sx, sy);
    w
}

#[test]
#[ignore]
fn relay_role() {
    let role = std::env::var("ROLE").expect("ROLE=host or ROLE=join");
    println!("relay {}", relay_address());
    if role == "host" {
        let mut w = world();
        let mut host = Host::bind_online_only().unwrap();
        host.open_relay(&relay_address()).unwrap();
        let t0 = Instant::now();
        let mut shown = false;
        let secs: u64 = std::env::var("SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(120);
        while t0.elapsed() < Duration::from_secs(secs) {
            if !shown {
                match host.relay_status() {
                    RelayStatus::Open(c) => { println!("CODE {c}"); shown = true; }
                    RelayStatus::Failed(e) => panic!("relay failed: {e}"),
                    _ => {}
                }
            }
            host.poll(&w);
            let cmds = host.turn(&w, vec![]);
            w.step(&cmds);
            if w.tick % 100 == 0 { println!("tick {} players {} hash {:x}", w.tick, host.players(), w.hash()); }
            std::thread::sleep(Duration::from_millis(5));
        }
    } else {
        let code = std::env::var("CODE").expect("CODE=XXXX-XXXX");
        let t0 = Instant::now();
        let (mut client, mut cw) = Client::connect_code(&code, Duration::from_secs(20)).expect("join failed");
        println!("JOINED after {:?}", t0.elapsed());
        let end = Instant::now() + Duration::from_secs(8);
        while Instant::now() < end {
            client.poll();
            while let Some(t) = client.next_turn() { apply_turn(&mut cw, &t); }
            std::thread::sleep(Duration::from_millis(5));
        }
        println!("client tick {} hash {:x} connected {}", cw.tick, cw.hash(), client.is_connected());
    }
}
