//! The eframe application: egui over the ECS proxies.
//!
//! The ECS schedule owns input mapping, turn submission, view syncing and audio
//! routing. This module only reads proxy components and session summaries to
//! draw, and writes the player's raw intents back into resources. It never
//! reads game state.

use std::collections::BTreeMap;
use std::fmt;

use bevy_ecs::prelude::{IntoScheduleConfigs, Messages, World};
use bevy_ecs::schedule::Schedule;
use client::Phase;
use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use sim::{Action, Event, ParcelId, Parcels, PlayerId, RegionId};

use crate::art::{ArtManifest, EventKind, shade};
use crate::audio::{Audio, AudioRequest, RoutedReports, play_audio, route_events_to_audio};
use crate::demo::{Demo, Grid, Session, StaticWorld};
use crate::input::{
    ClickKind, Command, Notice, ParcelClick, Selection, UiIntents, describe, draft_grow,
    draft_shrink, end_turn, undo_clear,
};
use crate::proxy::{ParcelProxy, ParcelVisual, RegionProxy, RegionVisual, sync_from_view};

/// Parcel owners by parcel id, as the proxies currently show them.
type Owners = BTreeMap<ParcelId, Option<RegionId>>;
/// Region visuals by region id, as the proxies currently show them.
type RegionVisuals = BTreeMap<RegionId, RegionVisual>;

/// The eframe application.
pub struct DemoApp {
    world: World,
    schedule: Schedule,
    parcels: Parcels,
    grid: Grid,
}

impl fmt::Debug for DemoApp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DemoApp")
            .field("grid", &self.grid)
            .finish_non_exhaustive()
    }
}

impl DemoApp {
    /// Builds the app from a prepared demo.
    #[must_use]
    pub fn new(demo: Demo) -> Self {
        let Demo {
            parcels,
            grid,
            session,
            manifest,
        } = demo;
        let mut world = World::new();
        world.insert_resource(StaticWorld(parcels.clone()));
        world.insert_resource(session);
        world.insert_resource(manifest);
        world.insert_resource(Selection::default());
        world.insert_resource(UiIntents::default());
        world.insert_resource(Notice::default());
        world.insert_resource(Audio::default());
        world.insert_resource(RoutedReports::default());
        world.init_resource::<Messages<AudioRequest>>();
        let mut schedule = Schedule::default();
        schedule.add_systems(
            (
                draft_grow,
                draft_shrink,
                undo_clear,
                end_turn,
                sync_from_view,
                route_events_to_audio,
                play_audio,
            )
                .chain(),
        );
        Self {
            world,
            schedule,
            parcels,
            grid,
        }
    }

    /// Reads the proxy components into plain maps for drawing.
    fn extract_visuals(&mut self) -> (Owners, RegionVisuals) {
        let mut owners = Owners::new();
        {
            let mut query = self.world.query::<(&ParcelProxy, &ParcelVisual)>();
            for (proxy, visual) in query.iter(&self.world) {
                owners.insert(proxy.0, visual.owner);
            }
        }
        let mut regions = RegionVisuals::new();
        {
            let mut query = self.world.query::<(&RegionProxy, &RegionVisual)>();
            for (proxy, visual) in query.iter(&self.world) {
                regions.insert(proxy.0, visual.clone());
            }
        }
        (owners, regions)
    }

    /// Reads the session and seat summaries the HUD shows.
    fn hud(&self) -> Hud {
        let session = self.world.resource::<Session>();
        let selection = self.world.resource::<Selection>();
        let notice = self.world.resource::<Notice>();
        let manifest = self.world.resource::<ArtManifest>();
        let seat = session.table.seat(session.human).map(|seat| {
            let report = seat.report().map(|report| ReportHud {
                turn: report.turn,
                events: report
                    .events
                    .iter()
                    .map(|event| {
                        (
                            event_text(event),
                            manifest.event(EventKind::of(event)).flash,
                        )
                    })
                    .collect(),
                rejected: report
                    .rejected
                    .iter()
                    .map(|(player, error)| (*player, error.to_string()))
                    .collect(),
            });
            SeatHud {
                player: seat.player(),
                phase: seat.phase(),
                submitted: seat.sealed_orders().is_some(),
                draft: seat.draft_orders().to_vec(),
                regions: seat
                    .view()
                    .regions
                    .iter()
                    .map(|region| RegionHud {
                        id: region.id,
                        label: region.label.clone(),
                        player: region.player,
                        parcels: region.parcels.len(),
                    })
                    .collect(),
                report,
            }
        });
        Hud {
            turn: session.table.turn(),
            state_hash: session.table.state_hash(),
            selected: selection.region,
            notice: notice.0.clone(),
            seat,
        }
    }

    /// Draws the parcel grid and returns the hovered parcel and any click.
    fn draw_grid(
        &self,
        ui: &mut egui::Ui,
        owners: &Owners,
        regions: &RegionVisuals,
        selection: Option<RegionId>,
    ) -> (Option<ParcelId>, Option<ParcelClick>) {
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click());
        let cell = cell_size(rect, self.grid);
        let origin = board_origin(rect, cell, self.grid);
        let painter = ui.painter_at(rect);
        let manifest = self.world.resource::<ArtManifest>();
        let hover = response
            .hover_pos()
            .and_then(|pos| cell_at(pos, origin, cell, self.grid));

