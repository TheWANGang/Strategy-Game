//! The table: how this presentation shares one game between players.
//!
//! - The first player in the room hosts. A guest gets a `Welcome` with the world's
//!   generation settings and a checksum, regenerates the world locally (generation is
//!   deterministic) and checks the checksum. No terrain crosses the network.
//! - The host orders every change into one log of entries: a seat's region being added, or
//!   a player's action. Guests propose actions; the host checks them with `sim`, commits
//!   them, and sends the commit to every guest. Each client applies the log to its own
//!   `GameState`, so every copy goes through the same changes in the same order.
//! - Each commit carries the host's ownership hash after applying it, so a guest notices at
//!   once if its copy disagrees.
//!
//! The village game is shared the same way, beside the regions: a guest is given the host's game as
//! it is saved, and then every [`Deed`] in the order it was done; what guests want done goes to the
//! host as a [`Wish`]. `town::shared` has the rest. The host may begin a game before or after
//! others join, or begin another.
//!
//! There is no host hand-over, no reconnect and no hidden information yet.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use mesh::PeerId;
use serde::{Deserialize, Serialize};
use sim::{Action, Colour, GameState, ParcelId, PlayerId, RegionId};

use crate::regions;
use crate::town::shared::{Deed, Wish};
use crate::world::{self, World};

/// Bumped when messages change shape.
pub const VERSION: u32 = 3;
/// The build. Rules change from one to the next, and copies under different rules do not stay alike.
const BUILD: &str = env!("VIEWER_VERSION");

/// What goes over the mesh in one piece: a frame there holds 64 KiB, with signatures.
const PIECE: usize = 48 * 1024;
/// A message of pieces is no longer than this. Games are a few hundred KiB.
const MOST_BYTES: usize = 32 << 20;
/// What a piece begins with. Messages in one piece are JSON, and begin with a brace.
const MORE: u8 = 1;
const LAST: u8 = 2;

/// What a world is generated from. Sharing this is sharing the world.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldSpec {
    pub preset: String,
    pub seed: u64,
    pub size: usize,
    pub players: u32,
    #[serde(default)]
    pub shape: world::Shape,
}

/// An action as it travels between clients (`sim` has no serialisation of its own).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum WireAction {
    Grow { region: u32, from: u32, via: u16 },
    Shrink { region: u32, parcel: u32 },
}

impl From<Action> for WireAction {
    fn from(a: Action) -> Self {
        match a {
            Action::Grow { region, from, via } => Self::Grow {
                region: region.0,
                from: from.0,
                via,
            },
            Action::Shrink { region, parcel } => Self::Shrink {
                region: region.0,
                parcel: parcel.0,
            },
        }
    }
}

impl From<WireAction> for Action {
    fn from(a: WireAction) -> Self {
        match a {
            WireAction::Grow { region, from, via } => Self::Grow {
                region: RegionId(region),
                from: ParcelId(from),
                via,
            },
            WireAction::Shrink { region, parcel } => Self::Shrink {
                region: RegionId(region),
                parcel: ParcelId(parcel),
            },
        }
    }
}

/// One change to the game, in the order the host decided.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum Entry {
    /// A seat joins with a region starting at `parcel`.
    AddRegion { seat: u8, parcel: u32 },
    /// The player in `seat` acts.
    Act { seat: u8, action: WireAction },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Commit {
    pub seq: u64,
    pub entry: Entry,
    /// The host's `ownership_hash` after applying this entry.
    pub hash: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum Msg {
    /// Host to a new guest: the world, the guest's seat, and how many commits follow.
    Welcome {
        version: u32,
        #[serde(default)]
        build: String,
        world: WorldSpec,
        checksum: u64,
        seat: u8,
        commits: u64,
    },
    /// Guest to host: please apply this action for my seat.
    Propose { action: WireAction },
    /// Host to guests: the next entry in the log.
    Commit { commit: Commit },
    /// Host to a guest: your proposal was refused.
    Refused { reason: String },
    /// Host to a guest: the village game, as it is saved, and the number of the next deed in it.
    Game { save: String, next: u64 },
    /// Host to guests: the next thing done in it.
    Done { seq: u64, deed: Deed },
    /// Guest to host: please do this in it.
    Want { wish: Wish },
    /// Host to guests: that game is over, or no longer shared.
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Not in a room: the game is local.
    Offline,
    /// In a room, waiting to learn who hosts.
    Waiting,
    Host,
    Guest {
        host: PeerId,
    },
}

/// Whether this copy of the state agrees with the host's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(clippy::enum_variant_names)] // "in sync" reads better than the alternatives
pub enum Sync {
    Unknown,
    InSync { seq: u64 },
    Diverged { seq: u64 },
}

/// The world and game a client holds. The app owns them; the client changes them.
pub struct Ctx<'a> {
    pub world: &'a mut Option<World>,
    pub spec: &'a mut Option<WorldSpec>,
    pub game: &'a mut Option<GameState>,
    /// Set when the world was replaced (the app re-frames the camera and so on).
    pub world_changed: bool,
    /// Set when the game state changed (the app redraws borders).
    pub game_changed: bool,
}

