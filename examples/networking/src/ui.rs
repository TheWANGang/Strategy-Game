use std::cell::{RefCell, RefMut};
use std::collections::{BTreeMap, VecDeque};

use futures_channel::mpsc::UnboundedSender;
use mesh::{PeerId, PeerStatus, PeerTopology};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{
    Document, Element, Event, HtmlButtonElement, HtmlInputElement, HtmlSelectElement,
    UrlSearchParams,
};

use crate::Command;
use crate::demo_action::DemoAction;

const SVG_NS: &str = "http://www.w3.org/2000/svg";
const MAX_LOG_ENTRIES: usize = 80;

type EventHandler = Closure<dyn FnMut(Event)>;

thread_local! {
    static HANDLERS: RefCell<Vec<EventHandler>> = RefCell::new(Vec::new());
}

pub(crate) enum GameControls {
    Disabled,
    StartGame,
    Vote,
    ActiveTurn,
}

pub(crate) struct GameView<'a> {
    pub(crate) leadership: &'a str,
    pub(crate) candidate: &'a str,
    pub(crate) aliases: &'a BTreeMap<PeerId, String>,
    pub(crate) candidates: &'a [PeerId],
    pub(crate) selected_candidate: Option<PeerId>,
    pub(crate) can_select_candidate: bool,
    pub(crate) can_nominate_self: bool,
    pub(crate) election_grace: &'a str,
    pub(crate) roster: &'a str,
    pub(crate) turn: &'a str,
    pub(crate) admission: &'a str,
    pub(crate) controls: GameControls,
    pub(crate) can_approve_admission: bool,
    pub(crate) ready_label: &'a str,
    pub(crate) actions: &'a [String],
}

pub(crate) struct GameActionTurn {
    pub(crate) heading: String,
    pub(crate) actions: Vec<String>,
}

pub(crate) struct Ui {
    document: Document,
    logs: RefCell<VecDeque<String>>,
}

impl Ui {
    pub(crate) fn new() -> Result<Self, wasm_bindgen::JsValue> {
        let document = web_sys::window()
            .ok_or_else(|| wasm_bindgen::JsValue::from_str("browser window is unavailable"))?
            .document()
            .ok_or_else(|| wasm_bindgen::JsValue::from_str("browser document is unavailable"))?;
        let ui = Self {
            document,
            logs: RefCell::new(VecDeque::new()),
        };
        ui.initialize_connection_fields()?;
        Ok(ui)
    }

    pub(crate) fn bind(
        &self,
        sender: UnboundedSender<Command>,
    ) -> Result<(), wasm_bindgen::JsValue> {
        bind_connection_query_sync(&self.document)?;
        bind_click(&self.document, "connect", sender.clone(), |document| {
            let signaling_url = input_value(document, "signaling-url")
                .ok_or_else(|| "Signaling URL is missing.".to_owned())?;
            let room_id = input_value(document, "room-id")
                .ok_or_else(|| "Room name is missing.".to_owned())?;
            if signaling_url.is_empty() || room_id.is_empty() {
                return Err("Enter both a signaling URL and room name.".to_owned());
            }
            Ok(Some(Command::Connect {
                signaling_url,
                room_id,
            }))
        })?;
        bind_click(&self.document, "disconnect", sender.clone(), |_| {
            Ok(Some(Command::Disconnect))
        })?;
        bind_click(&self.document, "save-alias", sender.clone(), |document| {
            let alias = input_value(document, "player-alias")
                .ok_or_else(|| "Player alias field is missing.".to_owned())?;
            Ok(Some(Command::SetAlias(alias)))
        })?;
        bind_click(&self.document, "start-game", sender.clone(), |_| {
            Ok(Some(Command::StartGame))
        })?;
        bind_click(&self.document, "start-election", sender.clone(), |_| {
            Ok(Some(Command::NominateSelf))
        })?;
        bind_click(&self.document, "vote", sender.clone(), |document| {
            Ok(Some(Command::Vote(select_value(
                document,
                "election-candidate",
            )?)))
        })?;
        bind_change(
            &self.document,
            "election-candidate",
            sender.clone(),
            |document| {
                let candidate = select_value(document, "election-candidate")?;
                Ok(Some(Command::SelectElectionCandidate(candidate)))
            },
        )?;
        bind_click(&self.document, "approve-admission", sender.clone(), |_| {
            Ok(Some(Command::ApproveAdmission))
        })?;
        bind_click(&self.document, "add-action", sender.clone(), |document| {
            Ok(Some(Command::AddAction(action_from_form(document)?)))
        })?;
        bind_click(&self.document, "ready", sender, |_| {
            Ok(Some(Command::ToggleReady))
        })?;
        Ok(())
    }

