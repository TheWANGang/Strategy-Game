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
//! This is a harness for game state and networking, not the final protocol: there is no
//! host hand-over, no reconnect and no hidden information yet.
//!
//! The game itself (`town::together`) uses the same table in another way ([`Phase`]). Whoever opens
//! the room is the host of a lobby, where all see who is there, and says when they set out. From
//! then on each player's game talks to every other's in [`Word`]s, and the host only lets in those
//! who come later and gives them a seat. If the host leaves, that falls to the lowest seat there is.

use std::collections::{BTreeMap, BTreeSet};

use mesh::PeerId;
use serde::{Deserialize, Serialize};
use sim::{Action, Colour, GameState, ParcelId, PlayerId, RegionId};

use crate::regions;
use crate::town::together::Word;
use crate::world::{self, World};

/// The most text that goes in one message: with what is put round it, it has to fit in a frame
/// of the mesh.
const PIECE: usize = 30_000;

/// Bumped when messages change shape.
pub const VERSION: u32 = 5;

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

/// What the players in a room are doing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Phase {
    /// Trying out shared regions, with the world tools.
    #[default]
    Regions,
    /// Before they have set out.
    Lobby,
    Game,
}

/// A player as they say it themselves.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Who {
    /// Made up for the game, so that the others know it again.
    pub id: String,
    pub name: String,
    /// The seat they had, if they have been there before.
    pub seat: Option<u8>,
    pub ready: bool,
}

/// A player in the lobby.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seated {
    pub id: String,
    pub name: String,
    pub seat: u8,
    pub ready: bool,
}

/// What there is to see before they set out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lobby {
    /// The host first.
    pub players: Vec<Seated>,
    pub world: WorldSpec,
    pub unknown: bool,
}

/// What a player is told who may begin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Welcomed {
    pub seat: u8,
    /// Not always what they asked for, if somebody else is called that.
    pub name: String,
    pub unknown: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum Msg {
    /// To all who are in the room: who has come. The host answers.
    Me { version: u32, who: Who },
    /// Host to all, before they set out.
    Lobby { lobby: Lobby },
    /// Host to who has another version.
    Other { version: u32 },
    /// To all: who says it leaves. Without it the mesh takes half a minute to be sure.
    Bye,
    /// Host to a new guest: the world, the guest's seat, and how many commits follow.
    Welcome {
        version: u32,
        world: WorldSpec,
        checksum: u64,
        seat: u8,
        name: String,
        unknown: bool,
        commits: u64,
    },
    /// Guest to host: please apply this action for my seat.
    Propose { action: WireAction },
    /// Host to guests: the next entry in the log.
    Commit { commit: Commit },
    /// Host to a guest: your proposal was refused.
    Refused { reason: String },
    /// Part of a word from one village game to another (`town::together`), in order.
    Piece { text: String, last: bool },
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
    /// A village game is being played on this world, so that nobody can put another in its place.
    pub fixed: bool,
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
    /// Bytes to send, drained by the app into the mesh.
    pub outbox: Vec<(PeerId, Vec<u8>)>,
    /// Things worth telling the player.
    pub notes: Vec<String>,
    /// What the games of others have said, for the app.
    pub words: Vec<(PeerId, Word)>,
    /// What has come from each of a word that is not all there yet.
    pieces: BTreeMap<PeerId, String>,
    /// Why the player cannot play here, if so.
    pub refused: Option<String>,
    pub phase: Phase,
    /// The player, as the others are told.
    who: Option<Who>,
    /// Everybody who can be reached now.
    pub peers: BTreeSet<PeerId>,
    /// Who is in the lobby, on the host, and the world they set out in.
    table: BTreeMap<PeerId, Seated>,
    world: Option<(WorldSpec, bool)>,
    /// The lobby as last told of, and by whom if it is somebody else's.
    pub lobby: Option<Lobby>,
    lobby_of: Option<PeerId>,
    /// Whose seat is whose in the game: also of those who are away.
    taken: BTreeMap<String, (u8, String)>,
    /// The player may begin.
    pub welcomed: Option<Welcomed>,
}

const OTHER_VERSION: &str = "They have another version of the game. Open it anew, all of you";