pub struct Client {
    pub me: PeerId,
    pub role: Role,
    pub my_seat: Option<u8>,
    pub sync: Sync,
    /// Seats by peer, on the host.
    seats: BTreeMap<PeerId, u8>,
    log: Vec<Commit>,
    /// What has come of messages in several pieces.
    pieces: BTreeMap<PeerId, Vec<u8>>,
    /// On the host, the guests who have been given the village game.
    given: BTreeSet<PeerId>,
    /// The number of the next deed in the village game.
    next: u64,
    /// The host's game has come, for the app to open.
    pub arrived: Option<String>,
    /// What was done in it since, for the app to do.
    pub deeds: VecDeque<Deed>,
    /// On the host, what guests want done: by whom, in which seat.
    pub wishes: VecDeque<(PeerId, u8, Wish)>,
    /// The host's game is not shared any more.
    pub closed: bool,
    /// Why the host did not do what this player wanted.
    pub refused: Option<String>,
    /// Bytes to send, drained by the app into the mesh.
    pub outbox: Vec<(PeerId, Vec<u8>)>,
    /// Things worth telling the player.
    pub notes: Vec<String>,
}

const PALETTE: [[u8; 3]; 8] = [
    [214, 70, 52],
    [60, 110, 220],
    [235, 185, 40],
    [60, 170, 90],
    [160, 80, 200],
    [240, 130, 40],
    [40, 190, 200],
    [230, 90, 160],
];

fn seat_label(seat: u8) -> String {
    format!("Player {}", u32::from(seat) + 1)
}

/// A cheap, stable checksum of the generated world, to confirm both sides built the same one.
pub fn world_checksum(w: &World) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |b: u8| {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    };
    for &p in &w.terrain.parcel_id {
        p.to_le_bytes().into_iter().for_each(&mut eat);
    }
    w.terrain.flags.iter().copied().for_each(&mut eat);
    h
}

/// Apply one entry to a game.
pub fn apply_entry(game: &mut GameState, entry: &Entry) -> Result<(), sim::ActionError> {
    match entry {
        Entry::AddRegion { seat, parcel } => {
            let colour = Colour(PALETTE[usize::from(*seat) % PALETTE.len()]);
            game.add_region(
                seat_label(*seat),
                colour,
                ParcelId(*parcel),
                PlayerId(*seat),
            )
            .map(|_| ())
        }
        Entry::Act { seat, action } => game.apply(PlayerId(*seat), &Action::from(*action)),
    }
}

impl Client {
    pub fn new(me: PeerId) -> Self {
        Self {
            me,
            role: Role::Offline,
            my_seat: None,
            sync: Sync::Unknown,
            seats: BTreeMap::new(),
            log: Vec::new(),
            pieces: BTreeMap::new(),
            given: BTreeSet::new(),
            next: 0,
            arrived: None,
            deeds: VecDeque::new(),
            wishes: VecDeque::new(),
            closed: false,
            refused: None,
            outbox: Vec::new(),
            notes: Vec::new(),
        }
    }

    /// The region this client may change, if it has one.
    pub fn my_region(&self, game: &GameState) -> Option<RegionId> {
        let seat = PlayerId(self.my_seat.unwrap_or(0));
        game.regions()
            .find(|(_, r)| r.player == seat)
            .map(|(id, _)| id)
    }

    /// The player this client acts as.
    pub fn me_player(&self) -> PlayerId {
        PlayerId(self.my_seat.unwrap_or(0))
    }

    pub fn guests(&self) -> usize {
        self.seats.len()
    }

    fn send(&mut self, to: PeerId, msg: &Msg) {
        match serde_json::to_vec(msg) {
            Ok(bytes) if bytes.len() <= PIECE => self.outbox.push((to, bytes)),
            Ok(bytes) => {
                let pieces = bytes.chunks(PIECE);
                let last = pieces.len() - 1;
                for (n, piece) in pieces.enumerate() {
                    let kind = if n == last { LAST } else { MORE };
                    self.outbox.push((to, [&[kind], piece].concat()));
                }
            }
            Err(e) => self.notes.push(format!("could not encode a message: {e}")),
        }
    }

