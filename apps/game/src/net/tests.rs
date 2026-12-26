//! Two clients over a real signaling server and native WebRTC: they share one world, each
//! gets a starting region, and their actions stay in sync.

use std::time::{Duration, Instant};

use super::client::{Client, Ctx, Role, Sync, WorldSpec, world_checksum};
use super::driver::{self, NetEvent, NetHandle};
use crate::town::shared::{Deed, Wish};
use crate::world::{self, World};
use sim::GameState;

struct Player {
    net: NetHandle,
    client: Client,
    world: Option<World>,
    spec: Option<WorldSpec>,
    game: Option<GameState>,
}

impl Player {
    fn new(url: &str, spec: WorldSpec) -> Self {
        let w = world::generate(
            &spec.preset,
            spec.seed,
            spec.players,
            spec.size,
            &spec.shape,
        )
        .expect("world");
        let net = driver::start(url.to_string(), "test-room".into());
        let client = Client::new(net.me);
        let game = Some(crate::regions::dummy_game(&w).0);
        Self {
            net,
            client,
            world: Some(w),
            spec: Some(spec),
            game,
        }
    }

    /// What the app does each frame: feed mesh events to the client, send its outbox.
    fn pump(&mut self) {
        let mut ctx = Ctx {
            world: &mut self.world,
            spec: &mut self.spec,
            game: &mut self.game,
            world_changed: false,
            game_changed: false,
        };
        for e in self.net.drain() {
            match e {
                NetEvent::Joined(peers) => self.client.joined(&peers, &mut ctx),
                NetEvent::Up(p) => self.client.peer_up(p, &mut ctx),
                NetEvent::Down(p) => self.client.peer_down(p),
                NetEvent::Payload(from, bytes) => self.client.receive(from, &bytes, &mut ctx),
                NetEvent::Failed(why) => panic!("network failed: {why}"),
                NetEvent::Closed => {}
            }
        }
        for (to, bytes) in self.client.outbox.drain(..) {
            self.net.send(to, bytes);
        }
    }

    fn game(&self) -> &GameState {
        self.game.as_ref().expect("game")
    }

    /// Ask to grow this player's region into some neighbouring parcel.
    fn grow(&mut self) {
        let game = self.game();
        let region = self.client.my_region(game).expect("my region");
        let action = game
            .parcels_of(region)
            .flat_map(|p| game.parcels().neighbours(p).to_vec())
            .find_map(|n| game.grow_into(region, n))
            .expect("room to grow");
        let mut ctx = Ctx {
            world: &mut self.world,
            spec: &mut self.spec,
            game: &mut self.game,
            world_changed: false,
            game_changed: false,
        };
        self.client.act(action, &mut ctx).expect("act");
    }
}

fn pump_until(a: &mut Player, b: &mut Player, what: &str, done: impl Fn(&Player, &Player) -> bool) {
    let start = Instant::now();
    while !done(a, b) {
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "timed out waiting for: {what}"
        );
        a.pump();
        b.pump();
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn two_clients_share_a_world_and_stay_in_sync() {
    // A signaling server on a free local port, or the one in VIEWER_TEST_SIGNAL (for
    // example the Cloudflare Worker under `wrangler dev`).
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("runtime");
    let url = match std::env::var("VIEWER_TEST_SIGNAL") {
        Ok(url) => url,
        Err(_) => {
            let listener = rt
                .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
                .expect("bind");
            let url = format!("ws://{}", listener.local_addr().expect("addr"));
            rt.spawn(signaling::serve(
                listener,
                signaling::ServerConfig::default(),
            ));
            url
        }
    };

    let spec = |seed| WorldSpec {
        preset: "continents".into(),
        seed,
        size: 0,
        players: 4,
        shape: crate::world::Shape::default(),
    };
    let mut a = Player::new(&url, spec(7));
    std::thread::sleep(Duration::from_millis(300)); // A is first in the room, so A hosts
    let mut b = Player::new(&url, spec(99)); // B starts on another world

    pump_until(&mut a, &mut b, "B seated and in sync", |a, b| {
        matches!(b.client.role, Role::Guest { .. })
            && a.client.guests() == 1
            && matches!(b.client.sync, Sync::InSync { .. })
            && b.game().ownership_hash() == a.game().ownership_hash()
    });
    assert_eq!(a.client.role, Role::Host);
    assert_eq!(b.spec, a.spec, "B switched to the host's world");
    assert_eq!(
        world_checksum(b.world.as_ref().unwrap()),
        world_checksum(a.world.as_ref().unwrap())
    );
    assert_eq!(a.game().regions().count(), 2, "one region per player");
    let (ra, rb) = (
        a.client.my_region(a.game()).unwrap(),
        b.client.my_region(b.game()).unwrap(),
    );
    assert_ne!(ra, rb);

    // Both act; every copy ends the same.
    let count = |p: &Player, r| p.game().parcels_of(r).count();
    let (na, nb) = (count(&a, ra), count(&a, rb));
    a.grow();
    b.grow();
    a.grow();
    pump_until(&mut a, &mut b, "actions committed everywhere", |a, b| {
        [a, b]
            .iter()
            .all(|p| count(p, ra) == na + 2 && count(p, rb) == nb + 1)
            && matches!(b.client.sync, Sync::InSync { .. })
    });
    assert_eq!(a.game(), b.game(), "identical state");

    // A cannot change B's region: the sim refuses it.
    let parcel = a.game().parcels_of(rb).next().unwrap();
    let take = a.game().shrink_from(rb, parcel);
    if let Some(action) = take {
        let mut ctx = Ctx {
            world: &mut a.world,
            spec: &mut a.spec,
            game: &mut a.game,
            world_changed: false,
            game_changed: false,
        };
        assert!(a.client.act(action, &mut ctx).is_err());
    }

    // The village game goes over in several pieces, then what is done in it; wishes come back.
    let save = "a long game ".repeat(20_000);
    assert!(a.client.wants_game());
    a.client.give_game(&save, &Deed::Day { hash: 7 });
    b.client.want(Wish::Pause);
    pump_until(&mut a, &mut b, "the village game shared", |a, b| {
        !a.client.wishes.is_empty() && !b.client.deeds.is_empty()
    });
    assert_eq!(b.client.arrived.as_ref(), Some(&save));
    assert!(matches!(b.client.deeds[0], Deed::Day { hash: 7 }));
    assert!(matches!(a.client.wishes[0], (_, 1, Wish::Pause)));
    assert!(!a.client.wants_game());
    a.client.close_game();
    pump_until(&mut a, &mut b, "the game closed", |_, b| b.client.closed);
    a.net.leave();
    b.net.leave();
}