    pub(crate) fn set_local_peer(&self, slot: &str, peer: PeerId, alias: &str) {
        set_text(
            &self.document,
            "local-peer",
            &format!("{alias} · {slot} · {peer}"),
        );
    }

    pub(crate) fn set_alias_input(&self, alias: &str) {
        if let Some(input) = self
            .document
            .get_element_by_id("player-alias")
            .and_then(|element| element.dyn_into::<HtmlInputElement>().ok())
        {
            input.set_value(alias);
        }
    }

    pub(crate) fn set_connection(&self, connected: bool, message: &str) {
        set_text(&self.document, "connection-state", message);
        if let Some(status) = self.document.get_element_by_id("connection-state") {
            let state_class = if connected {
                "is-connected"
            } else if message.starts_with("Connecting") {
                "is-connecting"
            } else {
                "is-disconnected"
            };
            status.set_class_name(&format!("connection-status {state_class}"));
        }
        set_button_disabled(
            &self.document,
            "connect",
            connected || message.starts_with("Connecting"),
        );
        set_button_disabled(&self.document, "disconnect", !connected);
        set_button_disabled(&self.document, "start-game", !connected);
    }

    pub(crate) fn set_error(&self, message: &str) {
        set_text(&self.document, "error", message);
    }

    pub(crate) fn clear_error(&self) {
        set_text(&self.document, "error", "");
    }

    pub(crate) fn log(&self, message: impl Into<String>) {
        let mut logs = self.logs.borrow_mut();
        logs.push_front(message.into());
        logs.truncate(MAX_LOG_ENTRIES);
        self.render_log(&logs);
    }

    pub(crate) fn render_network(
        &self,
        local_id: PeerId,
        peers: &BTreeMap<PeerId, PeerStatus>,
        aliases: &BTreeMap<PeerId, String>,
        edges: &[(PeerId, PeerId)],
        routes: &BTreeMap<PeerId, Vec<PeerId>>,
        topology: &[PeerTopology],
    ) -> Result<(), wasm_bindgen::JsValue> {
        let mut nodes: Vec<PeerId> = peers.keys().copied().collect();
        for &(from, to) in edges {
            if !nodes.contains(&from) {
                nodes.push(from);
            }
            if !nodes.contains(&to) {
                nodes.push(to);
            }
        }
        for snapshot in topology {
            nodes.push(snapshot.peer_id);
            nodes.extend(snapshot.neighbors.iter().copied());
            nodes.extend(snapshot.reachable_peers.iter().copied());
        }
        if !nodes.contains(&local_id) {
            nodes.push(local_id);
        }
        nodes.sort();
        nodes.dedup();

        let count = nodes.len();
        let positions: BTreeMap<PeerId, (f64, f64)> = nodes
            .iter()
            .enumerate()
            .map(|(index, peer)| {
                let angle_index = f64::from(u32::try_from(index).unwrap_or(u32::MAX));
                let node_count = f64::from(u32::try_from(count.max(1)).unwrap_or(u32::MAX));
                let angle =
                    std::f64::consts::TAU * angle_index / node_count - std::f64::consts::FRAC_PI_2;
                let radius = if count < 2 { 0.0 } else { 110.0 };
                (
                    *peer,
                    (380.0 + angle.cos() * radius, 160.0 + angle.sin() * radius),
                )
            })
            .collect();

        let svg = self.element("topology")?;
        svg.set_inner_html("");
        self.render_edges(&svg, local_id, peers, edges, topology, &positions)?;
        self.render_routes(&svg, routes, &positions)?;
        self.render_nodes(&svg, local_id, &nodes, &positions, aliases)?;
        self.render_peer_list(peers, routes, topology, aliases)?;
        set_text(
            &self.document,
            "peer-count",
            &format!("{} peers", peers.len()),
        );
        Ok(())
    }

