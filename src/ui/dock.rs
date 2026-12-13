//! Persisted split geometry. Tab indices never identify a drag or a selected leaf.
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const LIMIT: usize = 8;
const PANE_MIN_WIDTH: f32 = 240.;
#[derive(
    Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub(super) struct TabId(u64);

#[derive(Clone, Serialize, Deserialize)]
pub(super) enum Pane {
    Leaf(usize),
    Split {
        horizontal: bool,
        ratio: f32,
        children: Box<[Pane; 2]>,
    },
}
impl Default for Pane {
    fn default() -> Self {
        Self::Leaf(0)
    }
}
impl Pane {
    fn branch(a: Self, b: usize, horizontal: bool, ratio: f32) -> Self {
        Self::Split {
            horizontal,
            ratio,
            children: Box::new([a, Self::Leaf(b)]),
        }
    }
    fn collect(&self, leaves: &mut BTreeSet<usize>) -> bool {
        match self {
            Self::Leaf(id) => *id < LIMIT && leaves.insert(*id),
            Self::Split {
                ratio, children, ..
            } => (0.2..=0.8).contains(ratio) && children.iter().all(|p| p.collect(leaves)),
        }
    }
    fn split(&mut self, target: usize, id: usize, horizontal: bool) -> bool {
        match self {
            Self::Leaf(k) if *k == target => {
                *self = Self::branch(Self::Leaf(target), id, horizontal, 0.5);
                true
            }
            Self::Leaf(_) => false,
            Self::Split { children, .. } => {
                children.iter_mut().any(|p| p.split(target, id, horizontal))
            }
        }
    }
    fn retain(&mut self, used: &BTreeSet<usize>) -> bool {
        match self {
            Self::Leaf(k) => used.contains(k),
            Self::Split { children, .. } => {
                let a = children[0].retain(used);
                let b = children[1].retain(used);
                if a != b {
                    *self = std::mem::take(&mut children[usize::from(b)])
                }
                a || b
            }
        }
    }
    fn minimum(&self) -> Vec2 {
        match self {
            Self::Leaf(_) => vec2(PANE_MIN_WIDTH, 150.),
            Self::Split {
                horizontal,
                children,
                ..
            } => {
                let a = children[0].minimum();
                let b = children[1].minimum();
                if *horizontal {
                    vec2(a.x.max(b.x), a.y + b.y + 6.)
                } else {
                    vec2(a.x + b.x + 6., a.y.max(b.y))
                }
            }
        }
    }
    fn place(&mut self, ui: &mut Ui, r: Rect, key: u16, out: &mut Vec<(usize, Rect)>) {
        match self {
            Self::Leaf(k) => out.push((*k, r)),
            Self::Split {
                horizontal,
                ratio,
                children,
            } => {
                let axis = usize::from(*horizontal);
                let len = r.size()[axis].max(1.);
                let lo = (children[0].minimum()[axis] + 3.) / len;
                let hi = (1. - (children[1].minimum()[axis] + 3.) / len).max(lo);
                let mut a = r;
                let mut b = r;
                let mut divider = r;
                let cut = r.min[axis] + len * ratio.clamp(lo, hi);
                a.max[axis] = cut - 3.;
                b.min[axis] = cut + 3.;
                divider.min[axis] = cut - 3.;
                divider.max[axis] = cut + 3.;
                let response = ui
                    .interact(divider, ui.id().with(("divider", key)), Sense::drag())
                    .on_hover_cursor(if *horizontal {
                        CursorIcon::ResizeVertical
                    } else {
                        CursorIcon::ResizeHorizontal
                    });
                if response.dragged() {
                    if let Some(pos) = response.interact_pointer_pos() {
                        *ratio = ((pos[axis] - r.min[axis]) / len).clamp(0.2, 0.8)
                    }
                }
                ui.painter().rect_filled(
                    divider,
                    0.,
                    if response.dragged() {
                        tokens().accent
                    } else if response.hovered() {
                        tokens().strong
                    } else {
                        tokens().window
                    },
                );
                children[0].place(ui, a, key * 2, out);
                children[1].place(ui, b, key * 2 + 1, out);
            }
        }
    }
}
#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Dock {
    root: Pane,
    // Serde flatten buffers JSON keys as strings. Use pairs so pane IDs stay numeric.
    #[serde(with = "selections")]
    selected: BTreeMap<usize, TabId>,
    next: u64,
}
mod selections {
    use super::*;
    pub fn serialize<S: serde::Serializer>(
        map: &BTreeMap<usize, TabId>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        s.collect_seq(map.iter())
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(
        d: D,
    ) -> Result<BTreeMap<usize, TabId>, D::Error> {
        Vec::<(usize, TabId)>::deserialize(d).map(|v| v.into_iter().collect())
    }
}
impl Dock {
    pub(super) fn has_columns(&self) -> bool {
        self.root.minimum().x > PANE_MIN_WIDTH
    }

