//! What meshes do, in the [`Simulation`].

use std::time::Duration;

use super::simulation::Simulation;
use crate::Topology;
use crate::testing::{address, key, test};

const SECOND: Duration = Duration::from_secs(1);

fn mesh(seed: u64, ids: std::ops::Range<u8>, topology: Topology) -> Simulation {
    let mut mesh = Simulation::new(seed);
    for id in ids {
        mesh.add(id, topology);
    }
    mesh
}

fn assert_full(mesh: &Simulation) {
    let ids = mesh.ids();
    for id in &ids {
        assert_eq!(mesh.connections(*id).len(), ids.len() - 1, "peer {id}");
    }
    mesh.assert_tables_agree();
}

/// Two peers with the smaller address first, as that one decides.
fn by_address(a: u8, b: u8) -> (u8, u8) {
    if address(a) < address(b) {
        (a, b)
    } else {
        (b, a)
    }
}

// Topologies

#[test]
fn a_full_mesh_connects_everybody() {
    let mut mesh = mesh(1, 0..16, Topology::full());
    mesh.run(15 * SECOND);
    assert_full(&mesh);
    // Once it stands, nothing is sent.
    let before = mesh.messages;
    mesh.run(60 * SECOND);
    assert_eq!(mesh.messages, before);
    assert_eq!(mesh.ups, 16 * 15, "no connection was replaced");
}

#[test]
fn a_partial_mesh_stays_in_one_piece_and_within_its_limits() {
    for seed in 0..4 {
        let mut mesh = mesh(seed, 0..32, Topology::partial(3, 6));
        mesh.run(120 * SECOND);
        for id in mesh.ids() {
            let count = mesh.connections(id).len();
            assert!((3..=6).contains(&count), "{id} has {count}, seed {seed}");
        }
        assert!(mesh.is_in_one_piece(), "seed {seed}");
        mesh.assert_tables_agree();
        let ups = mesh.ups;
        mesh.run(120 * SECOND);
        assert_eq!(mesh.ups, ups, "it has settled, seed {seed}");
    }
}

#[test]
fn a_newcomer_finds_a_place_when_everybody_is_full() {
    let mut mesh = mesh(1, 0..7, Topology::partial(6, 6));
    mesh.run(20 * SECOND);
    assert_full(&mesh);
    mesh.add(7, Topology::partial(1, 6));
    mesh.run(60 * SECOND);
    assert!(mesh.is_in_one_piece());
    for id in mesh.ids() {
        assert!(mesh.connections(id).len() <= 6);
    }
}

#[test]
fn everybody_connects_to_the_leader_and_nobody_else() {
    let mut mesh = mesh(1, 0..12, Topology::leader(key(0).id()));
    mesh.run(15 * SECOND);
    for id in 1..12 {
        assert_eq!(mesh.connections(id), [0]);
    }
}

#[test]
fn a_leader_that_cannot_be_dialed_is_reached_through_another_peer() {
    let mut mesh = mesh(1, 0..6, Topology::leader(key(0).id()));
    mesh.block(0, 5);
    mesh.run(120 * SECOND);
    let relays = mesh.connections(5);
    assert_eq!(relays.len(), 1);
    let paths = mesh.view(5).paths(address(0));
    assert_eq!(paths, [[address(relays[0]), address(0)]]);

    // It keeps trying, and in the end is connected directly.
    mesh.unblock();
    mesh.run(120 * SECOND);
    assert!(mesh.connections(5).contains(&0));
}

#[test]
fn the_leader_can_change() {
    let mut mesh = mesh(1, 0..6, Topology::leader(key(0).id()));
    mesh.run(15 * SECOND);
    mesh.crash(0);
    for id in 1..6 {
        mesh.set_topology(id, Topology::leader(key(1).id()));
    }
    mesh.run(15 * SECOND);
    for id in 2..6 {
        assert_eq!(mesh.connections(id), [1]);
    }
}

#[test]
fn a_partial_mesh_can_have_a_leader() {
    let topology = Topology::partial(2, 5).with_leader(key(0).id());
    let mut mesh = mesh(1, 0..16, topology);
    mesh.run(60 * SECOND);
    for id in 1..16 {
        let connections = mesh.connections(id);
        assert!(connections.contains(&0));
        assert!(connections.len() >= 2);
    }
}

#[test]
fn lowering_the_maximum_closes_only_what_can_be_spared() {
    // With some of these, one peer is left with few connections while all others are full.
    for seed in [1, 46, 73, 142] {
        let mut mesh = mesh(seed, 0..8, Topology::full());
        mesh.run(15 * SECOND);
        for id in 0..8 {
            mesh.set_topology(id, Topology::partial(2, 4));
        }
        mesh.run(60 * SECOND);
        for id in 0..8 {
            let count = mesh.connections(id).len();
            assert!((2..=4).contains(&count), "{id} has {count}, seed {seed}");
        }
        assert!(mesh.is_in_one_piece());
    }
}

// Changes