    fn render_edges(
        &self,
        svg: &Element,
        local_id: PeerId,
        peers: &BTreeMap<PeerId, PeerStatus>,
        edges: &[(PeerId, PeerId)],
        topology: &[PeerTopology],
        positions: &BTreeMap<PeerId, (f64, f64)>,
    ) -> Result<(), wasm_bindgen::JsValue> {
        let direct_edges: std::collections::BTreeSet<(PeerId, PeerId)> =
            edges.iter().map(|(a, b)| ordered(*a, *b)).collect();
        for &(from, to) in edges {
            let direct = if from == local_id {
                peers.get(&to) == Some(&PeerStatus::Direct)
            } else if to == local_id {
                peers.get(&from) == Some(&PeerStatus::Direct)
            } else {
                false
            };
            self.append_line(
                svg,
                positions,
                from,
                to,
                if direct { "edge-direct" } else { "edge-known" },
            )?;
        }
        let mut reported = std::collections::BTreeSet::new();
        let mut stale = std::collections::BTreeSet::new();
        for snapshot in topology {
            let target = if snapshot.stale {
                &mut stale
            } else {
                &mut reported
            };
            for peer in snapshot
                .neighbors
                .iter()
                .chain(snapshot.reachable_peers.iter())
            {
                let edge = ordered(snapshot.peer_id, *peer);
                if !direct_edges.contains(&edge) {
                    target.insert(edge);
                }
            }
        }
        for (from, to) in reported.iter().copied() {
            self.append_line(svg, positions, from, to, "edge-reachable")?;
        }
        for (from, to) in stale.iter().copied() {
            if !reported.contains(&(from, to)) {
                self.append_line(svg, positions, from, to, "edge-stale")?;
            }
        }
        Ok(())
    }

    fn render_routes(
        &self,
        svg: &Element,
        routes: &BTreeMap<PeerId, Vec<PeerId>>,
        positions: &BTreeMap<PeerId, (f64, f64)>,
    ) -> Result<(), wasm_bindgen::JsValue> {
        for path in routes.values() {
            for hop in path.windows(2) {
                self.append_line(svg, positions, hop[0], hop[1], "edge-relay")?;
            }
        }
        Ok(())
    }

    fn render_nodes(
        &self,
        svg: &Element,
        local_id: PeerId,
        nodes: &[PeerId],
        positions: &BTreeMap<PeerId, (f64, f64)>,
        aliases: &BTreeMap<PeerId, String>,
    ) -> Result<(), wasm_bindgen::JsValue> {
        for peer in nodes {
            let Some(&(x, y)) = positions.get(peer) else {
                continue;
            };
            let circle = self.svg_element("circle")?;
            circle.set_attribute("cx", &format!("{x:.1}"))?;
            circle.set_attribute("cy", &format!("{y:.1}"))?;
            circle.set_attribute("r", "30")?;
            circle.set_attribute(
                "class",
                if *peer == local_id {
                    "node-circle node-local"
                } else {
                    "node-circle"
                },
            )?;
            let name = aliases
                .get(peer)
                .map_or_else(|| short_id(*peer), Clone::clone);
            let title = self.svg_element("title")?;
            title.set_text_content(Some(&format!("{name} · {peer}")));
            circle.append_child(&title)?;
            svg.append_child(&circle)?;

            let label = self.svg_element("text")?;
            label.set_attribute("x", &format!("{x:.1}"))?;
            label.set_attribute("y", &format!("{:.1}", y + 4.0))?;
            label.set_attribute("class", "node-text")?;
            let text = if aliases.contains_key(peer) {
                abbreviated_name(&name)
            } else if *peer == local_id {
                "You".to_owned()
            } else {
                short_id(*peer)
            };
            label.set_text_content(Some(&text));
            svg.append_child(&label)?;
        }
        Ok(())
    }

