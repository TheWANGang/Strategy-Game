//! The railway builder: a network of stations and spline edges the player lays by hand.
//!
//! The document is the source of truth (integer millimetres, serde). The renderer still
//! draws `railway::Line`s baked from it: 16 m steps, surveyor levels, earthworks.

use eframe::egui;
use glam::DVec2;
use serde::{Deserialize, Serialize};

use crate::cdlod::railway::{self, StationKind, StationOnLine, StretchOverride, Way};
use crate::cdlod::settlement::Settlement;
use crate::world::World;

const FORMAT: u32 = 1;
const SNAP_M: f64 = 48.0;
const HANDLE_M: f64 = 36.0;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RailDoc {
    pub format: u32,
    pub preset: String,
    pub seed: u64,
    pub size: usize,
    pub nodes: Vec<RailNode>,
    pub edges: Vec<RailEdge>,
    pub stations: Vec<RailStation>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RailNode {
    pub id: u32,
    /// World position, millimetres.
    pub x_mm: i32,
    pub z_mm: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RailEdge {
    pub id: u32,
    pub a: u32,
    pub b: u32,
    /// Intermediate spline handles, millimetres. Empty means the surveyor routes the edge.
    pub handles: Vec<[i32; 2]>,
    pub overrides: Vec<StretchOverride>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RailStation {
    pub id: u32,
    pub node: u32,
    pub kind: StationKind,
    /// Heading, milliradians.
    pub yaw_mrad: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Select,
    Station(StationKind),
    Track,
    Edit,
    Profile,
    Demolish,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sel {
    Node(u32),
    Edge(u32),
    Handle(u32, usize),
    Station(u32),
}

/// What the renderer needs to bake and draw the network.
pub struct Bake {
    pub paths: Vec<Vec<DVec2>>,
    pub stations: Vec<Vec<StationOnLine>>,
    pub overrides: Vec<Vec<StretchOverride>>,
}

pub struct RailPlay {
    pub doc: RailDoc,
    pub tool: Tool,
    hover: Option<DVec2>,
    sel: Option<Sel>,
    /// Track tool: start node, then handles not yet committed.
    draft_from: Option<u32>,
    draft_handles: Vec<DVec2>,
    /// Profile: first click along the selected edge, as a fraction.
    profile_from: Option<f32>,
    pub way_pick: Option<Way>,
    pub level_m: f32,
    pub dirty: bool,
    pub notice: String,
    next_id: u32,
    drag: Option<Sel>,
}

impl RailDoc {
    pub fn new(preset: String, seed: u64, size: usize) -> Self {
        Self { format: FORMAT, preset, seed, size, nodes: Vec::new(), edges: Vec::new(), stations: Vec::new() }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".into())
    }

    pub fn from_json(s: &str) -> Result<Self, String> {
        let doc: Self = serde_json::from_str(s).map_err(|e| e.to_string())?;
        if doc.format != FORMAT {
            return Err(format!("unknown railway format {}", doc.format));
        }
        Ok(doc)
    }
}

impl RailPlay {
    pub fn new(preset: String, seed: u64, size: usize) -> Self {
        Self {
            doc: RailDoc::new(preset, seed, size),
            tool: Tool::Select,
            hover: None,
            sel: None,
            draft_from: None,
            draft_handles: Vec::new(),
            profile_from: None,
            way_pick: None,
            level_m: 0.0,
            dirty: true,
            notice: String::new(),
            next_id: 1,
            drag: None,
        }
    }

    pub fn load(&mut self, doc: RailDoc) {
        self.next_id = doc
            .nodes
            .iter()
            .map(|n| n.id)
            .chain(doc.edges.iter().map(|e| e.id))
            .chain(doc.stations.iter().map(|s| s.id))
            .max()
            .unwrap_or(0)
            + 1;
        self.doc = doc;
        self.sel = None;
        self.draft_from = None;
        self.draft_handles.clear();
        self.dirty = true;
    }

    fn id(&mut self) -> u32 {
        let i = self.next_id;
        self.next_id += 1;
        i
    }

    pub fn point_at(&mut self, at: Option<DVec2>) {
        self.hover = at;
        if let (Some(sel), Some(p), Some(_)) = (self.drag, at, self.hover) {
            self.move_sel(sel, p);
        }
    }

    pub fn drag_start(&mut self) {
        if self.tool == Tool::Edit || self.tool == Tool::Select {
            self.drag = self.pick(self.hover);
            if self.drag.is_some() {
                self.sel = self.drag;
            }
        }
    }

    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub fn drag_stop(&mut self) {
        if self.drag.take().is_some() {
            self.dirty = true;
        }
    }

    pub fn click(&mut self, world: &World, cell_m: f64, towns: &[Settlement]) {
        let Some(at) = self.hover else { return };
        self.notice.clear();
        match self.tool {
            Tool::Select => self.sel = self.pick(Some(at)),
            Tool::Station(kind) => self.place_station(at, kind),
            Tool::Track => self.track_click(at, world, cell_m, towns),
            Tool::Edit => self.edit_click(at),
            Tool::Profile => self.profile_click(at),
            Tool::Demolish => self.demolish(at),
        }
    }

    pub fn put_tool_away(&mut self) {
        if self.draft_from.is_some() {
            self.draft_from = None;
            self.draft_handles.clear();
            return;
        }
        self.tool = Tool::Select;
        self.profile_from = None;
    }

    pub fn keys(&mut self, i: &egui::InputState) {
        if i.key_pressed(egui::Key::Escape) {
            self.put_tool_away();
        }
        if i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace) {
            if let Some(sel) = self.sel {
                self.delete_sel(sel);
            }
        }
        if i.key_pressed(egui::Key::Enter) {
            if let (Tool::Track, Some(from), Some(at)) = (self.tool, self.draft_from, self.hover) {
                let to = self.node_near(at).unwrap_or_else(|| self.add_node(at));
                self.finish_edge(from, to, false, None, 100.0, &[]);
            }
        }
    }

    fn pick(&self, at: Option<DVec2>) -> Option<Sel> {
        let at = at?;
        if let Some(st) = self.doc.stations.iter().min_by(|a, b| {
            self.node_pos(a.node).distance(at).total_cmp(&self.node_pos(b.node).distance(at))
        }) {
            if self.node_pos(st.node).distance(at) < SNAP_M {
                return Some(Sel::Station(st.id));
            }
        }
        if let Some(n) = self.doc.nodes.iter().min_by(|a, b| pos(a).distance(at).total_cmp(&pos(b).distance(at))) {
            if pos(n).distance(at) < SNAP_M {
                return Some(Sel::Node(n.id));
            }
        }
        for e in &self.doc.edges {
            for (k, h) in e.handles.iter().enumerate() {
                if mm_pos(*h).distance(at) < HANDLE_M {
                    return Some(Sel::Handle(e.id, k));
                }
            }
        }
        self.doc.edges.iter().filter_map(|e| {
            let d = self.edge_dist(e, at);
            (d < SNAP_M).then_some((d, e.id))
        }).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, id)| Sel::Edge(id))
    }

    fn place_station(&mut self, at: DVec2, kind: StationKind) {
        let node = self.node_near(at).unwrap_or_else(|| self.add_node(at));
        if let Some(st) = self.doc.stations.iter_mut().find(|s| s.node == node) {
            st.kind = kind;
            self.sel = Some(Sel::Station(st.id));
        } else {
            let id = self.id();
            self.doc.stations.push(RailStation { id, node, kind, yaw_mrad: 0 });
            self.sel = Some(Sel::Station(id));
        }
        self.dirty = true;
    }

    fn track_click(&mut self, at: DVec2, world: &World, cell_m: f64, towns: &[Settlement]) {
        if let Some(from) = self.draft_from {
            if let Some(to) = self.node_near(at).filter(|id| *id != from) {
                let auto = self.draft_handles.is_empty();
                self.finish_edge(from, to, auto, Some(world), cell_m, towns);
                return;
            }
            self.draft_handles.push(at);
        } else {
            let from = self.node_near(at).unwrap_or_else(|| self.add_node(at));
            self.draft_from = Some(from);
            self.draft_handles.clear();
        }
    }

    fn finish_edge(&mut self, from: u32, to: u32, auto: bool, world: Option<&World>, cell_m: f64, towns: &[Settlement]) {
        if from == to {
            self.notice = "A line needs two ends".into();
            return;
        }
        if self.degree(from) >= 2 || self.degree(to) >= 2 {
            self.notice = "Junctions are not in this draft: each node takes two lines".into();
            return;
        }
        if self.doc.edges.iter().any(|e| (e.a == from && e.b == to) || (e.a == to && e.b == from)) {
            self.notice = "Those stations are already joined".into();
            return;
        }
        let mut handles: Vec<[i32; 2]> = self.draft_handles.iter().copied().map(to_mm).collect();
        if auto {
            if let Some(world) = world {
                if railway::route_between(world, cell_m, towns, self.node_pos(from), self.node_pos(to)).is_none() {
                    self.notice = "No land way between those places".into();
                    return;
                }
            }
            handles.clear();
        }
        let id = self.id();
        self.doc.edges.push(RailEdge { id, a: from, b: to, handles, overrides: Vec::new() });
        self.draft_from = None;
        self.draft_handles.clear();
        self.sel = Some(Sel::Edge(id));
        self.dirty = true;
    }

    fn edit_click(&mut self, at: DVec2) {
        if let Some(Sel::Edge(id)) = self.sel.or(self.pick(Some(at))) {
            if let Some(e) = self.doc.edges.iter_mut().find(|e| e.id == id) {
                e.handles.push(to_mm(at));
                self.sel = Some(Sel::Handle(id, e.handles.len() - 1));
                self.dirty = true;
                return;
            }
        }
        self.sel = self.pick(Some(at));
    }

    fn profile_click(&mut self, at: DVec2) {
        let Some(Sel::Edge(id)) = self.sel.or_else(|| self.pick(Some(at))) else {
            self.notice = "Select a line, then click two places on it".into();
            return;
        };
        self.sel = Some(Sel::Edge(id));
        let Some(t) = self.edge_frac(id, at) else { return };
        if let Some(from) = self.profile_from.take() {
            if let Some(e) = self.doc.edges.iter_mut().find(|e| e.id == id) {
                e.overrides.push(StretchOverride {
                    from,
                    to: t,
                    way: self.way_pick,
                    level_mm: (self.level_m > 0.0).then_some((self.level_m * 1000.0) as i32),
                });
                self.dirty = true;
            }
        } else {
            self.profile_from = Some(t);
            self.notice = "Click the other end of the stretch".into();
        }
    }

    fn demolish(&mut self, at: DVec2) {
        if let Some(sel) = self.pick(Some(at)) {
            self.delete_sel(sel);
        }
    }

    fn delete_sel(&mut self, sel: Sel) {
        match sel {
            Sel::Handle(id, k) => {
                if let Some(e) = self.doc.edges.iter_mut().find(|e| e.id == id) {
                    if k < e.handles.len() {
                        e.handles.remove(k);
                    }
                }
            }
            Sel::Edge(id) => self.doc.edges.retain(|e| e.id != id),
            Sel::Station(id) => {
                if let Some(st) = self.doc.stations.iter().find(|s| s.id == id).cloned() {
                    self.doc.stations.retain(|s| s.id != id);
                    if self.degree(st.node) == 0 {
                        self.doc.nodes.retain(|n| n.id != st.node);
                    }
                }
            }
            Sel::Node(id) => {
                self.doc.edges.retain(|e| e.a != id && e.b != id);
                self.doc.stations.retain(|s| s.node != id);
                self.doc.nodes.retain(|n| n.id != id);
            }
        }
        self.sel = None;
        self.dirty = true;
    }

    fn move_sel(&mut self, sel: Sel, p: DVec2) {
        match sel {
            Sel::Handle(id, k) => {
                if let Some(e) = self.doc.edges.iter_mut().find(|e| e.id == id) {
                    if let Some(h) = e.handles.get_mut(k) {
                        *h = to_mm(p);
                    }
                }
            }
            Sel::Node(_) | Sel::Station(_) => {
                let node = match sel {
                    Sel::Station(sid) => self.doc.stations.iter().find(|s| s.id == sid).map(|s| s.node),
                    Sel::Node(id) => Some(id),
                    _ => None,
                };
                if let Some(id) = node {
                    if let Some(n) = self.doc.nodes.iter_mut().find(|n| n.id == id) {
                        n.x_mm = to_mm(p)[0];
                        n.z_mm = to_mm(p)[1];
                    }
                }
            }
            Sel::Edge(_) => {}
        }
    }

    fn add_node(&mut self, at: DVec2) -> u32 {
        let id = self.id();
        let [x_mm, z_mm] = to_mm(at);
        self.doc.nodes.push(RailNode { id, x_mm, z_mm });
        id
    }

    fn node_near(&self, at: DVec2) -> Option<u32> {
        self.doc.nodes.iter().filter(|n| pos(n).distance(at) < SNAP_M).min_by(|a, b| pos(a).distance(at).total_cmp(&pos(b).distance(at))).map(|n| n.id)
    }

    fn node_pos(&self, id: u32) -> DVec2 {
        self.doc.nodes.iter().find(|n| n.id == id).map(pos).unwrap_or(DVec2::ZERO)
    }

    fn degree(&self, id: u32) -> usize {
        self.doc.edges.iter().filter(|e| e.a == id || e.b == id).count()
    }

    fn edge_points(&self, e: &RailEdge, world: Option<&World>, cell_m: f64, towns: &[Settlement]) -> Vec<DVec2> {
        let a = self.node_pos(e.a);
        let b = self.node_pos(e.b);
        if e.handles.is_empty() {
            if let Some(world) = world {
                if let Some(path) = railway::route_between(world, cell_m, towns, a, b) {
                    return path;
                }
            }
            return railway::spline_centres(&[a, b]);
        }
        let mut h = vec![a];
        h.extend(e.handles.iter().copied().map(mm_pos));
        h.push(b);
        railway::spline_centres(&h)
    }

    fn edge_dist(&self, e: &RailEdge, at: DVec2) -> f64 {
        let pts = self.edge_points(e, None, 100.0, &[]);
        pts.windows(2).map(|w| dist_seg(at, w[0], w[1])).fold(f64::MAX, f64::min)
    }

    fn edge_frac(&self, id: u32, at: DVec2) -> Option<f32> {
        let e = self.doc.edges.iter().find(|e| e.id == id)?;
        let pts = self.edge_points(e, None, 100.0, &[]);
        if pts.len() < 2 {
            return None;
        }
        let mut best = (f64::MAX, 0.0, 0.0);
        let mut walked = 0.0;
        let total: f64 = pts.windows(2).map(|w| w[0].distance(w[1])).sum();
        for w in pts.windows(2) {
            let d = dist_seg(at, w[0], w[1]);
            if d < best.0 {
                let t = ((at - w[0]).dot(w[1] - w[0]) / (w[1] - w[0]).length_squared().max(1e-9)).clamp(0.0, 1.0);
                best = (d, walked + w[0].distance(w[1]) * t, total);
            }
            walked += w[0].distance(w[1]);
        }
        (best.2 > 0.0).then_some((best.1 / best.2) as f32)
    }

    pub fn bake(&self, world: &World, cell_m: f64, towns: &[Settlement]) -> Bake {
        let mut paths = Vec::new();
        let mut stations = Vec::new();
        let mut overrides = Vec::new();
        for e in &self.doc.edges {
            let path = self.edge_points(e, Some(world), cell_m, towns);
            if path.len() < 2 {
                continue;
            }
            let len = path.windows(2).map(|w| w[0].distance(w[1])).sum::<f64>().max(1.0);
            let mut on = Vec::new();
            for st in &self.doc.stations {
                let s = if st.node == e.a {
                    0.0
                } else if st.node == e.b {
                    len
                } else {
                    continue;
                };
                on.push(StationOnLine { s, kind: st.kind, seed: st.id });
            }
            paths.push(path);
            stations.push(on);
            overrides.push(e.overrides.clone());
        }
        Bake { paths, stations, overrides }
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        ui.heading("Railway builder");
        ui.label("Stations and track on this world. Auto railways stay off.");
        ui.separator();
        let mut pick = |ui: &mut egui::Ui, tool: Tool, label: &str| {
            if ui.selectable_label(self.tool == tool, label).clicked() {
                self.tool = tool;
                self.draft_from = None;
                self.draft_handles.clear();
                self.profile_from = None;
            }
        };
        ui.horizontal_wrapped(|ui| {
            pick(ui, Tool::Select, "Select");
            pick(ui, Tool::Track, "Track");
            pick(ui, Tool::Edit, "Edit path");
            pick(ui, Tool::Profile, "Profile");
            pick(ui, Tool::Demolish, "Demolish");
        });
        ui.label("Station");
        ui.horizontal_wrapped(|ui| {
            for kind in StationKind::ALL {
                if ui.selectable_label(self.tool == Tool::Station(kind), kind.name()).clicked() {
                    self.tool = Tool::Station(kind);
                }
            }
        });
        if self.tool == Tool::Track {
            ui.label("Click a start, optional handles, then the far station. No handles: the surveyor routes it. Enter ends on open ground.");
        }
        if self.tool == Tool::Edit {
            ui.label("Click a line to select it, click again to add a handle, drag handles or stations.");
        }
        if self.tool == Tool::Profile {
            ui.horizontal(|ui| {
                ui.label("Way");
                ui.selectable_value(&mut self.way_pick, None, "Auto");
                ui.selectable_value(&mut self.way_pick, Some(Way::Earth), "Earth");
                ui.selectable_value(&mut self.way_pick, Some(Way::Viaduct), "Bridge");
                ui.selectable_value(&mut self.way_pick, Some(Way::Tunnel), "Tunnel");
            });
            ui.add(egui::Slider::new(&mut self.level_m, 0.0..=800.0).text("Rail level m (0 = leave)"));
            ui.label("Click two places on the selected line to apply.");
        }
        if !self.notice.is_empty() {
            ui.colored_label(egui::Color32::from_rgb(225, 180, 80), &self.notice);
        }
        ui.separator();
        ui.label(format!("{} stations, {} lines", self.doc.stations.len(), self.doc.edges.len()));
        if ui.button("Copy network JSON").clicked() {
            ui.ctx().copy_text(self.doc.to_json());
            self.notice = "Network JSON copied".into();
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if ui.button("Save railway-network.json").clicked() {
                match std::fs::write("railway-network.json", self.doc.to_json()) {
                    Ok(()) => self.notice = "Wrote railway-network.json".into(),
                    Err(e) => self.notice = format!("Save failed: {e}"),
                }
            }
            if ui.button("Load railway-network.json").clicked() {
                match std::fs::read_to_string("railway-network.json").map_err(|e| e.to_string()).and_then(|s| RailDoc::from_json(&s)) {
                    Ok(doc) => {
                        self.load(doc);
                        self.notice = "Loaded railway-network.json".into();
                    }
                    Err(e) => self.notice = format!("Load failed: {e}"),
                }
            }
        }
        ui.separator();
        if ui.button("Leave railway builder").clicked() {
            self.notice = "leave".into();
        }
    }

    pub fn wants_leave(&mut self) -> bool {
        if self.notice == "leave" {
            self.notice.clear();
            true
        } else {
            false
        }
    }

    pub fn overlay(&self, painter: &egui::Painter, to_screen: impl Fn(DVec2) -> egui::Pos2, world: &World, cell_m: f64, towns: &[Settlement]) {
        let line = egui::Stroke::new(2.0, egui::Color32::from_rgb(230, 210, 140));
        let hot = egui::Stroke::new(3.0, egui::Color32::from_rgb(255, 230, 120));
        for e in &self.doc.edges {
            let pts: Vec<_> = self.edge_points(e, Some(world), cell_m, towns).into_iter().map(&to_screen).collect();
            let stroke = if self.sel == Some(Sel::Edge(e.id)) { hot } else { line };
            if pts.len() >= 2 {
                painter.add(egui::Shape::line(pts, stroke));
            }
            for (k, h) in e.handles.iter().enumerate() {
                let p = to_screen(mm_pos(*h));
                let on = self.sel == Some(Sel::Handle(e.id, k));
                painter.circle_filled(p, if on { 6.0 } else { 4.0 }, egui::Color32::from_rgb(240, 220, 160));
            }
        }
        if let (Some(from), Some(at)) = (self.draft_from, self.hover) {
            let mut h = vec![self.node_pos(from)];
            h.extend(self.draft_handles.iter().copied());
            h.push(at);
            let pts: Vec<_> = railway::spline_centres(&h).into_iter().map(&to_screen).collect();
            if pts.len() >= 2 {
                painter.add(egui::Shape::line(pts, egui::Stroke::new(2.0, egui::Color32::from_rgb(180, 220, 255))));
            }
        }
        for st in &self.doc.stations {
            let p = to_screen(self.node_pos(st.node));
            let r = match st.kind {
                StationKind::Small => 6.0,
                StationKind::MediumPassenger | StationKind::MediumCargo | StationKind::MediumHybrid => 8.0,
                StationKind::LargePassenger | StationKind::LargeCargo => 10.0,
            };
            painter.circle_stroke(p, r, egui::Stroke::new(2.0, egui::Color32::WHITE));
            painter.text(p + egui::vec2(10.0, -8.0), egui::Align2::LEFT_BOTTOM, st.kind.name(), egui::FontId::proportional(12.0), egui::Color32::WHITE);
        }
        if let (Tool::Station(_), Some(at)) = (self.tool, self.hover) {
            painter.circle_stroke(to_screen(at), 8.0, egui::Stroke::new(1.5, egui::Color32::from_rgb(180, 220, 255)));
        }
    }
}

fn pos(n: &RailNode) -> DVec2 {
    DVec2::new(n.x_mm as f64 / 1000.0, n.z_mm as f64 / 1000.0)
}

fn mm_pos(m: [i32; 2]) -> DVec2 {
    DVec2::new(m[0] as f64 / 1000.0, m[1] as f64 / 1000.0)
}

fn to_mm(p: DVec2) -> [i32; 2] {
    [(p.x * 1000.0).round() as i32, (p.y * 1000.0).round() as i32]
}

fn dist_seg(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_squared().max(1e-9)).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_network_round_trips_as_json() {
        let mut doc = RailDoc::new("frontier".into(), 7, 0);
        doc.nodes.push(RailNode { id: 1, x_mm: 1_000_000, z_mm: 2_000_000 });
        doc.nodes.push(RailNode { id: 2, x_mm: 1_400_000, z_mm: 2_000_000 });
        doc.stations.push(RailStation { id: 3, node: 1, kind: StationKind::MediumHybrid, yaw_mrad: 0 });
        doc.edges.push(RailEdge { id: 4, a: 1, b: 2, handles: vec![[1_200_000, 2_050_000]], overrides: vec![] });
        let back = RailDoc::from_json(&doc.to_json()).unwrap();
        assert_eq!(doc, back);
    }

    #[test]
    fn a_spline_keeps_the_sixteen_metre_step() {
        let h = [DVec2::new(0.0, 0.0), DVec2::new(80.0, 40.0), DVec2::new(200.0, 10.0)];
        let p = railway::spline_centres(&h);
        assert!(p.len() >= 2);
        for w in p.windows(2) {
            assert!((w[0].distance(w[1]) - railway::STEP_M).abs() < 0.05, "{}", w[0].distance(w[1]));
        }
    }

    #[test]
    fn station_kinds_size_the_platform() {
        assert_eq!(StationKind::Small.platform_m(), 64.0);
        assert_eq!(StationKind::MediumPassenger.platform_m(), 128.0);
        assert_eq!(StationKind::LargeCargo.platform_m(), 192.0);
        assert_eq!(StationKind::MediumPassenger.sheds(), 0);
        assert_eq!(StationKind::LargeCargo.sheds(), 2);
        assert!(!StationKind::MediumCargo.canopy());
        assert!(StationKind::MediumHybrid.canopy());
    }
}
