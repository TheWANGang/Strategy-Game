//! The railway builder: a network of stations and spline edges the player lays by hand.
//!
//! The document is the source of truth (integer millimetres, serde). The renderer still
//! draws `railway::Line`s baked from it: 16 m steps, surveyor levels, earthworks.

use eframe::egui;
use glam::DVec2;
use serde::{Deserialize, Serialize};

use crate::cdlod::railway::{
    self, GhostTrack, StationKind, StationOnLine, StationPad, StretchOverride, Way,
};
use crate::cdlod::settlement::Settlement;
use crate::view;
use crate::world::World;

const FORMAT: u32 = 1;
const SNAP_M: f64 = 48.0;
const HANDLE_M: f64 = 36.0;
/// About 15°, in milliradians.
const YAW_STEP_MRAD: i32 = 262;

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
    /// Station end this edge leaves: −1 or +1 along the heading, 0 if the node has no station.
    #[serde(default)]
    pub a_end: i8,
    #[serde(default)]
    pub b_end: i8,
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

#[derive(Clone, Copy)]
struct Port {
    node: u32,
    end: i8,
    pos: DVec2,
}

#[derive(Clone)]
struct Join {
    a_end: i8,
    b_end: i8,
    a_port: DVec2,
    b_port: DVec2,
    a_axis: DVec2,
    b_axis: DVec2,
    path: Option<Vec<DVec2>>,
}

/// What the renderer needs to bake and draw the network.
pub struct Bake {
    pub paths: Vec<Vec<DVec2>>,
    pub stations: Vec<Vec<StationOnLine>>,
    pub overrides: Vec<Vec<StretchOverride>>,
    pub pads: Vec<StationPad>,
}

pub struct RailPlay {
    pub doc: RailDoc,
    pub tool: Tool,
    hover: Option<DVec2>,
    sel: Option<Sel>,
    /// Track tool: start node and station end, then handles not yet committed.
    draft_from: Option<u32>,
    draft_from_end: i8,
    /// True when the start click was on a station end, not the station body.
    draft_explicit_end: bool,
    /// True when the draft start was a new open-ground node, so undo can remove it.
    draft_new_node: bool,
    draft_handles: Vec<DVec2>,
    /// Profile: first click along the selected edge, as a fraction.
    profile_from: Option<f32>,
    pub way_pick: Option<Way>,
    pub level_m: f32,
    pub dirty: bool,
    pub notice: String,
    next_id: u32,
    drag: Option<Sel>,
    /// Heading used for the next station, milliradians.
    place_yaw: i32,
    /// Last surveyor route, so the ghost does not rebuild a cost field every frame.
    route_mem: std::cell::RefCell<Option<([i32; 2], [i32; 2], Option<Vec<DVec2>>)>>,
}