    fn render_peer_list(
        &self,
        peers: &BTreeMap<PeerId, PeerStatus>,
        routes: &BTreeMap<PeerId, Vec<PeerId>>,
        topology: &[PeerTopology],
        aliases: &BTreeMap<PeerId, String>,
    ) -> Result<(), wasm_bindgen::JsValue> {
        let peer_list = self.element("peer-list")?;
        peer_list.set_inner_html("");
        let snapshots: BTreeMap<PeerId, &PeerTopology> =
            topology.iter().map(|item| (item.peer_id, item)).collect();
        for (peer, status) in peers {
            let chip = self.document.create_element("span")?;
            let class = match status {
                PeerStatus::Direct => "peer-chip peer-direct",
                PeerStatus::Relayed => "peer-chip peer-relayed",
                _ => "peer-chip",
            };
            chip.set_attribute("class", class)?;
            let route = routes.get(peer).and_then(|path| path.get(1)).copied();
            let detail = route.map_or_else(
                || format!("{status:?}"),
                |via| format!("Relayed via {}", display_peer(via, aliases)),
            );
            let topology_detail = snapshots.get(peer).map_or_else(String::new, |snapshot| {
                if snapshot.stale {
                    " · topology stale".to_owned()
                } else {
                    format!(
                        " · rev {} · reports {} reachable",
                        snapshot.revision,
                        snapshot.reachable_peers.len()
                    )
                }
            });
            let player = display_peer(*peer, aliases);
            chip.set_text_content(Some(&format!(
                "{player} · {} · {detail}{topology_detail}",
                short_id(*peer),
            )));
            peer_list.append_child(&chip)?;
        }
        Ok(())
    }

    fn append_line(
        &self,
        svg: &Element,
        positions: &BTreeMap<PeerId, (f64, f64)>,
        from: PeerId,
        to: PeerId,
        class: &str,
    ) -> Result<(), wasm_bindgen::JsValue> {
        let Some(&(x1, y1)) = positions.get(&from) else {
            return Ok(());
        };
        let Some(&(x2, y2)) = positions.get(&to) else {
            return Ok(());
        };
        let line = self.svg_element("line")?;
        line.set_attribute("x1", &format!("{x1:.1}"))?;
        line.set_attribute("y1", &format!("{y1:.1}"))?;
        line.set_attribute("x2", &format!("{x2:.1}"))?;
        line.set_attribute("y2", &format!("{y2:.1}"))?;
        line.set_attribute("class", class)?;
        svg.append_child(&line)?;
        Ok(())
    }