    /// Whether some guest has yet to be given the village game.
    pub fn wants_game(&self) -> bool {
        self.role == Role::Host && self.seats.keys().any(|p| !self.given.contains(p))
    }

    /// Host only: the village game as it is now, for those who do not have it, and how its clock
    /// goes.
    pub fn give_game(&mut self, save: &str, clock: &Deed) {
        let new: Vec<PeerId> = self.seats.keys().filter(|p| !self.given.contains(p)).copied().collect();
        for peer in new {
            self.send(peer, &Msg::Game { save: save.into(), next: self.next });
            self.given.insert(peer);
        }
        self.tell_all(clock.clone());
    }

    /// Host only: something was done in the village game.
    pub fn tell_all(&mut self, deed: Deed) {
        let msg = Msg::Done { seq: self.next, deed };
        self.next += 1;
        for peer in self.given.clone() {
            self.send(peer, &msg);
        }
    }

    /// Host only: another village game begins, or none is played any more.
    pub fn close_game(&mut self) {
        for peer in std::mem::take(&mut self.given) {
            self.send(peer, &Msg::Closed);
        }
        self.wishes.clear();
    }

    /// Guest only: asks the host for something.
    pub fn want(&mut self, wish: Wish) {
        if let Role::Guest { host } = self.role {
            self.send(host, &Msg::Want { wish });
        }
    }

    /// Host only: tells a guest why what they wanted was not done.
    pub fn refuse(&mut self, peer: PeerId, reason: String) {
        self.send(peer, &Msg::Refused { reason });
    }

    /// The mesh accepted us into the room. `peers` were there first.
    pub fn joined(&mut self, peers: &[PeerId], ctx: &mut Ctx<'_>) {
        if peers.is_empty() {
            self.become_host(ctx);
        } else {
            self.role = Role::Waiting;
            self.notes
                .push("Joined the room; waiting for the host's world".into());
        }
    }

    /// Start a fresh shared game on the current world, with this client in seat 0.
    fn become_host(&mut self, ctx: &mut Ctx<'_>) {
        self.role = Role::Host;
        self.my_seat = Some(0);
        self.seats.clear();
        self.log.clear();
        if let Some(w) = ctx.world.as_ref() {
            *ctx.game = Some(regions::base_game(w));
            ctx.game_changed = true;
        }
        self.seat_region(0, ctx);
        self.sync = Sync::InSync {
            seq: self.log.len() as u64,
        };
        self.notes
            .push("Hosting: share the room name with the other player".into());
    }

    /// Host only: give `seat` a starting region and commit it.
    fn seat_region(&mut self, seat: u8, ctx: &mut Ctx<'_>) {
        let (Some(w), Some(game)) = (ctx.world.as_ref(), ctx.game.as_mut()) else {
            return;
        };
        let starts = &w.manifest.starts;
        let candidates = (0..starts.len())
            .map(|k| (usize::from(seat) + k) % starts.len())
            .filter_map(|k| {
                w.terrain
                    .index(i64::from(starts[k].x), i64::from(starts[k].y))
            })
            .map(|i| w.terrain.parcel_id[i])
            .chain(0..w.manifest.parcels.len() as u32);
        let mut entries = Vec::new();
        for parcel in candidates {
            let entry = Entry::AddRegion { seat, parcel };
            if apply_entry(game, &entry).is_ok() {
                entries.push((entry, game.ownership_hash()));
                // Take the land around the start, as that seat's own actions.
                let region = game.regions().last().map(|(id, _)| id);
                if let Some(region) = region {
                    let around: Vec<Action> = game
                        .parcels()
                        .neighbours(ParcelId(parcel))
                        .iter()
                        .filter_map(|&n| game.grow_into(region, n))
                        .collect();
                    for a in around {
                        let entry = Entry::Act {
                            seat,
                            action: a.into(),
                        };
                        if apply_entry(game, &entry).is_ok() {
                            entries.push((entry, game.ownership_hash()));
                        }
                    }
                }
                break;
            }
        }
        for (entry, hash) in entries {
            self.commit_applied(entry, hash);
        }
        ctx.game_changed = true;
    }