impl RailDoc {
    pub fn new(preset: String, seed: u64, size: usize) -> Self {
        Self {
            format: FORMAT,
            preset,
            seed,
            size,
            nodes: Vec::new(),
            edges: Vec::new(),
            stations: Vec::new(),
        }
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
            draft_from_end: 0,
            draft_explicit_end: false,
            draft_new_node: false,
            draft_handles: Vec::new(),
            profile_from: None,
            way_pick: None,
            level_m: 0.0,
            dirty: true,
            notice: String::new(),
            next_id: 1,
            drag: None,
            place_yaw: 0,
            route_mem: std::cell::RefCell::new(None),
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
        self.draft_from_end = 0;
        self.draft_explicit_end = false;
        self.draft_new_node = false;
        self.draft_handles.clear();
        self.place_yaw = 0;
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
            Tool::Select => {
                self.sel = self.pick(Some(at));
                if let Some(Sel::Station(id)) = self.sel {
                    if let Some(st) = self.doc.stations.iter().find(|s| s.id == id) {
                        self.place_yaw = st.yaw_mrad;
                    }
                }
            }
            Tool::Station(kind) => self.place_station(at, kind),
            Tool::Track => self.track_click(at, world, cell_m, towns),
            Tool::Edit => self.edit_click(at),
            Tool::Profile => self.profile_click(at),
            Tool::Demolish => self.demolish(at),
        }
    }

    /// Right-click in the track tool: drop the last draft point, or the start.
    pub fn undo_draft(&mut self) -> bool {
        if self.tool != Tool::Track {
            return false;
        }
        if self.draft_handles.pop().is_some() {
            return true;
        }
        if let Some(from) = self.draft_from.take() {
            if self.draft_new_node && self.degree(from) == 0 && self.station_on(from).is_none() {
                self.doc.nodes.retain(|n| n.id != from);
            }
            self.draft_from_end = 0;
            self.draft_explicit_end = false;
            self.draft_new_node = false;
            return true;
        }
        false
    }

    pub fn put_tool_away(&mut self) {
        if self.draft_from.is_some() {
            if self.draft_new_node {
                if let Some(from) = self.draft_from {
                    if self.degree(from) == 0 && self.station_on(from).is_none() {
                        self.doc.nodes.retain(|n| n.id != from);
                    }
                }
            }
            self.draft_from = None;
            self.draft_from_end = 0;
            self.draft_explicit_end = false;
            self.draft_new_node = false;
            self.draft_handles.clear();
            return;
        }
        self.tool = Tool::Select;
        self.profile_from = None;
    }

    pub fn keys(&mut self, i: &egui::InputState, world: &World, cell_m: f64, towns: &[Settlement]) {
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
                if let Some(port) = self.port_near(at).filter(|p| p.node != from) {
                    let auto = self.draft_handles.is_empty();
                    let from_end = self.aligned_end(
                        from,
                        self.draft_from_end,
                        port.node,
                        self.draft_explicit_end,
                    );
                    let to_end =
                        self.aligned_end(port.node, port.end, from, self.clicked_port(at, port));
                    self.finish_edge(
                        from,
                        from_end,
                        port.node,
                        to_end,
                        auto,
                        Some(world),
                        cell_m,
                        towns,
                    );
                } else {
                    let mut h = vec![self.connect_pos(from, self.draft_from_end)];
                    h.extend(self.draft_handles.iter().copied());
                    h.push(at);
                    let line =
                        railway::level_from_world(world, cell_m, railway::spline_centres(&h));
                    if let Some(why) = railway::path_illegal(&line, false) {
                        self.notice = why.into();
                    } else {
                        let to = self.add_node(at);
                        self.finish_edge(
                            from,
                            self.draft_from_end,
                            to,
                            0,
                            false,
                            Some(world),
                            cell_m,
                            towns,
                        );
                    }
                }
            }
        }
        if i.key_pressed(egui::Key::OpenBracket) {
            self.rotate(-1);
        }
        if i.key_pressed(egui::Key::CloseBracket) {
            self.rotate(1);
        }
    }

    /// Turns the placement heading, or the selected station.
    pub fn rotate(&mut self, dir: i32) {
        let step = dir.signum() * YAW_STEP_MRAD;
        if let Some(id) = self.rotate_station() {
            if let Some(st) = self.doc.stations.iter_mut().find(|s| s.id == id) {
                st.yaw_mrad = wrap_yaw(st.yaw_mrad + step);
                self.place_yaw = st.yaw_mrad;
                self.dirty = true;
            }
            return;
        }
        if matches!(self.tool, Tool::Station(_)) {
            self.place_yaw = wrap_yaw(self.place_yaw + step);
        }
    }

    fn rotate_station(&self) -> Option<u32> {
        let Some(Sel::Station(id)) = self.sel else {
            return None;
        };
        if matches!(self.tool, Tool::Station(_)) {
            let st = self.doc.stations.iter().find(|s| s.id == id)?;
            match self.hover {
                None => Some(id),
                Some(at) => (self.node_pos(st.node).distance(at) < SNAP_M).then_some(id),
            }
        } else {
            Some(id)
        }
    }

    pub fn heading_deg(&self) -> i32 {
        let yaw = self
            .rotate_station()
            .and_then(|id| {
                self.doc
                    .stations
                    .iter()
                    .find(|s| s.id == id)
                    .map(|s| s.yaw_mrad)
            })
            .unwrap_or(self.place_yaw);
        yaw_deg(yaw)
    }

    fn pick(&self, at: Option<DVec2>) -> Option<Sel> {
        let at = at?;
        if let Some(st) = self.doc.stations.iter().min_by(|a, b| {
            self.node_pos(a.node)
                .distance(at)
                .total_cmp(&self.node_pos(b.node).distance(at))
        }) {
            if self.node_pos(st.node).distance(at) < SNAP_M {
                return Some(Sel::Station(st.id));
            }
        }
        if let Some(n) = self
            .doc
            .nodes
            .iter()
            .min_by(|a, b| pos(a).distance(at).total_cmp(&pos(b).distance(at)))
        {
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
        self.doc
            .edges
            .iter()
            .filter_map(|e| {
                let d = self.edge_dist(e, at);
                (d < SNAP_M).then_some((d, e.id))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, id)| Sel::Edge(id))
    }

    fn place_station(&mut self, at: DVec2, kind: StationKind) {
        let node = self.node_near(at).unwrap_or_else(|| self.add_node(at));
        if let Some(st) = self.doc.stations.iter_mut().find(|s| s.node == node) {
            st.kind = kind;
            self.sel = Some(Sel::Station(st.id));
        } else {
            let id = self.id();
            self.doc.stations.push(RailStation {
                id,
                node,
                kind,
                yaw_mrad: self.place_yaw,
            });
            self.sel = Some(Sel::Station(id));
        }
        self.dirty = true;
    }

    fn track_click(&mut self, at: DVec2, world: &World, cell_m: f64, towns: &[Settlement]) {
        if let Some(from) = self.draft_from {
            if let Some(port) = self.port_near(at).filter(|p| p.node != from) {
                if !self.port_open(port.node, port.end) {
                    self.notice = "That station end already has a line".into();
                    return;
                }
                let auto = self.draft_handles.is_empty();
                let from_end = self.aligned_end(
                    from,
                    self.draft_from_end,
                    port.node,
                    self.draft_explicit_end,
                );
                let to_end =
                    self.aligned_end(port.node, port.end, from, self.clicked_port(at, port));
                self.finish_edge(
                    from,
                    from_end,
                    port.node,
                    to_end,
                    auto,
                    Some(world),
                    cell_m,
                    towns,
                );
                return;
            }
            self.draft_handles.push(at);
        } else if let Some(port) = self.port_near(at) {
            if !self.port_open(port.node, port.end) {
                self.notice = "That station end already has a line".into();
                return;
            }
            self.draft_from = Some(port.node);
            self.draft_from_end = port.end;
            self.draft_explicit_end = self.clicked_port(at, port);
            self.draft_new_node = false;
            self.draft_handles.clear();
        } else {
            let from = self.add_node(at);
            self.draft_from = Some(from);
            self.draft_from_end = 0;
            self.draft_new_node = true;
            self.draft_handles.clear();
        }
    }

    fn finish_edge(
        &mut self,
        from: u32,
        from_end: i8,
        to: u32,
        to_end: i8,
        auto: bool,
        world: Option<&World>,
        cell_m: f64,
        towns: &[Settlement],
    ) {
        if from == to {
            self.notice = "A line needs two ends".into();
            return;
        }
        if !self.port_open(from, from_end) || !self.port_open(to, to_end) {
            self.notice = "That station end already has a line".into();
            return;
        }
        if self
            .doc
            .edges
            .iter()
            .any(|e| (e.a == from && e.b == to) || (e.a == to && e.b == from))
        {
            self.notice = "Those stations are already joined".into();
            return;
        }
        let mut handles: Vec<[i32; 2]> = self.draft_handles.iter().copied().map(to_mm).collect();
        if auto {
            handles.clear();
        }
        let mut from_end =
            self.aligned_end(from, from_end, to, from_end != 0 && self.degree(from) > 0);
        let mut to_end = self.aligned_end(to, to_end, from, to_end != 0 && self.degree(to) > 0);
        if let Some(world) = world {
            let join = self.resolve_join(from, from_end, to, to_end, world, cell_m, towns);
            from_end = join.a_end;
            to_end = join.b_end;
            let path = self.laid_path(
                from, from_end, to, to_end, &handles, auto, world, cell_m, towns,
            );
            if path.len() < 2 {
                self.notice = "No land way between those places".into();
                return;
            }
            let no_land = auto
                && join.path.is_none()
                && self
                    .route(world, cell_m, towns, join.a_port, join.b_port)
                    .is_none()
                && self
                    .route(world, cell_m, towns, self.node_pos(from), self.node_pos(to))
                    .is_none();
            let line = railway::level_from_world(world, cell_m, path);
            if let Some(why) = railway::path_illegal(&line, no_land) {
                self.notice = why.into();
                return;
            }
            self.face_open_station(from, join.a_axis);
            self.face_open_station(to, join.b_axis);
        } else {
            self.face_open_station_toward(from, to);
            self.face_open_station_toward(to, from);
        }
        let id = self.id();
        self.doc.edges.push(RailEdge {
            id,
            a: from,
            b: to,
            handles,
            overrides: Vec::new(),
            a_end: from_end,
            b_end: to_end,
        });
        self.draft_from = None;
        self.draft_from_end = 0;
        self.draft_explicit_end = false;
        self.draft_new_node = false;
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
        let Some(t) = self.edge_frac(id, at) else {
            return;
        };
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
                    Sel::Station(sid) => self
                        .doc
                        .stations
                        .iter()
                        .find(|s| s.id == sid)
                        .map(|s| s.node),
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
        self.doc
            .nodes
            .iter()
            .filter(|n| pos(n).distance(at) < SNAP_M)
            .min_by(|a, b| pos(a).distance(at).total_cmp(&pos(b).distance(at)))
            .map(|n| n.id)
    }

    fn node_pos(&self, id: u32) -> DVec2 {
        self.doc
            .nodes
            .iter()
            .find(|n| n.id == id)
            .map(pos)
            .unwrap_or(DVec2::ZERO)
    }

    fn degree(&self, id: u32) -> usize {
        self.doc
            .edges
            .iter()
            .filter(|e| e.a == id || e.b == id)
            .count()
    }

    fn station_on(&self, node: u32) -> Option<&RailStation> {
        self.doc.stations.iter().find(|s| s.node == node)
    }

    fn station_end_pos(&self, st: &RailStation, end: i8) -> DVec2 {
        self.node_pos(st.node) + self.station_axis(st.node) * (end as f64) * st.kind.throat_m()
    }

    fn station_axis(&self, node: u32) -> DVec2 {
        let yaw = self
            .station_on(node)
            .map(|st| yaw_rad(st.yaw_mrad) as f64)
            .unwrap_or(0.0);
        DVec2::new(yaw.cos(), yaw.sin())
    }

    fn leaving_dir(
        &self,
        from: DVec2,
        to: DVec2,
        world: &World,
        cell_m: f64,
        towns: &[Settlement],
    ) -> DVec2 {
        if let Some(path) = self.route(world, cell_m, towns, from, to) {
            let mut walked = 0.0;
            let mut prev = from;
            for p in path.iter().copied().skip(1) {
                walked += prev.distance(p);
                prev = p;
                if walked >= 96.0 {
                    let d = p - from;
                    if d.length() > 1.0 {
                        return d.normalize();
                    }
                }
            }
            if let Some(last) = path.last() {
                let d = *last - from;
                if d.length() > 1.0 {
                    return d.normalize();
                }
            }
        }
        let d = to - from;
        if d.length() > 1.0 {
            d.normalize()
        } else {
            DVec2::X
        }
    }

    fn path_dir(path: &[DVec2], from_start: bool) -> DVec2 {
        if path.len() < 2 {
            return DVec2::X;
        }
        let origin = if from_start {
            path[0]
        } else {
            *path.last().unwrap()
        };
        let mut walked = 0.0;
        let mut prev = origin;
        let mut last = origin;
        if from_start {
            for p in path.iter().copied().skip(1) {
                walked += prev.distance(p);
                prev = p;
                last = p;
                if walked >= 48.0 {
                    break;
                }
            }
        } else {
            for p in path.iter().copied().rev().skip(1) {
                walked += prev.distance(p);
                prev = p;
                last = p;
                if walked >= 48.0 {
                    break;
                }
            }
        }
        let d = last - origin;
        if d.length() > 1.0 {
            d.normalize()
        } else {
            DVec2::X
        }
    }

    fn open_outward(&self, node: u32) -> bool {
        self.station_on(node).is_some() && self.degree(node) == 0
    }

    /// True when this station is unjoined, or joined only to `other`.
    fn station_pairs_only(&self, node: u32, other: u32) -> bool {
        self.station_on(node).is_some()
            && self.doc.edges.iter().all(|e| {
                if e.a == node {
                    e.b == other
                } else if e.b == node {
                    e.a == other
                } else {
                    true
                }
            })
    }

    fn throat_m(&self, node: u32) -> f64 {
        self.station_on(node)
            .map(|st| st.kind.throat_m())
            .unwrap_or(0.0)
    }

    fn path_len(path: &[DVec2]) -> f64 {
        path.windows(2).map(|w| w[0].distance(w[1])).sum()
    }

    fn point_at_s(path: &[DVec2], s: f64) -> DVec2 {
        if path.is_empty() {
            return DVec2::ZERO;
        }
        let mut left = s.max(0.0);
        for w in path.windows(2) {
            let d = w[0].distance(w[1]);
            if left <= d {
                return w[0].lerp(w[1], if d > 1e-9 { left / d } else { 0.0 });
            }
            left -= d;
        }
        *path.last().unwrap()
    }

    fn slice_path(path: &[DVec2], s0: f64, s1: f64) -> Vec<DVec2> {
        if path.len() < 2 || s1 <= s0 {
            return path.to_vec();
        }
        let mut out = vec![Self::point_at_s(path, s0)];
        let mut walked = 0.0;
        for w in path.windows(2) {
            walked += w[0].distance(w[1]);
            if walked > s0 + 1.0 && walked < s1 - 1.0 {
                out.push(w[1]);
            }
        }
        out.push(Self::point_at_s(path, s1));
        out
    }

    fn disc_exit(a: DVec2, b: DVec2, centre: DVec2, radius: f64) -> Option<DVec2> {
        let da = a.distance(centre);
        let db = b.distance(centre);
        if da >= radius || db < radius {
            return None;
        }
        let d = b - a;
        let f = a - centre;
        let aa = d.dot(d);
        if aa < 1e-12 {
            return None;
        }
        let bb = 2.0 * f.dot(d);
        let cc = f.dot(f) - radius * radius;
        let disc = bb * bb - 4.0 * aa * cc;
        if disc < 0.0 {
            return None;
        }
        let sqrt = disc.sqrt();
        let t0 = (-bb - sqrt) / (2.0 * aa);
        let t1 = (-bb + sqrt) / (2.0 * aa);
        let t = [t0, t1]
            .into_iter()
            .filter(|t| *t >= -1e-9 && *t <= 1.0 + 1e-9)
            .max_by(|x, y| x.total_cmp(y))?;
        Some(a.lerp(b, t.clamp(0.0, 1.0)))
    }

    /// First point where `path` leaves the disc around `centre`, with distance along the path.
    fn leave_disc(path: &[DVec2], centre: DVec2, radius: f64) -> Option<(DVec2, f64)> {
        if path.len() < 2 {
            return None;
        }
        if path[0].distance(centre) + 1e-6 >= radius {
            return Some((path[0], 0.0));
        }
        let mut walked = 0.0;
        for w in path.windows(2) {
            if let Some(p) = Self::disc_exit(w[0], w[1], centre, radius) {
                return Some((p, walked + w[0].distance(p)));
            }
            walked += w[0].distance(w[1]);
        }
        None
    }

    fn axis_from(centre: DVec2, port: DVec2, fallback: DVec2) -> DVec2 {
        let d = port - centre;
        if d.length() > 1.0 {
            d.normalize()
        } else if fallback.length() > 0.5 {
            fallback.normalize()
        } else {
            DVec2::X
        }
    }

    fn straight_centre(from: DVec2, to: DVec2) -> Vec<DVec2> {
        let d = from.distance(to);
        let n = (d / railway::STEP_M).round().max(1.0) as usize;
        let mut path: Vec<_> = (0..=n)
            .map(|k| from.lerp(to, k as f64 / n as f64))
            .collect();
        path[0] = from;
        *path.last_mut().unwrap() = to;
        path
    }

    fn join_from_centre(&self, from: u32, to: u32, centre: &[DVec2]) -> Option<Join> {
        let ta = self.throat_m(from);
        let tb = self.throat_m(to);
        let from_pos = self.node_pos(from);
        let to_pos = self.node_pos(to);
        let len = Self::path_len(centre);
        let mut rev = centre.to_vec();
        rev.reverse();
        let (a_port, s0) = Self::leave_disc(centre, from_pos, ta)?;
        let (b_port, from_end) = Self::leave_disc(&rev, to_pos, tb)?;
        let s1 = len - from_end;
        if s1 <= s0 + 16.0 {
            return None;
        }
        let a_axis = Self::axis_from(from_pos, a_port, Self::path_dir(centre, true));
        let b_axis = Self::axis_from(to_pos, b_port, Self::path_dir(centre, false));
        let mut path = Self::slice_path(centre, s0, s1);
        if let Some(first) = path.first_mut() {
            *first = a_port;
        }
        if let Some(last) = path.last_mut() {
            *last = b_port;
        }
        Some(Join {
            a_end: 1,
            b_end: 1,
            a_port,
            b_port,
            a_axis,
            b_axis,
            path: Some(path),
        })
    }

    fn join_is_legal(world: &World, cell_m: f64, join: &Join) -> bool {
        let Some(path) = join.path.as_ref() else {
            return false;
        };
        if path.len() < 2 {
            return false;
        }
        let line = railway::level_from_world(world, cell_m, path.clone());
        railway::path_illegal(&line, false).is_none()
    }

    fn lead_join(base: &Join) -> Join {
        let gap = base.a_port.distance(base.b_port);
        let lead = (gap * 0.35).clamp(16.0, 64.0);
        let path = railway::spline_centres(&[
            base.a_port,
            base.a_port + base.a_axis * lead,
            base.b_port + base.b_axis * lead,
            base.b_port,
        ]);
        Join {
            path: Some(path),
            ..base.clone()
        }
    }

    fn join_end(&self, node: u32, chosen: i8) -> i8 {
        if self.station_on(node).is_none() {
            0
        } else if self.degree(node) == 0 {
            1
        } else {
            chosen
        }
    }

    fn join_port_at(&self, node: u32, end: i8, outward: DVec2) -> DVec2 {
        match self.station_on(node) {
            Some(st) if self.degree(node) == 0 => {
                self.node_pos(node) + outward * st.kind.throat_m()
            }
            Some(_) => self.connect_pos(node, end),
            None => self.node_pos(node),
        }
    }

    fn resolve_join(
        &self,
        from: u32,
        from_end: i8,
        to: u32,
        to_end: i8,
        world: &World,
        cell_m: f64,
        towns: &[Settlement],
    ) -> Join {
        let pair_join = self.station_pairs_only(from, to) && self.station_pairs_only(to, from);
        let mut blocked = None;
        if pair_join {
            let from_pos = self.node_pos(from);
            let to_pos = self.node_pos(to);
            if let Some(centre) = self.route(world, cell_m, towns, from_pos, to_pos) {
                if let Some(join) = self.join_from_centre(from, to, &centre) {
                    if Self::join_is_legal(world, cell_m, &join) {
                        return join;
                    }
                    let led = Self::lead_join(&join);
                    if Self::join_is_legal(world, cell_m, &led) {
                        return led;
                    }
                    blocked = Some(join);
                }
            }
            // A short hop may detour into a tight leftover; a straight join can still be laid.
            if let Some(join) =
                self.join_from_centre(from, to, &Self::straight_centre(from_pos, to_pos))
            {
                if Self::join_is_legal(world, cell_m, &join) {
                    return join;
                }
                if blocked.is_none() {
                    blocked = Some(join);
                }
            }
        }
        let mut a_end = self.join_end(from, from_end);
        let mut b_end = self.join_end(to, to_end);
        let mut a_axis = if self.open_outward(from) {
            self.leaving_dir(self.node_pos(from), self.node_pos(to), world, cell_m, towns)
        } else {
            self.station_axis(from) * (a_end as f64).signum()
        };
        let mut b_axis = if self.open_outward(to) {
            self.leaving_dir(self.node_pos(to), self.node_pos(from), world, cell_m, towns)
        } else {
            self.station_axis(to) * (b_end as f64).signum()
        };
        for _ in 0..2 {
            let a_port = self.join_port_at(from, a_end, a_axis);
            let b_port = self.join_port_at(to, b_end, b_axis);
            let Some(path) = self.route(world, cell_m, towns, a_port, b_port) else {
                break;
            };
            if self.open_outward(from) {
                let next = Self::path_dir(&path, true);
                if next.dot(a_axis) > 0.5 {
                    a_axis = next;
                }
                a_end = 1;
            }
            if self.open_outward(to) {
                let next = Self::path_dir(&path, false);
                if next.dot(b_axis) > 0.5 {
                    b_axis = next;
                }
                b_end = 1;
            }
        }
        let a_port = self.join_port_at(from, a_end, a_axis);
        let b_port = self.join_port_at(to, b_end, b_axis);
        let routed = self.route(world, cell_m, towns, a_port, b_port);
        let port_join = Join {
            a_end,
            b_end,
            a_port,
            b_port,
            a_axis,
            b_axis,
            path: routed,
        };
        if pair_join {
            if Self::join_is_legal(world, cell_m, &port_join) {
                return port_join;
            }
            let led = Self::lead_join(&port_join);
            if Self::join_is_legal(world, cell_m, &led) {
                return led;
            }
            if let Some(join) = blocked {
                return join;
            }
        }
        Join {
            path: None,
            ..port_join
        }
    }

    fn face_open_station(&mut self, node: u32, dir: DVec2) {
        if self.degree(node) > 0 || dir.length() < 0.5 {
            return;
        }
        let yaw = (dir.y.atan2(dir.x) * 1000.0).round() as i32;
        if let Some(st) = self.doc.stations.iter_mut().find(|s| s.node == node) {
            st.yaw_mrad = wrap_yaw(yaw);
        }
    }

    fn face_open_station_toward(&mut self, node: u32, other: u32) {
        if self.degree(node) > 0 {
            return;
        }
        let d = self.node_pos(other) - self.node_pos(node);
        if d.length() < 1.0 {
            return;
        }
        let yaw = (d.y.atan2(d.x) * 1000.0).round() as i32;
        if let Some(st) = self.doc.stations.iter_mut().find(|s| s.node == node) {
            st.yaw_mrad = wrap_yaw(yaw);
        }
    }

    fn clicked_port(&self, at: DVec2, port: Port) -> bool {
        port.end != 0 && port.pos.distance(at) < SNAP_M
    }

    fn aligned_end(&self, node: u32, chosen: i8, other: u32, explicit: bool) -> i8 {
        if explicit || self.station_on(node).is_none() {
            return chosen;
        }
        let face = self.infer_end_toward(node, other);
        if self.port_open(node, face) || chosen == face {
            face
        } else {
            chosen
        }
    }

    fn infer_end(&self, node: u32, toward: DVec2) -> i8 {
        let Some(_) = self.station_on(node) else {
            return 0;
        };
        if (toward - self.node_pos(node)).dot(self.station_axis(node)) >= 0.0 {
            1
        } else {
            -1
        }
    }

    fn infer_end_toward(&self, node: u32, other: u32) -> i8 {
        self.infer_end(node, self.node_pos(other))
    }

    fn edge_ends(&self, e: &RailEdge) -> (i8, i8) {
        let a = if e.a_end != 0 {
            e.a_end
        } else {
            self.infer_end(e.a, self.node_pos(e.b))
        };
        let b = if e.b_end != 0 {
            e.b_end
        } else {
            self.infer_end(e.b, self.node_pos(e.a))
        };
        (a, b)
    }

    fn connect_pos(&self, node: u32, end: i8) -> DVec2 {
        match (self.station_on(node), end) {
            (Some(st), e) if e != 0 => self.station_end_pos(st, e),
            (Some(st), _) => self.station_end_pos(st, 1),
            _ => self.node_pos(node),
        }
    }

    fn lead_pos(&self, node: u32, end: i8) -> DVec2 {
        let port = self.connect_pos(node, end);
        if end == 0 || self.station_on(node).is_none() {
            return port;
        }
        port + self.station_axis(node) * (end as f64) * 48.0
    }

    fn laid_path(
        &self,
        from: u32,
        from_end: i8,
        to: u32,
        to_end: i8,
        handles: &[[i32; 2]],
        auto: bool,
        world: &World,
        cell_m: f64,
        towns: &[Settlement],
    ) -> Vec<DVec2> {
        let join = self.resolve_join(from, from_end, to, to_end, world, cell_m, towns);
        if auto || handles.is_empty() {
            if let Some(path) = join.path.clone() {
                return path;
            }
            if let Some(path) = self.route(world, cell_m, towns, join.a_port, join.b_port) {
                return path;
            }
        }
        let ah = if join.a_end == 0 || self.station_on(from).is_none() {
            join.a_port
        } else {
            join.a_port + join.a_axis * 48.0
        };
        let bh = if join.b_end == 0 || self.station_on(to).is_none() {
            join.b_port
        } else {
            join.b_port + join.b_axis * 48.0
        };
        let mut h = vec![join.a_port];
        if ah.distance(join.a_port) > 1.0 {
            h.push(ah);
        }
        h.extend(handles.iter().copied().map(mm_pos));
        if bh.distance(join.b_port) > 1.0 && h.last().is_none_or(|q| q.distance(bh) > 8.0) {
            h.push(bh);
        }
        h.push(join.b_port);
        railway::spline_centres(&h)
    }

    fn port_open(&self, node: u32, end: i8) -> bool {
        if self.station_on(node).is_some() {
            if end == 0 {
                return false;
            }
            !self.doc.edges.iter().any(|e| {
                let (ae, be) = self.edge_ends(e);
                (e.a == node && ae == end) || (e.b == node && be == end)
            })
        } else {
            self.degree(node) < 2
        }
    }

    fn port_near(&self, at: DVec2) -> Option<Port> {
        let mut best: Option<(f64, Port)> = None;
        for st in &self.doc.stations {
            for end in [-1_i8, 1] {
                let p = self.station_end_pos(st, end);
                let d = p.distance(at);
                if d < SNAP_M && best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((
                        d,
                        Port {
                            node: st.node,
                            end,
                            pos: p,
                        },
                    ));
                }
            }
            if self.on_station(st, at) {
                let end = self.prefer_end(st, at);
                let p = self.station_end_pos(st, end);
                let d = self.node_pos(st.node).distance(at);
                if best.is_none_or(|(bd, _)| d <= bd) {
                    best = Some((
                        d,
                        Port {
                            node: st.node,
                            end,
                            pos: p,
                        },
                    ));
                }
            }
        }
        if let Some((_, port)) = best {
            return Some(port);
        }
        self.doc
            .nodes
            .iter()
            .filter(|n| self.station_on(n.id).is_none() && pos(n).distance(at) < SNAP_M)
            .min_by(|a, b| pos(a).distance(at).total_cmp(&pos(b).distance(at)))
            .map(|n| Port {
                node: n.id,
                end: 0,
                pos: pos(n),
            })
    }

    fn preview_outward(
        &self,
        node: u32,
        world: &World,
        cell_m: f64,
        towns: &[Settlement],
    ) -> Option<DVec2> {
        if self.tool != Tool::Track || !self.draft_handles.is_empty() || !self.open_outward(node) {
            return None;
        }
        let from = self.draft_from?;
        let at = self.hover?;
        let port = self.port_near(at).filter(|p| p.node != from)?;
        if node != from && node != port.node {
            return None;
        }
        let join = self.resolve_join(
            from,
            self.draft_from_end,
            port.node,
            port.end,
            world,
            cell_m,
            towns,
        );
        Some(if node == from {
            join.a_axis
        } else {
            join.b_axis
        })
    }

    fn on_station(&self, st: &RailStation, at: DVec2) -> bool {
        let d = at - self.node_pos(st.node);
        // Preview ports sit a throat out along the join, which may not be the stored
        // heading. The disc covers those ports and a snap past them, so a click on the
        // visible ghost end still finishes the line.
        if d.length() <= st.kind.throat_m() + SNAP_M {
            return true;
        }
        let along = DVec2::new(
            (yaw_rad(st.yaw_mrad) as f64).cos(),
            (yaw_rad(st.yaw_mrad) as f64).sin(),
        );
        d.dot(along).abs() <= st.kind.throat_m() + SNAP_M
            && d.dot(DVec2::new(-along.y, along.x)).abs() <= 40.0
    }

    fn prefer_end(&self, st: &RailStation, at: DVec2) -> i8 {
        let mut ends = [-1_i8, 1];
        ends.sort_by(|a, b| {
            self.station_end_pos(st, *a)
                .distance(at)
                .total_cmp(&self.station_end_pos(st, *b).distance(at))
        });
        ends.into_iter()
            .find(|end| self.port_open(st.node, *end))
            .unwrap_or(ends[0])
    }

    fn edge_points(
        &self,
        e: &RailEdge,
        world: Option<&World>,
        cell_m: f64,
        towns: &[Settlement],
    ) -> Vec<DVec2> {
        let (ae, be) = self.edge_ends(e);
        if let Some(world) = world {
            return self.laid_path(
                e.a,
                ae,
                e.b,
                be,
                &e.handles,
                e.handles.is_empty(),
                world,
                cell_m,
                towns,
            );
        }
        let a = self.connect_pos(e.a, ae);
        let b = self.connect_pos(e.b, be);
        let mut h = vec![a];
        h.extend(e.handles.iter().copied().map(mm_pos));
        h.push(b);
        railway::spline_centres(&h)
    }

    fn edge_dist(&self, e: &RailEdge, at: DVec2) -> f64 {
        let pts = self.edge_points(e, None, 100.0, &[]);
        pts.windows(2)
            .map(|w| dist_seg(at, w[0], w[1]))
            .fold(f64::MAX, f64::min)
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
                let t = ((at - w[0]).dot(w[1] - w[0]) / (w[1] - w[0]).length_squared().max(1e-9))
                    .clamp(0.0, 1.0);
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
            let len = path
                .windows(2)
                .map(|w| w[0].distance(w[1]))
                .sum::<f64>()
                .max(1.0);
            let mut on = Vec::new();
            for st in &self.doc.stations {
                let throat = st.kind.throat_m();
                let s = if st.node == e.a {
                    throat.min(len * 0.5)
                } else if st.node == e.b {
                    (len - throat).max(len * 0.5)
                } else {
                    continue;
                };
                on.push(StationOnLine {
                    s,
                    kind: st.kind,
                    seed: st.id,
                });
            }
            paths.push(path);
            stations.push(on);
            overrides.push(e.overrides.clone());
        }
        let pads = self.pads(world, cell_m);
        Bake {
            paths,
            stations,
            overrides,
            pads,
        }
    }

    pub fn pads(&self, world: &World, cell_m: f64) -> Vec<StationPad> {
        self.doc
            .stations
            .iter()
            .map(|st| {
                let pos = self.node_pos(st.node);
                StationPad {
                    pos,
                    y: view::ground_m(world, cell_m, pos.x, pos.y),
                    yaw: yaw_rad(st.yaw_mrad),
                    kind: st.kind,
                    seed: st.id,
                }
            })
            .collect()
    }

    pub fn preview(&self, world: &World, cell_m: f64) -> Option<StationPad> {
        let Tool::Station(kind) = self.tool else {
            return None;
        };
        let pos = self.hover?;
        Some(StationPad {
            pos,
            y: view::ground_m(world, cell_m, pos.x, pos.y),
            yaw: yaw_rad(self.place_yaw),
            kind,
            seed: 0,
        })
    }

    /// The track the current draft (or dragged handle) would lay.
    pub fn track_preview(
        &self,
        world: &World,
        cell_m: f64,
        towns: &[Settlement],
    ) -> Option<GhostTrack> {
        let path = self.draft_path(world, cell_m, towns)?;
        if path.len() < 2 {
            return None;
        }
        let no_land = self.draft_from.is_some_and(|from| {
            self.draft_handles.is_empty()
                && self.hover.is_some_and(|at| {
                    self.port_near(at).is_some_and(|port| {
                        port.node != from
                            && self
                                .route(world, cell_m, towns, path[0], *path.last().unwrap())
                                .is_none()
                            && self
                                .route(
                                    world,
                                    cell_m,
                                    towns,
                                    self.node_pos(from),
                                    self.node_pos(port.node),
                                )
                                .is_none()
                    })
                })
        });
        let mut line = railway::level_from_world(world, cell_m, path);
        if let Some(Sel::Handle(id, _)) = self.drag {
            if let Some(e) = self.doc.edges.iter().find(|e| e.id == id) {
                railway::apply_place_overrides(&mut line, &e.overrides);
            }
        }
        let illegal = railway::path_illegal(&line, no_land).is_some();
        Some(GhostTrack { line, illegal })
    }

    fn draft_path(&self, world: &World, cell_m: f64, towns: &[Settlement]) -> Option<Vec<DVec2>> {
        if self.tool == Tool::Track {
            let from = self.draft_from?;
            let at = self.hover?;
            if self.draft_handles.is_empty() {
                if let Some(port) = self.port_near(at).filter(|p| p.node != from) {
                    let from_end = self.aligned_end(
                        from,
                        self.draft_from_end,
                        port.node,
                        self.draft_explicit_end,
                    );
                    let to_end =
                        self.aligned_end(port.node, port.end, from, self.clicked_port(at, port));
                    return Some(self.laid_path(
                        from,
                        from_end,
                        port.node,
                        to_end,
                        &[],
                        true,
                        world,
                        cell_m,
                        towns,
                    ));
                }
            }
            let toward = self
                .port_near(at)
                .filter(|p| p.node != from)
                .map(|p| p.node)
                .unwrap_or(from);
            let from_end = if toward != from {
                self.aligned_end(from, self.draft_from_end, toward, self.draft_explicit_end)
            } else {
                self.draft_from_end
            };
            let a = self.connect_pos(from, from_end);
            let ah = self.lead_pos(from, from_end);
            let mut h = vec![a];
            if ah.distance(a) > 1.0 {
                h.push(ah);
            }
            h.extend(self.draft_handles.iter().copied());
            if let Some(port) = self.port_near(at).filter(|p| p.node != from) {
                let to_end =
                    self.aligned_end(port.node, port.end, from, self.clicked_port(at, port));
                let bh = self.lead_pos(port.node, to_end);
                let dest = self.connect_pos(port.node, to_end);
                if bh.distance(dest) > 1.0 {
                    h.push(bh);
                }
                h.push(dest);
            } else {
                h.push(at);
            }
            return Some(railway::spline_centres(&h));
        }
        if matches!(self.tool, Tool::Edit | Tool::Select) {
            if let Some(Sel::Handle(id, k)) = self.drag {
                let e = self.doc.edges.iter().find(|e| e.id == id)?;
                let mut handles = e.handles.clone();
                if let (Some(at), Some(h)) = (self.hover, handles.get_mut(k)) {
                    *h = to_mm(at);
                }
                let (ae, be) = self.edge_ends(e);
                let mut h = vec![self.connect_pos(e.a, ae)];
                h.extend(handles.iter().copied().map(mm_pos));
                h.push(self.connect_pos(e.b, be));
                return Some(railway::spline_centres(&h));
            }
        }
        None
    }

    fn route(
        &self,
        world: &World,
        cell_m: f64,
        towns: &[Settlement],
        from: DVec2,
        to: DVec2,
    ) -> Option<Vec<DVec2>> {
        let key = (to_mm(from), to_mm(to));
        if let Some((a, b, path)) = self.route_mem.borrow().as_ref() {
            if *a == key.0 && *b == key.1 {
                return path.clone();
            }
        }
        let path = railway::route_between(world, cell_m, towns, from, to);
        *self.route_mem.borrow_mut() = Some((key.0, key.1, path.clone()));
        path
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        ui.heading("Railway builder");
        ui.label("Stations and track on this world. Auto railways stay off.");
        ui.separator();
        let mut pick = |ui: &mut egui::Ui, tool: Tool, label: &str| {
            if ui.selectable_label(self.tool == tool, label).clicked() {
                self.tool = tool;
                self.draft_from = None;
                self.draft_from_end = 0;
                self.draft_explicit_end = false;
                self.draft_new_node = false;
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
                if ui
                    .selectable_label(self.tool == Tool::Station(kind), kind.name())
                    .clicked()
                {
                    self.tool = Tool::Station(kind);
                    self.sel = None;
                }
            }
        });
        if matches!(self.tool, Tool::Station(_)) || matches!(self.sel, Some(Sel::Station(_))) {
            ui.horizontal(|ui| {
                ui.label(format!("Heading {}°", self.heading_deg()));
                if ui.button("Rotate [").clicked() {
                    self.rotate(-1);
                }
                if ui.button("Rotate ]").clicked() {
                    self.rotate(1);
                }
            });
            ui.label(" [ and ] turn the station. The ghost shows the heading before you place it.");
        }
        if self.tool == Tool::Track {
            ui.label("Click a station end, optional handles, then the far end. No handles: the surveyor routes it. Enter ends on open ground. Right-click undoes the last point. A red ghost cannot be laid.");
        }
        if self.tool == Tool::Edit {
            ui.label(
                "Click a line to select it, click again to add a handle, drag handles or stations.",
            );
        }
        if self.tool == Tool::Profile {
            ui.horizontal(|ui| {
                ui.label("Way");
                ui.selectable_value(&mut self.way_pick, None, "Auto");
                ui.selectable_value(&mut self.way_pick, Some(Way::Earth), "Earth");
                ui.selectable_value(&mut self.way_pick, Some(Way::Viaduct), "Bridge");
                ui.selectable_value(&mut self.way_pick, Some(Way::Tunnel), "Tunnel");
            });
            ui.add(
                egui::Slider::new(&mut self.level_m, 0.0..=800.0).text("Rail level m (0 = leave)"),
            );
            ui.label("Click two places on the selected line to apply.");
        }
        if !self.notice.is_empty() {
            ui.colored_label(egui::Color32::from_rgb(225, 180, 80), &self.notice);
        }
        ui.separator();
        ui.label(format!(
            "{} stations, {} lines",
            self.doc.stations.len(),
            self.doc.edges.len()
        ));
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
                match std::fs::read_to_string("railway-network.json")
                    .map_err(|e| e.to_string())
                    .and_then(|s| RailDoc::from_json(&s))
                {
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

    pub fn overlay(
        &self,
        painter: &egui::Painter,
        to_screen: impl Fn(DVec2) -> egui::Pos2,
        world: &World,
        cell_m: f64,
        towns: &[Settlement],
    ) {
        let line = egui::Stroke::new(2.0, egui::Color32::from_rgb(230, 210, 140));
        let hot = egui::Stroke::new(3.0, egui::Color32::from_rgb(255, 230, 120));
        for e in &self.doc.edges {
            let pts: Vec<_> = self
                .edge_points(e, Some(world), cell_m, towns)
                .into_iter()
                .map(&to_screen)
                .collect();
            let stroke = if self.sel == Some(Sel::Edge(e.id)) {
                hot
            } else {
                line
            };
            if pts.len() >= 2 {
                painter.add(egui::Shape::line(pts, stroke));
            }
            for (k, h) in e.handles.iter().enumerate() {
                let p = to_screen(mm_pos(*h));
                let on = self.sel == Some(Sel::Handle(e.id, k));
                painter.circle_filled(
                    p,
                    if on { 6.0 } else { 4.0 },
                    egui::Color32::from_rgb(240, 220, 160),
                );
            }
        }
        if let Some(ghost) = self.track_preview(world, cell_m, towns) {
            let pts: Vec<_> = ghost.line.points.iter().copied().map(&to_screen).collect();
            if pts.len() >= 2 {
                let colour = if ghost.illegal {
                    egui::Color32::from_rgb(220, 70, 70)
                } else {
                    egui::Color32::from_rgb(180, 220, 255)
                };
                painter.add(egui::Shape::line(pts, egui::Stroke::new(2.0, colour)));
            }
        }
        for st in &self.doc.stations {
            let at = self.node_pos(st.node);
            let p = to_screen(at);
            let r = match st.kind {
                StationKind::Small => 6.0,
                StationKind::MediumPassenger
                | StationKind::MediumCargo
                | StationKind::MediumHybrid => 8.0,
                StationKind::LargePassenger | StationKind::LargeCargo => 10.0,
            };
            let on = self.sel == Some(Sel::Station(st.id));
            painter.circle_stroke(p, r, egui::Stroke::new(2.0, egui::Color32::WHITE));
            painter.text(
                p + egui::vec2(10.0, -8.0),
                egui::Align2::LEFT_BOTTOM,
                st.kind.name(),
                egui::FontId::proportional(12.0),
                egui::Color32::WHITE,
            );
            let preview = self.preview_outward(st.node, world, cell_m, towns);
            let yaw = preview
                .map(|d| d.y.atan2(d.x) as f32)
                .unwrap_or_else(|| yaw_rad(st.yaw_mrad));
            draw_heading(painter, &to_screen, at, yaw, st.kind.platform_m(), on);
            for end in [-1_i8, 1] {
                let port_at = preview
                    .map(|d| at + d * (end as f64) * st.kind.throat_m())
                    .unwrap_or_else(|| self.station_end_pos(st, end));
                let port = to_screen(port_at);
                let open = self.port_open(st.node, end);
                let colour = if open {
                    egui::Color32::from_rgb(180, 220, 255)
                } else {
                    egui::Color32::from_rgb(230, 210, 140)
                };
                painter.circle_stroke(port, 5.0, egui::Stroke::new(2.0, colour));
            }
        }
        if let (Tool::Station(kind), Some(at)) = (self.tool, self.hover) {
            painter.circle_stroke(
                to_screen(at),
                8.0,
                egui::Stroke::new(1.5, egui::Color32::from_rgb(180, 220, 255)),
            );
            draw_heading(
                painter,
                &to_screen,
                at,
                yaw_rad(self.place_yaw),
                kind.platform_m(),
                true,
            );
            let along = DVec2::new(
                (yaw_rad(self.place_yaw) as f64).cos(),
                (yaw_rad(self.place_yaw) as f64).sin(),
            );
            for sign in [-1.0, 1.0] {
                painter.circle_stroke(
                    to_screen(at + along * sign * kind.throat_m()),
                    5.0,
                    egui::Stroke::new(2.0, egui::Color32::from_rgb(180, 220, 255)),
                );
            }
        }
    }
}