    pub(crate) fn render_game(&self, view: &GameView<'_>) -> Result<(), wasm_bindgen::JsValue> {
        set_text(&self.document, "leadership-state", view.leadership);
        set_text(&self.document, "candidate-state", view.candidate);
        set_text(&self.document, "election-grace", view.election_grace);
        set_text(&self.document, "roster-state", view.roster);
        set_text(&self.document, "turn-state", view.turn);
        set_text(&self.document, "admission-state", view.admission);
        set_text(&self.document, "ready", view.ready_label);
        let candidate_select = self
            .element("election-candidate")?
            .dyn_into::<HtmlSelectElement>()?;
        candidate_select.set_inner_html("");
        for candidate in view.candidates {
            let option = self.document.create_element("option")?;
            let value = candidate.to_string();
            option.set_attribute("value", &value)?;
            option.set_text_content(Some(&format!(
                "{} · {}",
                display_peer(*candidate, view.aliases),
                short_id(*candidate)
            )));
            candidate_select.append_child(&option)?;
        }
        if let Some(selected) = view.selected_candidate {
            candidate_select.set_value(&selected.to_string());
        }
        candidate_select.set_disabled(!view.can_select_candidate);
        set_button_disabled(
            &self.document,
            "approve-admission",
            !view.can_approve_admission,
        );
        let (can_start, can_vote, can_act, can_ready) = match view.controls {
            GameControls::Disabled => (false, false, false, false),
            GameControls::StartGame => (true, false, false, false),
            GameControls::Vote => (false, true, false, false),
            GameControls::ActiveTurn => (false, false, true, true),
        };
        set_button_disabled(&self.document, "start-game", !can_start);
        set_button_disabled(&self.document, "start-election", !view.can_nominate_self);
        set_button_disabled(&self.document, "vote", !can_vote);
        set_button_disabled(&self.document, "add-action", !can_act);
        set_button_disabled(&self.document, "ready", !can_ready);

        let list = self.element("action-list")?;
        list.set_inner_html("");
        for action in view.actions {
            let row = self.document.create_element("li")?;
            row.set_text_content(Some(action));
            list.append_child(&row)?;
        }
        Ok(())
    }

    pub(crate) fn render_game_action_log(
        &self,
        turns: &[GameActionTurn],
    ) -> Result<(), wasm_bindgen::JsValue> {
        let log = self.element("game-action-log")?;
        log.set_inner_html("");
        if turns.is_empty() {
            let empty = self.document.create_element("p")?;
            empty.set_class_name("game-action-empty");
            empty.set_text_content(Some("No game actions yet."));
            log.append_child(&empty)?;
            return Ok(());
        }

        for turn in turns {
            let section = self.document.create_element("section")?;
            section.set_class_name("game-action-turn");

            let heading = self.document.create_element("h3")?;
            heading.set_text_content(Some(&turn.heading));
            section.append_child(&heading)?;

            let actions = self.document.create_element("ul")?;
            if turn.actions.is_empty() {
                let empty = self.document.create_element("li")?;
                empty.set_class_name("game-action-empty");
                empty.set_text_content(Some("No actions recorded."));
                actions.append_child(&empty)?;
            } else {
                for action in &turn.actions {
                    let row = self.document.create_element("li")?;
                    row.set_text_content(Some(action));
                    actions.append_child(&row)?;
                }
            }
            section.append_child(&actions)?;
            log.append_child(&section)?;
        }
        Ok(())
    }

    fn render_log(&self, logs: &RefMut<'_, VecDeque<String>>) {
        let Ok(list) = self.element("network-log") else {
            return;
        };
        list.set_inner_html("");
        for message in logs.iter() {
            let Ok(row) = self.document.create_element("li") else {
                continue;
            };
            row.set_text_content(Some(message));
            let _ = list.append_child(&row);
        }
        set_text(
            &self.document,
            "log-count",
            &format!("{} events", logs.len()),
        );
    }

    fn element(&self, id: &str) -> Result<Element, wasm_bindgen::JsValue> {
        self.document
            .get_element_by_id(id)
            .ok_or_else(|| wasm_bindgen::JsValue::from_str(&format!("missing UI element #{id}")))
    }

    fn svg_element(&self, name: &str) -> Result<Element, wasm_bindgen::JsValue> {
        self.document.create_element_ns(Some(SVG_NS), name)
    }