    /// Host only: log an entry already applied, and send it to every guest.
    fn commit_applied(&mut self, entry: Entry, hash: u64) {
        let commit = Commit {
            seq: self.log.len() as u64,
            entry,
            hash,
        };
        log::info!("net: commit {} by host", commit.seq);
        self.log.push(commit.clone());
        let guests: Vec<PeerId> = self.seats.keys().copied().collect();
        for g in guests {
            self.send(
                g,
                &Msg::Commit {
                    commit: commit.clone(),
                },
            );
        }
        self.sync = Sync::InSync {
            seq: self.log.len() as u64,
        };
    }

    /// A peer is now reachable.
    pub fn peer_up(&mut self, peer: PeerId, ctx: &mut Ctx<'_>) {
        if self.role != Role::Host || self.seats.contains_key(&peer) {
            return;
        }
        let (Some(w), Some(spec)) = (ctx.world.as_ref(), ctx.spec.clone()) else {
            return;
        };
        let seat = u8::try_from(self.seats.len() + 1).unwrap_or(u8::MAX);
        let checksum = world_checksum(w);
        // The new seat's commits reach the guests already seated; the newcomer gets the
        // whole log after its welcome.
        self.seat_region(seat, ctx);
        self.seats.insert(peer, seat);
        self.send(
            peer,
            &Msg::Welcome {
                version: VERSION,
                build: BUILD.into(),
                world: spec,
                checksum,
                seat,
                commits: self.log.len() as u64,
            },
        );
        let log = self.log.clone();
        for commit in log {
            self.send(peer, &Msg::Commit { commit });
        }
        self.notes.push(format!("{} joined", seat_label(seat)));
    }

    pub fn peer_down(&mut self, peer: PeerId) {
        self.pieces.remove(&peer);
        self.given.remove(&peer);
        if let Some(seat) = self.seats.remove(&peer) {
            self.notes
                .push(format!("{} left (their region stays)", seat_label(seat)));
        }
        if self.role == (Role::Guest { host: peer }) {
            self.notes
                .push("Lost the host; the game is now local".into());
            self.role = Role::Offline;
        }
    }

    /// This player wants `action`. Offline and on the host it applies at once; a guest asks
    /// the host. Returns a reason if it was refused locally.
    pub fn act(&mut self, action: Action, ctx: &mut Ctx<'_>) -> Result<(), String> {
        let Some(game) = ctx.game.as_mut() else {
            return Err("no game".into());
        };
        match self.role {
            Role::Offline => {
                game.apply(self.me_player(), &action)
                    .map_err(|e| e.to_string())?;
                ctx.game_changed = true;
            }
            Role::Host => {
                let entry = Entry::Act {
                    seat: 0,
                    action: action.into(),
                };
                apply_entry(game, &entry).map_err(|e| e.to_string())?;
                let hash = game.ownership_hash();
                self.commit_applied(entry, hash);
                ctx.game_changed = true;
            }
            Role::Guest { host } => self.send(
                host,
                &Msg::Propose {
                    action: action.into(),
                },
            ),
            Role::Waiting => return Err("waiting for the host".into()),
        }
        Ok(())
    }

    /// Bytes from a peer.
    pub fn receive(&mut self, from: PeerId, bytes: &[u8], ctx: &mut Ctx<'_>) {
        let whole;
        let bytes = match bytes {
            [kind @ (MORE | LAST), piece @ ..] => {
                let so_far = self.pieces.entry(from).or_default();
                so_far.extend_from_slice(piece);
                if so_far.len() > MOST_BYTES {
                    self.pieces.remove(&from);
                    return self.notes.push("a message was too long".into());
                }
                if *kind == MORE {
                    return;
                }
                whole = self.pieces.remove(&from).unwrap_or_default();
                &whole
            }
            _ => bytes,
        };
        let msg: Msg = match serde_json::from_slice(bytes) {
            Ok(m) => m,
            Err(e) => {
                self.notes.push(format!("unreadable message: {e}"));
                return;
            }
        };
        match msg {
            Msg::Welcome {
                version,
                build,
                world: spec,
                checksum,
                seat,
                ..
            } => {
                if build != BUILD {
                    self.notes.push("The host plays another version of the game. Reload the page, both of you".into());
                    return;
                }
                self.welcome(from, version, spec, checksum, seat, ctx);
            }
            Msg::Propose { action } => {
                let (Role::Host, Some(&seat), Some(game)) =
                    (self.role, self.seats.get(&from), ctx.game.as_mut())
                else {
                    return;
                };
                let entry = Entry::Act { seat, action };
                match apply_entry(game, &entry) {
                    Ok(()) => {
                        let hash = game.ownership_hash();
                        self.commit_applied(entry, hash);
                        ctx.game_changed = true;
                    }
                    Err(e) => self.send(
                        from,
                        &Msg::Refused {
                            reason: e.to_string(),
                        },
                    ),
                }
            }
            Msg::Commit { commit } => self.on_commit(from, commit, ctx),
            Msg::Refused { reason } => {
                log::info!("net: the host refused: {reason}");
                self.refused = Some(reason);
            }
            Msg::Want { wish } => {
                if let (Role::Host, Some(&seat)) = (self.role, self.seats.get(&from)) {
                    self.wishes.push_back((from, seat, wish));
                }
            }
            Msg::Game { save, next } if self.role == (Role::Guest { host: from }) => {
                self.deeds.clear();
                (self.arrived, self.next, self.closed) = (Some(save), next, false);
            }
            Msg::Done { seq, deed } if self.role == (Role::Guest { host: from }) => {
                if seq != self.next {
                    self.notes.push(format!("Missed what was done: expected {}, got {seq}", self.next));
                    self.sync = Sync::Diverged { seq };
                }
                self.next = seq + 1;
                self.deeds.push_back(deed);
            }
            Msg::Closed if self.role == (Role::Guest { host: from }) => {
                self.closed = true;
            }
            Msg::Game { .. } | Msg::Done { .. } | Msg::Closed => {}
        }
    }