/// As many can be in a room. The signaling server holds to the same number.
pub const SEATS: usize = mesh::protocol::MAX_PEERS;

/// The seat somebody wants if nobody else has it, or else the first free one.
fn free_seat(wants: Option<u8>, others: &[(u8, &str)]) -> u8 {
    let is_free = |seat: &u8| others.iter().all(|o| o.0 != *seat);
    wants.filter(is_free).or_else(|| (0..u8::MAX).find(is_free)).unwrap_or(u8::MAX)
}

/// What somebody is called when others may have the same name.
fn another_name(name: &str, others: &[(u8, &str)]) -> String {
    let is_free = |name: &String| others.iter().all(|o| !o.1.eq_ignore_ascii_case(name));
    let name = crate::town::players::tidy(name).unwrap_or_else(|| "Settler".into());
    let numbered = (2..).map(|n| format!("{name} {n}"));
    std::iter::once(name.clone()).chain(numbered).find(is_free).unwrap_or(name)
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
            outbox: Vec::new(),
            notes: Vec::new(),
            words: Vec::new(),
            pieces: BTreeMap::new(),
            refused: None,
            phase: Phase::Regions,
            who: None,
            peers: BTreeSet::new(),
            table: BTreeMap::new(),
            world: None,
            lobby: None,
            lobby_of: None,
            taken: BTreeMap::new(),
            welcomed: None,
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

    /// How the player is called, and whether they are ready. All are told if it has changed.
    pub fn i_am(&mut self, who: Who) {
        if self.who.as_ref() == Some(&who) {
            return;
        }
        self.who = Some(who);
        if self.role == Role::Waiting {
            for to in self.peers.clone() {
                self.tell_who(to);
            }
        }
    }

    /// What to tell everybody before leaving.
    pub fn goodbyes(&mut self) -> Vec<(PeerId, Vec<u8>)> {
        if self.phase != Phase::Regions {
            for to in self.peers.clone() {
                self.send(to, &Msg::Bye);
            }
        }
        std::mem::take(&mut self.outbox)
    }

    fn tell_who(&mut self, to: PeerId) {
        if let Some(who) = self.who.clone() {
            self.send(to, &Msg::Me { version: VERSION, who });
        }
    }

    /// On the host of a lobby: the world they are to set out in. Tells all when anything there
    /// has changed.
    pub fn keep_lobby(&mut self, world: WorldSpec, unknown: bool) {
        self.world = Some((world, unknown));
        let (Role::Host, Phase::Lobby, Some(me), Some((world, unknown))) = (self.role, self.phase, &self.who, self.world.clone()) else { return };
        let mut players = vec![Seated { id: me.id.clone(), name: me.name.clone(), seat: 0, ready: true }];
        let mut others: Vec<Seated> = self.table.values().cloned().collect();
        others.sort_by_key(|s| s.seat);
        players.append(&mut others);
        let lobby = Lobby { players, world, unknown };
        if self.lobby.as_ref() != Some(&lobby) {
            for to in self.table.keys().copied().collect::<Vec<_>>() {
                self.send(to, &Msg::Lobby { lobby: lobby.clone() });
            }
            self.lobby = Some(lobby);
        }
    }

    /// Whether the lobby is somebody else's.
    #[cfg(test)]
    pub fn is_guest_in_lobby(&self) -> bool {
        self.lobby_of.is_some()
    }

    /// On the host: the game has begun, and all who are in the lobby are let in.
    pub fn set_out(&mut self, unknown: bool, ctx: &Ctx<'_>) {
        (self.phase, self.lobby) = (Phase::Game, None);
        if let Some(me) = &self.who {
            self.taken.insert(me.id.clone(), (0, me.name.clone()));
        }
        for (to, s) in std::mem::take(&mut self.table) {
            self.taken.insert(s.id, (s.seat, s.name.clone()));
            self.let_in(to, s.seat, s.name, unknown, ctx);
        }
    }

    /// Whose seat is whose, as the player's own game knows it.
    pub fn seats_taken(&mut self, all: impl IntoIterator<Item = (String, (u8, String))>) {
        self.taken.extend(all);
    }

    /// Who lets others in while the game goes on: whoever there is with the lowest seat.
    pub fn lowest_lets_in(&mut self, my_seat: u8, others: impl IntoIterator<Item = (PeerId, u8)>) {
        if self.phase != Phase::Game || !matches!(self.role, Role::Host | Role::Guest { .. }) {
            return;
        }
        let first = others.into_iter().map(|(p, seat)| (seat, p)).min();
        self.role = match first {
            Some((seat, p)) if (seat, p) < (my_seat, self.me) => Role::Guest { host: p },
            _ => Role::Host,
        };
    }

    /// Somebody says who they are.
    fn meets(&mut self, from: PeerId, version: u32, mut who: Who, ctx: &Ctx<'_>) {
        if self.role != Role::Host || self.phase == Phase::Regions {
            return;
        }
        if version != VERSION {
            return self.send(from, &Msg::Other { version: VERSION });
        }
        if self.phase == Phase::Lobby {
            let mine = self.who.iter().map(|w| (0, w.name.as_str()));
            let others: Vec<(u8, &str)> = self.table.iter().filter(|(p, _)| **p != from).map(|(_, s)| (s.seat, s.name.as_str())).chain(mine).collect();
            let seat = self.table.get(&from).map(|s| s.seat).unwrap_or_else(|| free_seat(None, &others));
            let name = another_name(&who.name, &others);
            self.table.insert(from, Seated { id: who.id, name, seat, ready: who.ready });
            // Also who has just come in and changed nothing else is told.
            self.lobby = None;
            return;
        }
        let others: Vec<(u8, &str)> = self.taken.iter().filter(|(id, _)| **id != who.id).map(|(_, (seat, name))| (*seat, name.as_str())).collect();
        let had = self.taken.get(&who.id).map(|t| t.0).or(who.seat);
        let seat = free_seat(had, &others);
        who.name = another_name(&who.name, &others);
        self.taken.insert(who.id, (seat, who.name.clone()));
        let unknown = self.world.as_ref().is_some_and(|w| w.1);
        self.let_in(from, seat, who.name, unknown, ctx);
    }

    /// Whether who comes later knows as little of the land as the others.
    pub fn land_is_unknown(&mut self, unknown: bool, world: &WorldSpec) {
        self.world = Some((world.clone(), unknown));
    }

    fn let_in(&mut self, to: PeerId, seat: u8, name: String, unknown: bool, ctx: &Ctx<'_>) {
        let (Some(w), Some(world)) = (ctx.world.as_ref(), ctx.spec.clone()) else { return };
        let checksum = world_checksum(w);
        self.notes.push(format!("{name} joined"));
        self.send(to, &Msg::Welcome { version: VERSION, world, checksum, seat, name, unknown, commits: 0 });
    }

    /// Tells another player's game something.
    pub fn say(&mut self, to: PeerId, word: &Word) {
        let text = match serde_json::to_string(word) {
            Ok(text) => text,
            Err(e) => return self.notes.push(format!("could not encode a word: {e}")),
        };
        let mut left = text.as_str();
        loop {
            let (piece, rest) = left.split_at(left.floor_char_boundary(PIECE));
            self.send(to, &Msg::Piece { text: piece.into(), last: rest.is_empty() });
            if rest.is_empty() {
                return;
            }
            left = rest;
        }
    }

    fn hear(&mut self, from: PeerId, text: &str, last: bool) {
        // A lobby may still be on its way to where the others are.
        self.pieces.entry(from).or_default().push_str(text);
        if last {
            match serde_json::from_str(&self.pieces.remove(&from).unwrap_or_default()) {
                Ok(word) => self.words.push((from, word)),
                Err(e) => self.notes.push(format!("unreadable word: {e}")),
            }
        }
    }

    fn send(&mut self, to: PeerId, msg: &Msg) {
        match serde_json::to_vec(msg) {
            Ok(bytes) => self.outbox.push((to, bytes)),
            Err(e) => self.notes.push(format!("could not encode a message: {e}")),
        }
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
        if self.phase != Phase::Regions {
            return self.notes.push("Hosting: share the room name with the others".into());
        }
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
        self.peers.insert(peer);
        if self.phase != Phase::Regions {
            if self.role == Role::Waiting {
                self.tell_who(peer);
            }
            return;
        }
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
                world: spec,
                checksum,
                seat,
                name: seat_label(seat),
                unknown: false,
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
        self.peers.remove(&peer);
        self.pieces.remove(&peer);
        self.words.retain(|(from, _)| *from != peer);
        self.table.remove(&peer);
        if self.lobby_of == Some(peer) {
            (self.lobby, self.lobby_of) = (None, None);
        }
        if self.phase != Phase::Regions {
            // Somebody else may let the player in now.
            if self.role == Role::Waiting {
                for to in self.peers.clone() {
                    self.tell_who(to);
                }
            }
            return;
        }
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
                world: spec,
                checksum,
                seat,
                name,
                unknown,
                ..
            } => {
                self.welcome(from, version, spec, checksum, seat, ctx);
                if self.role == (Role::Guest { host: from }) && self.phase != Phase::Regions {
                    (self.lobby, self.lobby_of) = (None, None);
                    self.phase = Phase::Game;
                    self.welcomed = Some(Welcomed { seat, name, unknown });
                }
            }
            Msg::Me { version, who } => self.meets(from, version, who, ctx),
            Msg::Bye if self.phase != Phase::Regions => self.peer_down(from),
            Msg::Bye => {}
            Msg::Lobby { lobby } if self.role == Role::Waiting && lobby.players.len() <= SEATS => {
                (self.lobby, self.lobby_of) = (Some(lobby), Some(from));
            }
            Msg::Lobby { .. } => {}
            Msg::Other { .. } if self.role == Role::Waiting => self.refused = Some(OTHER_VERSION.into()),
            Msg::Other { .. } => {}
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
            Msg::Piece { text, last } => self.hear(from, &text, last),
            Msg::Refused { reason } => self.notes.push(format!("Host refused: {reason}")),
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
            self.refused = Some(OTHER_VERSION.into());
            return;
        }
        if ctx.spec.as_ref() != Some(&spec) || ctx.world.is_none() {
            if ctx.fixed {
                self.refused = Some("They play in another world there".into());
                return;
            }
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
        self.sync = Sync::Unknown;
        self.pieces.clear();
        self.words.clear();
        self.peers.clear();
        self.table.clear();
        (self.lobby, self.lobby_of, self.welcomed) = (None, None, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Several games in one room, with a network that loses nothing.
    struct Room {
        all: Vec<(Client, Option<World>, Option<WorldSpec>, Option<GameState>, bool)>,
    }

    fn peer(k: usize) -> PeerId {
        PeerId::from([k as u8 + 1; 32])
    }

    fn spec() -> WorldSpec {
        WorldSpec { preset: "continents".into(), seed: 7, size: 0, players: 4, shape: world::Shape::default() }
    }

    impl Room {
        fn with(&mut self, k: usize, f: impl FnOnce(&mut Client, &mut Ctx<'_>)) {
            let (client, world, spec, game, fixed) = &mut self.all[k];
            f(client, &mut Ctx { world, spec, game, fixed: *fixed, world_changed: false, game_changed: false });
        }

        /// Somebody comes in, who finds those there are.
        fn comes(&mut self, name: &str, phase: Phase, seat: Option<u8>) -> usize {
            let k = self.all.len();
            let mut client = Client::new(peer(k));
            client.phase = phase;
            client.i_am(Who { id: format!("id{k}"), name: name.into(), seat, ready: false });
            self.all.push((client, None, None, None, false));
            let there: Vec<PeerId> = (0..k).map(peer).collect();
            self.with(k, |c, ctx| c.joined(&there, ctx));
            for n in 0..k {
                self.with(n, |c, ctx| c.peer_up(peer(k), ctx));
                self.with(k, |c, ctx| c.peer_up(peer(n), ctx));
            }
            self.post();
            k
        }

        fn post(&mut self) {
            for _ in 0..6 {
                for from in 0..self.all.len() {
                    if self.all[from].0.role == Role::Host && self.all[from].0.phase == Phase::Lobby {
                        self.all[from].0.keep_lobby(spec(), true);
                    }
                    for (to, bytes) in std::mem::take(&mut self.all[from].0.outbox) {
                        let to = (0..self.all.len()).find(|n| peer(*n) == to).expect("there");
                        self.with(to, |c, ctx| c.receive(peer(from), &bytes, ctx));
                    }
                }
            }
        }

        fn names(&self, k: usize) -> Vec<(String, u8, bool)> {
            self.all[k].0.lobby.iter().flat_map(|l| l.players.iter().map(|p| (p.name.clone(), p.seat, p.ready))).collect()
        }
    }

    #[test]
    fn many_meet_in_a_lobby_and_set_out_together() {
        let mut room = Room { all: Vec::new() };
        room.comes("Ben", Phase::Lobby, None);
        room.comes("Sam", Phase::Lobby, None);
        room.comes("sam", Phase::Lobby, None);
        let all = [("Ben", 0, true), ("Sam", 1, false), ("sam 2", 2, false)].map(|(n, s, r)| (n.to_string(), s, r));
        for k in 0..3 {
            assert_eq!(room.names(k), all, "{k}");
        }
        assert!(room.all[1].0.is_guest_in_lobby() && !room.all[0].0.is_guest_in_lobby());
        room.all[2].0.i_am(Who { id: "id2".into(), name: "Iulia".into(), seat: None, ready: true });
        room.post();
        assert_eq!(room.names(1)[2], ("Iulia".to_string(), 2, true));
        // One leaves, and their seat is free for the next.
        for k in [0, 2] {
            room.all[k].0.peer_down(peer(1));
        }
        room.post();
        assert_eq!(room.names(2).len(), 2);

        let w = world::generate("continents", 7, 4, 0, &world::Shape::default()).expect("a world");
        (room.all[0].1, room.all[0].2, room.all[0].4) = (Some(w), Some(spec()), true);
        room.with(0, |c, ctx| c.set_out(true, ctx));
        room.post();
        assert_eq!(room.all[2].0.welcomed, Some(Welcomed { seat: 2, name: "Iulia".into(), unknown: true }));
        assert!(room.all[2].0.lobby.is_none() && room.all[2].2 == Some(spec()));
        assert_eq!(room.all[1].0.welcomed, None, "they had left");

        // Somebody comes later, and one who has been there before has the same seat as then.
        room.all[0].0.seats_taken([("id9".to_string(), (4, "Away".to_string()))]);
        let late = room.comes("Away", Phase::Lobby, Some(4));
        assert_eq!(room.all[late].0.welcomed.as_ref().map(|w| (w.seat, w.name.as_str())), Some((1, "Away 2")));
        room.all[0].0.seats_taken([("id4".to_string(), (5, "Stefan".to_string()))]);
        let back = room.comes("Stefan", Phase::Game, Some(5));
        assert_eq!(room.all[back].0.welcomed.as_ref().map(|w| (w.seat, w.name.as_str())), Some((5, "Stefan")));
    }

    #[test]
    fn who_leaves_says_so() {
        let mut room = Room { all: Vec::new() };
        room.comes("Ben", Phase::Lobby, None);
        room.comes("Sam", Phase::Lobby, None);
        room.all[1].0.outbox = room.all[1].0.goodbyes();
        room.post();
        assert!(!room.all[0].0.peers.contains(&peer(1)) && room.names(0).len() == 1);
    }

    #[test]
    fn the_lowest_seat_lets_others_in() {
        let mut c = Client::new(peer(3));
        c.phase = Phase::Game;
        c.role = Role::Guest { host: peer(0) };
        c.lowest_lets_in(2, [(peer(0), 0), (peer(5), 4)]);
        assert_eq!(c.role, Role::Guest { host: peer(0) });
        c.lowest_lets_in(2, [(peer(5), 4)]);
        assert_eq!(c.role, Role::Host);
        c.role = Role::Waiting;
        c.lowest_lets_in(2, []);
        assert_eq!(c.role, Role::Waiting, "who has not been let in lets nobody in");
    }

    #[test]
    fn who_has_another_version_is_told() {
        let mut room = Room { all: Vec::new() };
        room.comes("Ben", Phase::Lobby, None);
        room.comes("Sam", Phase::Lobby, None);
        let who = Who { id: "x".into(), name: "Old".into(), seat: None, ready: false };
        let old = serde_json::to_vec(&Msg::Me { version: 4, who }).expect("written");
        room.with(0, |c, ctx| c.receive(peer(1), &old, ctx));
        room.post();
        assert!(room.all[1].0.refused.is_some());
    }
}