fn draw_heading(
    painter: &egui::Painter,
    to_screen: &impl Fn(DVec2) -> egui::Pos2,
    at: DVec2,
    yaw: f32,
    plat: f64,
    hot: bool,
) {
    let along = DVec2::new((yaw as f64).cos(), (yaw as f64).sin());
    let across = DVec2::new(-along.y, along.x);
    let half = plat * 0.5;
    let a = to_screen(at - along * half);
    let b = to_screen(at + along * half);
    let colour = if hot {
        egui::Color32::from_rgb(180, 220, 255)
    } else {
        egui::Color32::from_rgb(230, 210, 140)
    };
    painter.line_segment([a, b], egui::Stroke::new(2.0, colour));
    let tip = to_screen(at + along * (half + 10.0));
    let left = to_screen(at + along * (half - 4.0) + across * 6.0);
    let right = to_screen(at + along * (half - 4.0) - across * 6.0);
    painter.add(egui::Shape::convex_polygon(
        vec![tip, left, right],
        colour,
        egui::Stroke::NONE,
    ));
    let house = to_screen(at + across * 15.5);
    painter.circle_filled(house, 3.0, colour);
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

fn wrap_yaw(mrad: i32) -> i32 {
    let tau = (std::f64::consts::TAU * 1000.0).round() as i32;
    mrad.rem_euclid(tau)
}

fn yaw_rad(mrad: i32) -> f32 {
    mrad as f32 / 1000.0
}

fn yaw_deg(mrad: i32) -> i32 {
    ((yaw_rad(mrad).to_degrees().rem_euclid(360.0)).round() as i32) % 360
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
        doc.nodes.push(RailNode {
            id: 1,
            x_mm: 1_000_000,
            z_mm: 2_000_000,
        });
        doc.nodes.push(RailNode {
            id: 2,
            x_mm: 1_400_000,
            z_mm: 2_000_000,
        });
        doc.stations.push(RailStation {
            id: 3,
            node: 1,
            kind: StationKind::MediumHybrid,
            yaw_mrad: 0,
        });
        doc.edges.push(RailEdge {
            id: 4,
            a: 1,
            b: 2,
            handles: vec![[1_200_000, 2_050_000]],
            overrides: vec![],
            a_end: 1,
            b_end: 0,
        });
        let back = RailDoc::from_json(&doc.to_json()).unwrap();
        assert_eq!(doc, back);
    }

    #[test]
    fn a_spline_keeps_the_sixteen_metre_step() {
        let h = [
            DVec2::new(0.0, 0.0),
            DVec2::new(80.0, 40.0),
            DVec2::new(200.0, 10.0),
        ];
        let p = railway::spline_centres(&h);
        assert!(p.len() >= 2);
        assert!(p[0].distance(h[0]) < 0.05);
        assert!(p.last().unwrap().distance(*h.last().unwrap()) < 0.05);
        for w in p.windows(2) {
            assert!(
                (w[0].distance(w[1]) - railway::STEP_M).abs() < 1.5,
                "{}",
                w[0].distance(w[1])
            );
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

    #[test]
    fn rotating_a_selected_station_changes_its_heading() {
        let mut play = RailPlay::new("frontier".into(), 7, 0);
        play.doc.nodes.push(RailNode {
            id: 1,
            x_mm: 0,
            z_mm: 0,
        });
        play.doc.stations.push(RailStation {
            id: 2,
            node: 1,
            kind: StationKind::Small,
            yaw_mrad: 0,
        });
        play.sel = Some(Sel::Station(2));
        play.rotate(1);
        assert_eq!(play.doc.stations[0].yaw_mrad, YAW_STEP_MRAD);
        assert!(play.dirty);
        play.tool = Tool::Station(StationKind::Small);
        play.hover = Some(DVec2::new(400.0, 400.0));
        play.rotate(1);
        assert_eq!(play.place_yaw, YAW_STEP_MRAD * 2);
        assert_eq!(play.doc.stations[0].yaw_mrad, YAW_STEP_MRAD);
        play.hover = Some(DVec2::ZERO);
        play.rotate(1);
        assert_eq!(play.doc.stations[0].yaw_mrad, YAW_STEP_MRAD * 2);
    }

    #[test]
    fn a_placed_station_keeps_the_heading_it_was_given() {
        let mut play = RailPlay::new("frontier".into(), 7, 0);
        play.place_yaw = 1571;
        play.place_station(DVec2::new(100.0, 200.0), StationKind::MediumPassenger);
        assert_eq!(play.doc.stations[0].yaw_mrad, 1571);
        assert!(play.dirty);
    }

    #[test]
    fn station_ports_sit_at_both_ends() {
        let mut play = RailPlay::new("frontier".into(), 7, 0);
        play.place_yaw = 0;
        play.place_station(DVec2::ZERO, StationKind::MediumPassenger);
        let st = &play.doc.stations[0];
        let throat = StationKind::MediumPassenger.throat_m();
        assert!((play.station_end_pos(st, 1) - DVec2::new(throat, 0.0)).length() < 1e-6);
        assert!((play.station_end_pos(st, -1) - DVec2::new(-throat, 0.0)).length() < 1e-6);
        let port = play.port_near(DVec2::new(throat, 0.0)).unwrap();
        assert_eq!(port.end, 1);
        play.doc.edges.push(RailEdge {
            id: 9,
            a: st.node,
            b: 99,
            handles: vec![],
            overrides: vec![],
            a_end: 1,
            b_end: 0,
        });
        let pts = play.edge_points(&play.doc.edges[0], None, 100.0, &[]);
        assert!(
            pts[0].distance(DVec2::new(throat, 0.0)) < 0.05
                || pts.last().unwrap().distance(DVec2::new(throat, 0.0)) < 0.05
        );
    }

    #[test]
    fn right_click_undoes_the_last_track_point() {
        let mut play = RailPlay::new("frontier".into(), 7, 0);
        play.tool = Tool::Track;
        let from = play.add_node(DVec2::new(10.0, 20.0));
        play.draft_from = Some(from);
        play.draft_new_node = true;
        play.draft_handles.push(DVec2::new(40.0, 20.0));
        play.draft_handles.push(DVec2::new(80.0, 40.0));
        assert!(play.undo_draft());
        assert_eq!(play.draft_handles, vec![DVec2::new(40.0, 20.0)]);
        assert!(play.undo_draft());
        assert!(play.draft_handles.is_empty());
        assert_eq!(play.draft_from, Some(from));
        assert!(play.undo_draft());
        assert!(play.draft_from.is_none());
        assert!(play.doc.nodes.is_empty());
        assert!(!play.undo_draft());
    }

    #[test]
    fn track_joins_a_second_station_at_its_end() {
        let world = crate::world::generate("frontier", 7, 6, 0, &crate::world::Shape::default())
            .expect("world");
        let cell_m = 100.0;
        let land = |x: f64, z: f64| {
            let t = &world.terrain;
            t.index((x / cell_m).floor() as i64, (z / cell_m).floor() as i64)
                .is_some_and(|i| t.is_land(i))
        };
        let mut spots = Vec::new();
        'z: for z in (800..4000).step_by(200) {
            for x in (800..4000).step_by(200) {
                if land(x as f64, z as f64) {
                    spots.push(DVec2::new(x as f64, z as f64));
                    if spots.len() == 2 && spots[0].distance(spots[1]) > 400.0 {
                        break 'z;
                    }
                    if spots.len() == 2 {
                        spots.pop();
                    }
                }
            }
        }
        assert_eq!(spots.len(), 2, "need two land spots");
        let mut play = RailPlay::new("frontier".into(), 7, 0);
        play.tool = Tool::Station(StationKind::MediumPassenger);
        play.hover = Some(spots[0]);
        play.click(&world, cell_m, &[]);
        play.hover = Some(spots[1]);
        play.click(&world, cell_m, &[]);
        play.tool = Tool::Track;
        play.hover = Some(spots[0]);
        play.click(&world, cell_m, &[]);
        play.hover = Some(spots[1]);
        play.click(&world, cell_m, &[]);
        assert_eq!(play.doc.edges.len(), 1, "notice={}", play.notice);
        let path = play.bake(&world, cell_m, &[]).paths.remove(0);
        let e = &play.doc.edges[0];
        let a = play.connect_pos(e.a, e.a_end);
        let b = play.connect_pos(e.b, e.b_end);
        assert!(
            path[0].distance(a) < 1.0 || path[0].distance(b) < 1.0,
            "start {:?} not at a port",
            path[0]
        );
        let last = *path.last().unwrap();
        assert!(
            last.distance(a) < 1.0 || last.distance(b) < 1.0,
            "end {last:?} not at a port; a={a:?} b={b:?}"
        );
        let resampled = railway::level_from_world(&world, cell_m, path);
        assert!(resampled.points[0].distance(a) < 1.0 || resampled.points[0].distance(b) < 1.0);
        let drawn_end = *resampled.points.last().unwrap();
        assert!(drawn_end.distance(a) < 1.0 || drawn_end.distance(b) < 1.0);
    }

    #[test]
    fn joining_a_second_station_shows_a_legal_preview() {
        let world = crate::world::generate("frontier", 7, 6, 0, &crate::world::Shape::default())
            .expect("world");
        let cell_m = 100.0;
        let land = |x: f64, z: f64| {
            world
                .terrain
                .index((x / cell_m).floor() as i64, (z / cell_m).floor() as i64)
                .is_some_and(|i| world.terrain.is_land(i))
        };
        let mut pairs = Vec::new();
        'z: for z in (800..4000).step_by(200) {
            for x in (800..4000).step_by(200) {
                if !land(x as f64, z as f64) {
                    continue;
                }
                for (dx, dz) in [(240, 0), (0, 240), (400, 0), (0, 400), (320, 320)] {
                    let (x2, z2) = (x + dx, z + dz);
                    if land(x2 as f64, z2 as f64) {
                        pairs.push((
                            DVec2::new(x as f64, z as f64),
                            DVec2::new(x2 as f64, z2 as f64),
                        ));
                        if pairs.len() == 8 {
                            break 'z;
                        }
                    }
                }
            }
        }
        assert!(pairs.len() >= 4, "need land station pairs");
        for (i, (a, b)) in pairs.iter().copied().enumerate() {
            let mut play = RailPlay::new("frontier".into(), 7, 0);
            play.tool = Tool::Station(StationKind::MediumPassenger);
            play.hover = Some(a);
            play.click(&world, cell_m, &[]);
            play.hover = Some(b);
            play.click(&world, cell_m, &[]);
            play.tool = Tool::Track;
            play.hover = Some(a);
            play.click(&world, cell_m, &[]);
            play.hover = Some(b);
            let ghost = play
                .track_preview(&world, cell_m, &[])
                .expect("join preview");
            assert!(
                !ghost.illegal,
                "join {a:?}->{b:?} blocked: {:?}",
                railway::path_illegal(&ghost.line, false)
            );
            if i == 0 {
                play.click(&world, cell_m, &[]);
                assert_eq!(play.doc.edges.len(), 1, "notice={}", play.notice);
            }
        }
    }

    #[test]
    fn clicking_the_ghost_end_joins_a_turned_station() {
        let world = crate::world::generate("frontier", 7, 6, 0, &crate::world::Shape::default())
            .expect("world");
        let cell_m = 100.0;
        let land = |x: f64, z: f64| {
            world
                .terrain
                .index((x / cell_m).floor() as i64, (z / cell_m).floor() as i64)
                .is_some_and(|i| world.terrain.is_land(i))
        };
        let mut found = None;
        'z: for z in (800..4000).step_by(200) {
            for x in (800..4000).step_by(200) {
                if !land(x as f64, z as f64) {
                    continue;
                }
                for dz in [400, 600, 800] {
                    for dx in [-200, 0, 200] {
                        let (x2, z2) = (x + dx, z + dz);
                        if land(x2 as f64, z2 as f64) {
                            found = Some((
                                DVec2::new(x as f64, z as f64),
                                DVec2::new(x2 as f64, z2 as f64),
                            ));
                            break 'z;
                        }
                    }
                }
            }
        }
        let (a, b) = found.expect("offset land");
        let mut play = RailPlay::new("frontier".into(), 7, 0);
        play.tool = Tool::Station(StationKind::MediumPassenger);
        play.hover = Some(a);
        play.click(&world, cell_m, &[]);
        play.hover = Some(b);
        play.click(&world, cell_m, &[]);
        play.tool = Tool::Track;
        play.hover = Some(a);
        play.click(&world, cell_m, &[]);
        play.hover = Some(b);
        let ghost = play.track_preview(&world, cell_m, &[]).expect("ghost");
        assert!(!ghost.illegal, "preview should be a legal join");
        let ghost_end = *ghost.line.points.last().unwrap();
        play.hover = Some(ghost_end);
        play.click(&world, cell_m, &[]);
        assert_eq!(play.doc.edges.len(), 1, "notice={}", play.notice);
        assert!(play.draft_handles.is_empty());
    }

    #[test]
    fn clicking_beside_the_preview_port_joins_the_station() {
        let world = crate::world::generate("frontier", 7, 6, 0, &crate::world::Shape::default())
            .expect("world");
        let cell_m = 100.0;
        let land = |x: f64, z: f64| {
            world
                .terrain
                .index((x / cell_m).floor() as i64, (z / cell_m).floor() as i64)
                .is_some_and(|i| world.terrain.is_land(i))
        };
        let mut found = None;
        'z: for z in (800..4000).step_by(200) {
            for x in (800..4000).step_by(200) {
                if !land(x as f64, z as f64) {
                    continue;
                }
                for dz in [400, 600, 800] {
                    let (x2, z2) = (x, z + dz);
                    if land(x2 as f64, z2 as f64) {
                        found = Some((
                            DVec2::new(x as f64, z as f64),
                            DVec2::new(x2 as f64, z2 as f64),
                        ));
                        break 'z;
                    }
                }
            }
        }
        let (a, b) = found.expect("north-south land");
        let mut play = RailPlay::new("frontier".into(), 7, 0);
        play.tool = Tool::Station(StationKind::MediumPassenger);
        play.hover = Some(a);
        play.click(&world, cell_m, &[]);
        play.hover = Some(b);
        play.click(&world, cell_m, &[]);
        play.tool = Tool::Track;
        play.hover = Some(a);
        play.click(&world, cell_m, &[]);
        play.hover = Some(b);
        let ghost = play.track_preview(&world, cell_m, &[]).expect("ghost");
        assert!(!ghost.illegal, "preview should be a legal join");
        let join = play.resolve_join(
            play.doc.stations[0].node,
            play.draft_from_end,
            play.doc.stations[1].node,
            1,
            &world,
            cell_m,
            &[],
        );
        let preview_port = b + join.b_axis * StationKind::MediumPassenger.throat_m();
        let ghost_end = *ghost.line.points.last().unwrap();
        for at in [
            b,
            ghost_end,
            preview_port,
            preview_port + join.b_axis * 24.0,
            preview_port - join.b_axis * 24.0,
            b + DVec2::new(20.0, -15.0),
        ] {
            let mut p2 = RailPlay::new("frontier".into(), 7, 0);
            p2.tool = Tool::Station(StationKind::MediumPassenger);
            p2.hover = Some(a);
            p2.click(&world, cell_m, &[]);
            p2.hover = Some(b);
            p2.click(&world, cell_m, &[]);
            p2.tool = Tool::Track;
            p2.hover = Some(a);
            p2.click(&world, cell_m, &[]);
            p2.hover = Some(b);
            let _ = p2.track_preview(&world, cell_m, &[]);
            p2.hover = Some(at);
            p2.click(&world, cell_m, &[]);
            assert_eq!(
                p2.doc.edges.len(),
                1,
                "click {at:?} should join; notice={} handles={}",
                p2.notice,
                p2.draft_handles.len()
            );
            assert!(p2.draft_handles.is_empty());
        }
    }

    #[test]
    fn a_tight_kink_is_an_illegal_curve() {
        let kink: Vec<_> = (0..8)
            .map(|i| DVec2::new(i as f64 * 16.0, 0.0))
            .chain((1..8).map(|i| DVec2::new(7.0 * 16.0, i as f64 * 16.0)))
            .collect();
        assert!(railway::tightest_radius(&kink) < railway::MIN_RADIUS_M);
        let gentle: Vec<_> = (0..20).map(|i| DVec2::new(i as f64 * 16.0, 0.0)).collect();
        assert!(railway::tightest_radius(&gentle) >= railway::MIN_RADIUS_M);
    }
}