    fn welcome(
        &mut self,
        from: PeerId,
        version: u32,
        spec: WorldSpec,
        checksum: u64,
        seat: u8,
        ctx: &mut Ctx<'_>,
    ) {
        match self.role {
            Role::Waiting | Role::Offline => {}
            // Both of us thought we were first: the lower id keeps hosting.
            Role::Host if from < self.me && self.seats.is_empty() => {}
            _ => return,
        }
        if version != VERSION {
            self.notes.push(format!(
                "The host runs a different version ({version}, here {VERSION})"
            ));
            return;
        }
        if ctx.spec.as_ref() != Some(&spec) || ctx.world.is_none() {
            if spec.size >= world::ROOMS.len() {
                return;
            }
            match world::generate(
                &spec.preset,
                spec.seed,
                spec.players,
                spec.size,
                &spec.shape,
            ) {
                Ok(w) => {
                    *ctx.world = Some(w);
                    *ctx.spec = Some(spec.clone());
                    ctx.world_changed = true;
                }
                Err(e) => {
                    self.notes
                        .push(format!("Could not build the host's world: {e}"));
                    return;
                }
            }
        }
        let Some(w) = ctx.world.as_ref() else { return };
        if world_checksum(w) != checksum {
            self.notes
                .push("This world differs from the host's (checksum mismatch)".into());
            self.sync = Sync::Diverged { seq: 0 };
        }
        *ctx.game = Some(regions::base_game(w));
        ctx.game_changed = true;
        self.role = Role::Guest { host: from };
        self.my_seat = Some(seat);
        self.seats.clear();
        self.log.clear();
        self.notes.push(format!(
            "Joined as {} in {} · seed {}",
            seat_label(seat),
            spec.preset,
            spec.seed
        ));
    }

    fn on_commit(&mut self, from: PeerId, commit: Commit, ctx: &mut Ctx<'_>) {
        if self.role != (Role::Guest { host: from }) {
            return;
        }
        let Some(game) = ctx.game.as_mut() else {
            return;
        };
        if commit.seq != self.log.len() as u64 {
            self.notes.push(format!(
                "Missed commits: expected {}, got {}",
                self.log.len(),
                commit.seq
            ));
            self.sync = Sync::Diverged { seq: commit.seq };
            return;
        }
        let applied = apply_entry(game, &commit.entry);
        ctx.game_changed = true;
        let seq = commit.seq + 1;
        let ok = applied.is_ok() && game.ownership_hash() == commit.hash;
        log::info!(
            "net: commit {} applied, {}",
            commit.seq,
            if ok { "in sync" } else { "DIVERGED" }
        );
        self.log.push(commit);
        self.sync = match self.sync {
            Sync::Diverged { .. } => self.sync,
            _ if ok => Sync::InSync { seq },
            _ => Sync::Diverged { seq },
        };
    }

    /// Leave the room; the game carries on locally.
    pub fn go_offline(&mut self) {
        self.role = Role::Offline;
        self.seats.clear();
        self.given.clear();
        self.pieces.clear();
        self.wishes.clear();
        self.sync = Sync::Unknown;
    }
}
