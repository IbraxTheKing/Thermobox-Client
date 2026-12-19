//! Lecture de l'arbre des bâtiments — `services/tree.store.ts` :
//! salles, chemins (« Bâtiment A › 1er étage »), bâtiment d'une salle.

use std::collections::HashMap;

use crate::api::models::{Node, RoomKind, Tree};
use crate::colors::RoomState;
use crate::format;

pub struct Index<'a> {
    pub tree: &'a Tree,
    pub by_id: HashMap<i64, &'a Node>,
}

impl<'a> Index<'a> {
    pub fn new(tree: &'a Tree) -> Self {
        Self { tree, by_id: tree.nodes.iter().map(|n| (n.id, n)).collect() }
    }

    pub fn get(&self, id: i64) -> Option<&'a Node> {
        self.by_id.get(&id).copied()
    }

    /// Ancêtres, du plus haut au parent direct.
    pub fn ancestors(&self, id: i64) -> Vec<&'a Node> {
        let mut out = Vec::new();
        let mut cur = self.get(id).and_then(|n| n.parent_id);
        let mut guard = 0;
        while let Some(p) = cur {
            let Some(n) = self.get(p) else { break };
            out.push(n);
            cur = n.parent_id;
            guard += 1;
            if guard > 32 {
                break;
            }
        }
        out.reverse();
        out
    }

    pub fn building_of(&self, id: i64) -> Option<&'a Node> {
        self.ancestors(id).into_iter().find(|n| n.kind == RoomKind::Building)
    }

    pub fn floor_of(&self, id: i64) -> Option<&'a Node> {
        self.ancestors(id).into_iter().find(|n| n.kind == RoomKind::Floor)
    }

    pub fn path_text(&self, id: i64) -> String {
        self.ancestors(id).iter().map(|n| n.name()).collect::<Vec<_>>().join(" › ")
    }

    pub fn children(&self, id: Option<i64>) -> Vec<&'a Node> {
        let mut v: Vec<&Node> = self.tree.nodes.iter().filter(|n| n.parent_id == id).collect();
        v.sort_by(|a, b| kind_rank(a.kind).cmp(&kind_rank(b.kind)).then(format::cmp_names(&a.name(), &b.name())));
        v
    }

    pub fn rooms(&self) -> Vec<&'a Node> {
        self.tree.nodes.iter().filter(|n| n.kind == RoomKind::Room).collect()
    }

    pub fn buildings(&self) -> Vec<&'a Node> {
        let mut v: Vec<&Node> = self.tree.nodes.iter().filter(|n| n.kind == RoomKind::Building).collect();
        v.sort_by(|a, b| format::cmp_names(&a.name(), &b.name()));
        v
    }

    /// Boîtiers rangés nulle part (les admins les voient).
    pub fn unattached_devices(&self) -> usize {
        self.tree.nodes.iter().filter(|n| n.kind == RoomKind::Device && n.parent_id.is_none()).count()
    }

    /// Salles contenues (récursivement) dans un élément.
    pub fn rooms_under(&self, id: i64) -> Vec<&'a Node> {
        let mut out = Vec::new();
        let mut stack = vec![id];
        while let Some(x) = stack.pop() {
            for c in self.tree.nodes.iter().filter(|n| n.parent_id == Some(x)) {
                if c.kind == RoomKind::Room {
                    out.push(c);
                }
                stack.push(c.id);
            }
        }
        out
    }
}

pub fn kind_rank(k: RoomKind) -> u8 {
    match k {
        RoomKind::Building => 0,
        RoomKind::Floor => 1,
        RoomKind::Room => 2,
        RoomKind::Device => 3,
    }
}

/// Une salle telle que l'aperçu la montre.
#[derive(Clone, PartialEq, Debug)]
pub struct RoomSummary {
    pub room: Node,
    pub path: String,
    pub building: Option<(i64, String)>,
    pub floor: Option<(i64, String)>,
    pub state: RoomState,
    pub delta: Option<f64>,
}

pub fn summaries(tree: &Tree) -> Vec<RoomSummary> {
    let ix = Index::new(tree);
    ix.rooms()
        .into_iter()
        .map(|r| {
            let sp = r.setpoint_value();
            RoomSummary {
                room: r.clone(),
                path: ix.path_text(r.id),
                building: ix.building_of(r.id).map(|b| (b.id, b.name())),
                floor: ix.floor_of(r.id).map(|f| (f.id, f.name())),
                state: RoomState::of(r.temperature, sp),
                delta: match (r.temperature, sp) {
                    (Some(t), Some(s)) => Some(t - s),
                    _ => None,
                },
            }
        })
        .collect()
}
