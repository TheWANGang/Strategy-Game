//! Sound requests and the backend that plays them.
//!
//! `bevy_ecs` 0.20 calls its buffered events *messages*, so [`AudioRequest`]
//! derives `Message` and flows through `MessageWriter`/`MessageReader`. It is
//! still the same idea: a queued event that one system writes and another drains.

use std::fmt;

use bevy_ecs::prelude::{Message, MessageReader, MessageWriter, Res, ResMut, Resource};

use crate::art::{ArtManifest, EventKind};
use crate::demo::Session;

/// A semantic sound id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SoundId {
    /// A region took a parcel.
    Grow,
    /// A region gave a parcel up.
    Shrink,
    /// No sound was mapped for the event.
    Placeholder,
}

/// A request to play a sound, as a buffered `bevy_ecs` message.
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct AudioRequest {
    /// What to play.
    pub sound: SoundId,
    /// How loud, from 0 to 255.
    pub magnitude: u8,
}

/// Where audio requests are played. The app chooses an implementation.
pub trait AudioBackend: Send + Sync {
    /// Plays, or queues, one request.
    fn play(&mut self, request: AudioRequest);
}

/// An [`AudioBackend`] that only logs what it would play.
#[derive(Clone, Copy, Debug, Default)]
pub struct LogAudioBackend;

impl AudioBackend for LogAudioBackend {
    fn play(&mut self, request: AudioRequest) {
        log::info!(
            "audio: {:?} at magnitude {}",
            request.sound,
            request.magnitude
        );
    }
}

/// The audio backend, as an ECS resource.
#[derive(Resource)]
pub struct Audio {
    backend: Box<dyn AudioBackend>,
}

impl Audio {
    /// An audio resource that sends requests to `backend`.
    #[must_use]
    pub fn new(backend: Box<dyn AudioBackend>) -> Self {
        Self { backend }
    }

    /// Plays one request on the backend.
    pub fn play(&mut self, request: AudioRequest) {
        self.backend.play(request);
    }
}

impl Default for Audio {
    fn default() -> Self {
        Self::new(Box::new(LogAudioBackend))
    }
}

impl fmt::Debug for Audio {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Audio").finish_non_exhaustive()
    }
}

/// Which report's events have already been turned into audio requests.
#[derive(Resource, Debug, Default)]
pub struct RoutedReports {
    last: Option<u32>,
}

/// Turns a seat's newly arrived sim events into [`AudioRequest`]s.
///
/// Each report is routed once, when it first appears on the seat. Events are the
/// only source: this never invents a sound for something the rules did not say
/// happened.
// `Res` parameters are bevy system parameters: they must be taken by value.
#[allow(clippy::needless_pass_by_value)]
pub fn route_events_to_audio(
    session: Res<Session>,
    manifest: Res<ArtManifest>,
    mut routed: ResMut<RoutedReports>,
    mut requests: MessageWriter<AudioRequest>,
) {
    let Some(seat) = session.table.seat(session.human) else {
        return;
    };
    let Some(report) = seat.report() else {
        return;
    };
    if routed.last == Some(report.turn) {
        return;
    }
    routed.last = Some(report.turn);
    for event in &report.events {
        let kind = EventKind::of(event);
        let art = manifest.event(kind);
        requests.write(AudioRequest {
            sound: art.sound,
            magnitude: magnitude(kind),
        });
    }
}

/// How loud a kind of event is. A presentation choice: the event carries no
/// magnitude of its own yet.
fn magnitude(kind: EventKind) -> u8 {
    match kind {
        EventKind::RegionGrew => 2,
        EventKind::RegionShrank => 1,
    }
}

/// Plays every queued request on the backend.
pub fn play_audio(mut audio: ResMut<Audio>, mut requests: MessageReader<AudioRequest>) {
    for request in requests.read() {
        audio.play(*request);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use bevy_ecs::prelude::{IntoScheduleConfigs, Messages, Schedule, World};
    use sim::{Event, ParcelId, PlayerId, RegionId, TurnReport};

    use super::*;
    use crate::demo::Demo;

    #[derive(Clone, Debug, Default)]
    struct RecordingBackend {
        played: Arc<Mutex<Vec<AudioRequest>>>,
    }

    impl AudioBackend for RecordingBackend {
        fn play(&mut self, request: AudioRequest) {
            if let Ok(mut played) = self.played.lock() {
                played.push(request);
            }
        }
    }

    fn world() -> (World, Schedule, Arc<Mutex<Vec<AudioRequest>>>) {
        let demo = Demo::new().expect("demo world");
        let played = Arc::new(Mutex::new(Vec::new()));
        let backend = RecordingBackend {
            played: Arc::clone(&played),
        };
        let mut world = World::new();
        world.insert_resource(demo.session);
        world.insert_resource(demo.manifest);
        world.insert_resource(RoutedReports::default());
        world.insert_resource(Audio::new(Box::new(backend)));
        world.init_resource::<Messages<AudioRequest>>();
        let mut schedule = Schedule::default();
        schedule.add_systems((route_events_to_audio, play_audio).chain());
        (world, schedule, played)
    }

    fn report() -> TurnReport {
        TurnReport {
            turn: 0,
            events: vec![
                Event::RegionGrew {
                    region: RegionId(0),
                    from: ParcelId(18),
                    to: ParcelId(19),
                    player: PlayerId(0),
                },
                Event::RegionShrank {
                    region: RegionId(0),
                    parcel: ParcelId(18),
                    player: PlayerId(0),
                },
            ],
            rejected: Vec::new(),
        }
    }

    #[test]
    fn a_report_routes_to_one_request_per_event() {
        let (mut world, mut schedule, played) = world();
        world
            .resource_mut::<Session>()
            .table
            .seat_mut(PlayerId(0))
            .expect("seated")
            .apply_report(report());
        schedule.run(&mut world);

        let played = played.lock().expect("recording");
        assert_eq!(
            *played,
            vec![
                AudioRequest {
                    sound: SoundId::Grow,
                    magnitude: 2
                },
                AudioRequest {
                    sound: SoundId::Shrink,
                    magnitude: 1
                },
            ]
        );
    }

    #[test]
    fn a_report_is_routed_only_once() {
        let (mut world, mut schedule, played) = world();
        world
            .resource_mut::<Session>()
            .table
            .seat_mut(PlayerId(0))
            .expect("seated")
            .apply_report(report());
        schedule.run(&mut world);
        schedule.run(&mut world);
        assert_eq!(played.lock().expect("recording").len(), 2);
    }
}