#[test]
fn a_crash_is_noticed_by_everybody() {
    let mut mesh = mesh(1, 0..12, Topology::partial(3, 6));
    mesh.run(30 * SECOND);
    mesh.crash(4);
    mesh.run(8 * SECOND);
    for id in mesh.ids() {
        assert_eq!(mesh.view(id).hops(address(4)), None);
    }
    mesh.run(120 * SECOND);
    for id in mesh.ids() {
        assert!(!mesh.view(id).peers().any(|peer| peer == address(4)));
        assert!(mesh.connections(id).len() >= 3);
    }
    assert!(mesh.is_in_one_piece());
}

#[test]
fn a_mesh_survives_peers_that_come_and_go() {
    let topology = Topology::partial(3, 6);
    let mut mesh = mesh(3, 0..16, topology);
    for id in 0..12 {
        mesh.run(4 * SECOND);
        if id % 2 == 0 {
            mesh.crash(id);
        } else {
            mesh.leave(id);
        }
        mesh.add(100 + id, topology);
    }
    mesh.run(120 * SECOND);
    assert!(mesh.is_in_one_piece());
    mesh.assert_tables_agree();
}

#[test]
fn a_lost_connection_is_made_again() {
    let mut mesh = mesh(1, 0..4, Topology::full());
    mesh.run(20 * SECOND);
    mesh.cut(0, 1);
    mesh.run(SECOND / 20);
    assert!(
        !mesh
            .view(2)
            .connections(address(0))
            .any(|peer| peer == address(1))
    );
    mesh.run(10 * SECOND);
    assert_full(&mesh);
}

#[test]
fn a_connection_that_only_one_side_lost_is_replaced() {
    for (a, b) in [(0, 1), (1, 0)] {
        let mut mesh = mesh(1, 0..2, Topology::full());
        mesh.run(20 * SECOND);
        mesh.cut_silently(a, b);
        mesh.run(10 * SECOND);
        assert_full(&mesh);
        assert_eq!(mesh.ups, 4);
    }
}

#[test]
fn separate_parts_find_each_other() {
    // Each half has enough connections, so only `heal` brings them together.
    let topology = Topology::partial(3, 6);
    let mut mesh = Simulation::new(1);
    for id in 0..4 {
        mesh.add(id, topology);
    }
    for (a, b) in (0..4).flat_map(|a| (4..8).map(move |b| (a, b))) {
        mesh.block(a, b);
    }
    for id in 4..8 {
        mesh.add(id, topology);
    }
    mesh.run(60 * SECOND);
    assert!(!mesh.is_in_one_piece());
    mesh.unblock();
    mesh.run(120 * SECOND);
    assert!(mesh.is_in_one_piece());
    mesh.assert_tables_agree();
}

#[test]
fn connections_stay_while_the_server_is_away() {
    let mut mesh = mesh(1, 0..5, Topology::full());
    mesh.run(15 * SECOND);
    mesh.set_server(false);
    mesh.add(5, Topology::full());
    mesh.run(90 * SECOND);
    assert_eq!(mesh.connections(0), [1, 2, 3, 4]);
    assert!(mesh.connections(5).is_empty());
    mesh.set_server(true);
    mesh.run(30 * SECOND);
    assert_full(&mesh);
}

// Attempts

#[test]
fn two_peers_that_dial_each_other_keep_one_connection() {
    let mut both = 0;
    for seed in 0..50 {
        let mut mesh = mesh(seed, 0..2, Topology::full());
        mesh.run(10 * SECOND);
        assert_full(&mesh);
        assert_eq!(mesh.ups, 2, "seed {seed}");
        both += usize::from(mesh.dials.len() == 2);
    }
    assert!(both > 0, "they never dialed each other");
}

#[test]
fn one_direction_that_works_is_enough() {
    let (decides, follows) = by_address(0, 1);
    for (from, to) in [(decides, follows), (follows, decides)] {
        let mut mesh = mesh(1, 0..2, Topology::full());
        mesh.block_calls(from, to);
        // Less than one attempt takes to run out of time.
        mesh.run(10 * SECOND);
        assert_full(&mesh);
    }
}

#[test]
fn a_peer_that_cannot_be_reached_is_dialed_less_and_less() {
    let mut mesh = mesh(1, 0..2, Topology::full());
    mesh.block(0, 1);
    mesh.run(1200 * SECOND);
    let dials: Vec<Duration> = mesh
        .dials
        .iter()
        .filter(|dial| dial.1 == 0)
        .map(|d| d.0)
        .collect();
    let in_minutes = |from: u64, to: u64| {
        let minutes = from * 60..to * 60;
        dials
            .iter()
            .filter(|at| minutes.contains(&at.as_secs()))
            .count()
    };
    assert!(in_minutes(0, 2) > in_minutes(10, 12));
    assert!(
        (5..=16).contains(&in_minutes(10, 20)),
        "{}",
        in_minutes(10, 20)
    );
}

#[test]
fn a_peer_that_is_gone_is_not_dialed_any_more() {
    let mut mesh = mesh(1, 0..3, Topology::full());
    mesh.run(15 * SECOND);
    mesh.crash(2);
    mesh.run(120 * SECOND);
    let dials = mesh.dials.len();
    mesh.run(600 * SECOND);
    assert_eq!(mesh.dials.len(), dials);
}