        for index in 0..self.parcels.len() {
            let Ok(raw) = u32::try_from(index) else {
                continue;
            };
            let parcel = ParcelId(raw);
            let Some((col, row)) = self.grid.cell(parcel) else {
                continue;
            };
            let min = origin + Vec2::new(cell * grid_f32(col), cell * grid_f32(row));
            let cell_rect = Rect::from_min_size(min + Vec2::splat(1.0), Vec2::splat(cell - 2.0));
            let owner = owners.get(&parcel).copied().flatten();
            let art = manifest.parcel(self.parcels.is_land(parcel), owner);
            painter.rect_filled(cell_rect, CornerRadius::ZERO, shade(art.fill, parcel));
            painter.rect_stroke(
                cell_rect,
                CornerRadius::ZERO,
                Stroke::new(1.0, art.outline),
                StrokeKind::Inside,
            );
            if owner == selection {
                let colour = selection
                    .and_then(|id| regions.get(&id))
                    .map_or(Color32::WHITE, |visual| visual.art.colour);
                painter.rect_stroke(
                    cell_rect.shrink(1.0),
                    CornerRadius::ZERO,
                    Stroke::new(2.0, colour),
                    StrokeKind::Inside,
                );
            }
            if hover == Some(parcel) {
                painter.rect_stroke(
                    cell_rect.shrink(1.0),
                    CornerRadius::ZERO,
                    Stroke::new(2.0, Color32::WHITE),
                    StrokeKind::Inside,
                );
            }
        }

        for (id, visual) in regions {
            let mut center = Vec2::ZERO;
            let mut count = 0.0_f32;
            for (parcel, owner) in owners {
                if *owner != Some(*id) {
                    continue;
                }
                let Some((col, row)) = self.grid.cell(*parcel) else {
                    continue;
                };
                center +=
                    Vec2::new(cell * grid_f32(col), cell * grid_f32(row)) + Vec2::splat(cell / 2.0);
                count += 1.0;
            }
            if count > 0.0 {
                painter.text(
                    origin + center / count,
                    Align2::CENTER_CENTER,
                    &visual.label,
                    FontId::proportional(f32::from(visual.art.label.size)),
                    visual.art.label.colour,
                );
            }
        }

        let click = hover.and_then(|parcel| {
            if response.clicked() {
                Some(ParcelClick {
                    parcel,
                    kind: ClickKind::Primary,
                })
            } else if response.secondary_clicked() {
                Some(ParcelClick {
                    parcel,
                    kind: ClickKind::Secondary,
                })
            } else {
                None
            }
        });
        (hover, click)
    }
}

impl eframe::App for DemoApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.world.resource_mut::<Messages<AudioRequest>>().update();
        self.schedule.run(&mut self.world);

        let (owners, regions) = self.extract_visuals();
        let hud = self.hud();
        let mut selection = hud.selected;
        let mut command = None;
        let mut hover = None;
        let mut click = None;

        egui::Panel::right("hud")
            .default_size(290.0)
            .min_size(260.0)
            .show(ui, |ui| {
                command = draw_hud(ui, &hud, &regions, &mut selection);
            });
        egui::CentralPanel::default().show(ui, |ui| {
            (hover, click) = self.draw_grid(ui, &owners, &regions, selection);
        });

        {
            let mut stored = self.world.resource_mut::<UiIntents>();
            if click.is_some() {
                stored.click = click;
            }
            if command.is_some() {
                stored.command = command;
            }
        }
        {
            let mut current = self.world.resource_mut::<Selection>();
            current.region = selection;
            current.hover = hover;
        }
    }
}

/// The HUD's snapshot of the session.
struct Hud {
    turn: u32,
    state_hash: u64,
    selected: Option<RegionId>,
    notice: String,
    seat: Option<SeatHud>,
}

/// The HUD's snapshot of the human seat.
struct SeatHud {
    player: PlayerId,
    phase: Phase,
    submitted: bool,
    draft: Vec<Action>,
    regions: Vec<RegionHud>,
    report: Option<ReportHud>,
}

/// One region in the HUD list.
struct RegionHud {
    id: RegionId,
    label: String,
    player: PlayerId,
    parcels: usize,
}

/// The HUD's snapshot of the last turn report.
struct ReportHud {
    turn: u32,
    events: Vec<(String, Color32)>,
    rejected: Vec<(PlayerId, String)>,
}