    fn initialize_connection_fields(&self) -> Result<(), wasm_bindgen::JsValue> {
        let window = web_sys::window()
            .ok_or_else(|| wasm_bindgen::JsValue::from_str("browser window is unavailable"))?;
        let params = UrlSearchParams::new_with_str(&window.location().search()?)?;
        for (parameter, input_id) in [("signaling", "signaling-url"), ("room", "room-id")] {
            if let Some(value) = params.get(parameter) {
                let input = self
                    .document
                    .get_element_by_id(input_id)
                    .ok_or_else(|| {
                        wasm_bindgen::JsValue::from_str(&format!("missing input #{input_id}"))
                    })?
                    .dyn_into::<HtmlInputElement>()?;
                input.set_value(&value);
            }
        }
        Ok(())
    }
}

fn bind_connection_query_sync(document: &Document) -> Result<(), wasm_bindgen::JsValue> {
    for id in ["signaling-url", "room-id"] {
        let element = document
            .get_element_by_id(id)
            .ok_or_else(|| wasm_bindgen::JsValue::from_str(&format!("missing input #{id}")))?;
        let document = document.clone();
        let callback = Closure::wrap(Box::new(move |_event: Event| {
            if let Err(error) = update_connection_query(&document) {
                set_text(
                    &document,
                    "error",
                    &format!("Could not update connection URL: {error:?}"),
                );
            }
        }) as Box<dyn FnMut(Event)>);
        element.add_event_listener_with_callback("input", callback.as_ref().unchecked_ref())?;
        HANDLERS.with(|handlers| handlers.borrow_mut().push(callback));
    }
    Ok(())
}

fn update_connection_query(document: &Document) -> Result<(), wasm_bindgen::JsValue> {
    let window = web_sys::window()
        .ok_or_else(|| wasm_bindgen::JsValue::from_str("browser window is unavailable"))?;
    let location = window.location();
    let params = UrlSearchParams::new_with_str(&location.search()?)?;
    for (parameter, input_id) in [("signaling", "signaling-url"), ("room", "room-id")] {
        let value = input_value(document, input_id).ok_or_else(|| {
            wasm_bindgen::JsValue::from_str(&format!("missing input #{input_id}"))
        })?;
        params.set(parameter, &value);
    }
    let query = params
        .to_string()
        .as_string()
        .ok_or_else(|| wasm_bindgen::JsValue::from_str("connection URL query is unavailable"))?;
    let query = if query.is_empty() {
        String::new()
    } else {
        format!("?{query}")
    };
    let url = format!("{}{query}{}", location.pathname()?, location.hash()?);
    window
        .history()?
        .replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&url))
}

fn bind_click(
    document: &Document,
    id: &str,
    sender: UnboundedSender<Command>,
    mut build: impl FnMut(&Document) -> Result<Option<Command>, String> + 'static,
) -> Result<(), wasm_bindgen::JsValue> {
    let element = document
        .get_element_by_id(id)
        .ok_or_else(|| wasm_bindgen::JsValue::from_str(&format!("missing button #{id}")))?;
    let document = document.clone();
    let callback = Closure::wrap(Box::new(move |_event: Event| match build(&document) {
        Ok(Some(command)) => {
            if sender.unbounded_send(command).is_err() {
                set_text(
                    &document,
                    "error",
                    "Networking task is no longer available.",
                );
            } else {
                set_text(&document, "error", "");
            }
        }
        Ok(None) => {}
        Err(error) => set_text(&document, "error", &error),
    }) as Box<dyn FnMut(Event)>);
    element.add_event_listener_with_callback("click", callback.as_ref().unchecked_ref())?;
    HANDLERS.with(|handlers| handlers.borrow_mut().push(callback));
    Ok(())
}