    pub fn valid(&self) -> bool {
        self.root.collect(&mut BTreeSet::new()) && self.selected.len() <= LIMIT
    }
}
impl LayoutState {
    pub fn reconcile(&mut self) {
        let mut seen = BTreeSet::new();
        let mut used = BTreeSet::new();
        for tab in &mut self.tabs {
            if tab.group >= LIMIT {
                tab.group = 0
            }
            used.insert(tab.group);
            if tab.id.0 == 0 || !seen.insert(tab.id) {
                loop {
                    self.dock.next = self.dock.next.wrapping_add(1);
                    let id = TabId(self.dock.next);
                    if id.0 != 0 && seen.insert(id) {
                        tab.id = id;
                        break;
                    }
                }
            }
            if tab.pin {
                tab.preview = false
            }
        }
        if !self.dock.root.retain(&used) {
            self.dock.root = Pane::Leaf(self.tabs[self.active].group);
        }
        let mut leaves = BTreeSet::new();
        self.dock.root.collect(&mut leaves);
        for &id in used.difference(&leaves) {
            self.dock.root = Pane::branch(
                std::mem::take(&mut self.dock.root),
                id,
                self.horizontal,
                self.ratio,
            );
        }
        self.dock
            .selected
            .retain(|k, id| self.tabs.iter().any(|t| t.group == *k && t.id == *id));
        let active = &self.tabs[self.active];
        if let Some(t) = self
            .other
            .and_then(|j| self.tabs.get(j))
            .filter(|t| t.group != active.group)
        {
            self.dock.selected.entry(t.group).or_insert(t.id);
        }
        self.dock.selected.insert(active.group, active.id);
        for t in &self.tabs {
            self.dock.selected.entry(t.group).or_insert(t.id);
        }
        self.other = self
            .other
            .filter(|&j| {
                self.tabs.get(j).is_some_and(|t| {
                    t.group != active.group && self.dock.selected[&t.group] == t.id
                })
            })
            .or_else(|| {
                self.tabs
                    .iter()
                    .position(|t| t.group != active.group && self.dock.selected[&t.group] == t.id)
            });
    }
    pub fn visible_tab(&self, group: usize) -> Option<usize> {
        let id = self.dock.selected.get(&group)?;
        self.tabs
            .iter()
            .position(|t| t.group == group && t.id == *id)
    }
    pub fn adjacent(&self, group: usize) -> usize {
        self.dock
            .selected
            .keys()
            .copied()
            .find(|&id| id > group)
            .or_else(|| self.dock.selected.keys().copied().find(|&id| id != group))
            .unwrap_or(if group == 0 { 1 } else { 0 })
    }
    pub fn geometry(&mut self, ui: &mut Ui, r: Rect) -> Vec<(usize, Rect)> {
        let min = self.dock.root.minimum();
        if r.width() < min.x || r.height() < min.y {
            return vec![(self.tabs[self.active].group, r)];
        }
        let mut out = Vec::with_capacity(self.dock.selected.len());
        self.dock.root.place(ui, r, 1, &mut out);
        out
    }
}
impl App {
    pub(super) fn split_active(&mut self, horizontal: bool) {
        self.capture();
        self.ws.fix();
        let Some(id) = (0..LIMIT).find(|k| !self.ws.dock.selected.contains_key(k)) else {
            self.platform.notify("Eight panes are already open", true);
            return;
        };
        let mut tab = self.ws.current().clone();
        if !self.ws.dock.root.split(tab.group, id, horizontal) {
            return;
        }
        tab.group = id;
        tab.id = TabId::default();
        tab.pin = false;
        tab.preview = false;
        if tab.page.view != View::Note {
            tab.page = Place {
                view: View::Library,
                ..Default::default()
            };
        }
        self.ws.tabs.push(tab);
        self.ws.focus(self.ws.tabs.len() - 1);
        self.bind();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn migrate_split_and_restore_nested_session() {
        let ctx = Context::default();
        let mut app = App::new(Default::default(), &ctx);
        app.ws =
            Workspace::decode(include_bytes!("../../tests/fixtures/schema1-split.json")).unwrap();
        app.bind();
        app.execute(Action::SplitHorizontal, &ctx);
        let w = Workspace::decode(&serde_json::to_vec(&app.ws).unwrap()).unwrap();
        assert_eq!(w.tabs.len(), 3);
        assert_eq!(w.dock.selected.len(), 3);
        assert_eq!(w.current().group, 2);
        assert!(w.tabs[0].pin);
        assert_eq!(w.tabs[1].back[0].view, View::Home);
        assert_eq!(w.appearance.spacing, 2);
        assert_eq!(
            serde_json::to_value(&w.dashboard).unwrap()["title"],
            "Research"
        );
        let Pane::Split {
            ratio, children, ..
        } = &w.dock.root
        else {
            panic!()
        };
        assert!((*ratio - 0.39).abs() < 0.001);
        assert!(matches!(
            children[1],
            Pane::Split {
                horizontal: true,
                ..
            }
        ));
        let mut w = w;
        w.close(2);
        w.close(1);
        w.tabs[0].pin = false;
        w.close(0);
        assert_eq!(w.tabs.len(), 1);
        assert_eq!(w.visible_tab(w.current().group), Some(0));
        assert!(
            Workspace::decode(include_bytes!("../../tests/fixtures/unversioned.json"))
                .unwrap()
                .layouts
                .contains_key("Legacy")
        );
    }
}