/// Draws the side panel, returning any command the player asked for.
fn draw_hud(
    ui: &mut egui::Ui,
    hud: &Hud,
    regions: &RegionVisuals,
    selection: &mut Option<RegionId>,
) -> Option<Command> {
    let mut command = None;
    ui.heading("Region demo");
    ui.label(format!(
        "Turn {}  ·  hash {:016x}",
        hud.turn, hud.state_hash
    ));
    if let Some(seat) = &hud.seat {
        ui.label(format!("Player {}  ·  {:?}", seat.player.0, seat.phase));
        if seat.submitted {
            ui.label("orders submitted");
        }
        ui.separator();
        draw_draft(ui, seat, &mut command);
        ui.separator();
        draw_regions(ui, seat, regions, selection);
        ui.separator();
        draw_report(ui, seat);
    }
    ui.separator();
    if !hud.notice.is_empty() {
        ui.label(&hud.notice);
    }
    ui.separator();
    ui.weak("Left click: select a region, or grow it into a bordering parcel.");
    ui.weak("Right click: give up an owned parcel.");
    ui.weak("Draft orders, then End Turn.");
    command
}

/// Draws the draft list and the Undo/Clear/End Turn buttons.
fn draw_draft(ui: &mut egui::Ui, seat: &SeatHud, command: &mut Option<Command>) {
    ui.heading("Draft");
    if seat.draft.is_empty() {
        ui.weak("(empty)");
    }
    for (index, action) in seat.draft.iter().enumerate() {
        ui.label(format!("{}. {}", index + 1, describe(action)));
    }
    ui.horizontal(|ui| {
        if ui.button("Undo").clicked() {
            *command = Some(Command::Undo);
        }
        if ui.button("Clear").clicked() {
            *command = Some(Command::Clear);
        }
        if ui.button("End Turn").clicked() {
            *command = Some(Command::EndTurn);
        }
    });
}

/// Draws the region list; only regions the seat controls can be selected.
fn draw_regions(
    ui: &mut egui::Ui,
    seat: &SeatHud,
    regions: &RegionVisuals,
    selection: &mut Option<RegionId>,
) {
    ui.heading("Regions");
    for region in &seat.regions {
        let colour = regions
            .get(&region.id)
            .map_or(Color32::LIGHT_GRAY, |visual| visual.art.colour);
        let mine = region.player == seat.player;
        let text = if mine {
            format!("{}  ·  {} parcels", region.label, region.parcels)
        } else {
            format!(
                "{}  ·  {} parcels  ·  player {}",
                region.label, region.parcels, region.player.0
            )
        };
        ui.horizontal(|ui| {
            ui.colored_label(colour, "■");
            let selected = *selection == Some(region.id);
            if ui
                .add_enabled(mine, egui::Button::selectable(selected, text))
                .clicked()
            {
                *selection = Some(region.id);
            }
        });
    }
}

/// Draws the last turn's events and refused sets.
fn draw_report(ui: &mut egui::Ui, seat: &SeatHud) {
    let Some(report) = &seat.report else {
        return;
    };
    ui.heading(format!("Report for turn {}", report.turn));
    if report.events.is_empty() {
        ui.weak("nothing happened");
    }
    for (text, flash) in &report.events {
        ui.colored_label(*flash, text);
    }
    for (player, error) in &report.rejected {
        ui.colored_label(
            Color32::LIGHT_RED,
            format!("player {} refused: {error}", player.0),
        );
    }
}

/// A sim event as one line of text.
fn event_text(event: &Event) -> String {
    match *event {
        Event::RegionGrew {
            region,
            from,
            to,
            player,
        } => format!(
            "player {}: region {} grew from {} to {}",
            player.0, region.0, from.0, to.0
        ),
        Event::RegionShrank {
            region,
            parcel,
            player,
        } => format!(
            "player {}: region {} gave up {}",
            player.0, region.0, parcel.0
        ),
    }
}

/// The side length of one parcel cell, in points.
fn cell_size(rect: Rect, grid: Grid) -> f32 {
    let columns = grid_f32(grid.width);
    let rows = grid_f32(grid.height);
    (rect.width() / columns).min(rect.height() / rows).max(1.0)
}

/// The top-left corner of the centred board.
fn board_origin(rect: Rect, cell: f32, grid: Grid) -> Pos2 {
    let board = Vec2::new(cell * grid_f32(grid.width), cell * grid_f32(grid.height));
    rect.center() - board / 2.0
}

/// The parcel under `pos`, if the pointer is over the board.
// The pointer offset is a small non-negative float, so flooring and casting a
// bounded value is exactly what the grid lookup wants.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn cell_at(pos: Pos2, origin: Pos2, cell: f32, grid: Grid) -> Option<ParcelId> {
    let local = pos - origin;
    if local.x < 0.0 || local.y < 0.0 {
        return None;
    }
    let col = (local.x / cell).floor() as u32;
    let row = (local.y / cell).floor() as u32;
    grid.index(col, row)
}

/// A grid coordinate as a float. Grids are small; values beyond `u16` clamp.
fn grid_f32(value: u32) -> f32 {
    f32::from(u16::try_from(value).unwrap_or(u16::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_composed_schedule_runs_and_syncs_the_view() {
        let mut app = DemoApp::new(Demo::new().expect("demo world"));
        app.schedule.run(&mut app.world);

        let mut regions = app.world.query::<&RegionProxy>();
        assert_eq!(regions.iter(&app.world).count(), 2);
        let mut parcels = app.world.query::<&ParcelProxy>();
        assert_eq!(parcels.iter(&app.world).count(), 2);
    }
}