fn bind_change(
    document: &Document,
    id: &str,
    sender: UnboundedSender<Command>,
    mut build: impl FnMut(&Document) -> Result<Option<Command>, String> + 'static,
) -> Result<(), wasm_bindgen::JsValue> {
    let element = document
        .get_element_by_id(id)
        .ok_or_else(|| wasm_bindgen::JsValue::from_str(&format!("missing select #{id}")))?;
    let document = document.clone();
    let callback = Closure::wrap(Box::new(move |_event: Event| match build(&document) {
        Ok(Some(command)) => {
            if sender.unbounded_send(command).is_err() {
                set_text(
                    &document,
                    "error",
                    "Networking task is no longer available.",
                );
            } else {
                set_text(&document, "error", "");
            }
        }
        Ok(None) => {}
        Err(error) => set_text(&document, "error", &error),
    }) as Box<dyn FnMut(Event)>);
    element.add_event_listener_with_callback("change", callback.as_ref().unchecked_ref())?;
    HANDLERS.with(|handlers| handlers.borrow_mut().push(callback));
    Ok(())
}

fn input_value(document: &Document, id: &str) -> Option<String> {
    document
        .get_element_by_id(id)?
        .dyn_into::<HtmlInputElement>()
        .ok()
        .map(|input| input.value().trim().to_owned())
}

fn select_value(document: &Document, id: &str) -> Result<String, String> {
    let value = document
        .get_element_by_id(id)
        .ok_or_else(|| format!("Candidate selector #{id} is missing."))?
        .dyn_into::<HtmlSelectElement>()
        .map_err(|_| "Candidate selector is unavailable.".to_owned())?
        .value();
    if value.is_empty() {
        return Err("Choose a self-nominated candidate.".to_owned());
    }
    Ok(value)
}

fn action_from_form(document: &Document) -> Result<DemoAction, String> {
    let kind = document
        .get_element_by_id("action-kind")
        .ok_or_else(|| "Action type control is missing.".to_owned())?
        .dyn_into::<HtmlSelectElement>()
        .map_err(|_| "Action type control is unavailable.".to_owned())?
        .value();
    let id = input_value(document, "action-id")
        .ok_or_else(|| "Action id is missing.".to_owned())?
        .parse::<u64>()
        .map_err(|_| "Action id must be a non-negative integer.".to_owned())?;
    let location = input_value(document, "action-location")
        .ok_or_else(|| "Action location is missing.".to_owned())?
        .parse::<u64>()
        .map_err(|_| "Location must be a non-negative integer.".to_owned())?;
    Ok(match kind.as_str() {
        "create" => DemoAction::CreateUnit {
            unit_type: u32::try_from(id)
                .map_err(|_| "Unit type must fit in a 32-bit unsigned integer.".to_owned())?,
            at: location,
        },
        "construct" => DemoAction::Construct {
            structure: u32::try_from(id)
                .map_err(|_| "Structure type must fit in a 32-bit unsigned integer.".to_owned())?,
            at: location,
        },
        "move" => DemoAction::MoveUnit {
            unit: id,
            to: location,
        },
        _ => return Err("Choose a supported action type.".to_owned()),
    })
}

fn set_text(document: &Document, id: &str, value: &str) {
    if let Some(element) = document.get_element_by_id(id) {
        element.set_text_content(Some(value));
    }
}

fn set_button_disabled(document: &Document, id: &str, disabled: bool) {
    if let Some(button) = document
        .get_element_by_id(id)
        .and_then(|element| element.dyn_into::<HtmlButtonElement>().ok())
    {
        button.set_disabled(disabled);
    }
}

fn short_id(peer: PeerId) -> String {
    peer.to_string().chars().take(8).collect()
}

fn display_peer(peer: PeerId, aliases: &BTreeMap<PeerId, String>) -> String {
    aliases
        .get(&peer)
        .cloned()
        .unwrap_or_else(|| short_id(peer))
}

fn abbreviated_name(name: &str) -> String {
    let mut chars = name.chars();
    let short: String = chars.by_ref().take(7).collect();
    if chars.next().is_some() {
        format!("{short}…")
    } else {
        short
    }
}

fn ordered(a: PeerId, b: PeerId) -> (PeerId, PeerId) {
    if a < b { (a, b) } else { (b, a) }
}
