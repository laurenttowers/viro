use super::*;
use crate::{graph::Kind, parse::Index};
use std::sync::Weak;

#[derive(Default)]
pub(super) struct Links {
    graph: Weak<Graph>,
    index: Option<(Index, Vec<String>)>,
    query: String,
    from: usize,
    end: usize,
    pub selected: usize,
    options: Vec<(String, String, bool)>,
    dismissed: Option<usize>,
}

fn shortest_valid_target(
    idx: &Index,
    paths: &[String],
    source_path: &str,
    node: &crate::graph::Node,
) -> Option<String> {
    let resolves = |candidate: &str| {
        idx.resolve_from(source_path, true, candidate)
            .and_then(|j| paths.get(j))
            .is_some_and(|p| p == &node.path)
    };
    if resolves(&node.title) {
        return Some(node.title.clone());
    }
    if node.kind == Kind::Note && node.path.len() > 3 {
        let no_ext = &node.path[..node.path.len() - 3];
        if resolves(no_ext) {
            return Some(no_ext.to_owned());
        }
    }
    if resolves(&node.path) {
        return Some(node.path.clone());
    }
    let depth = source_path.matches('/').count();
    let relative = if depth == 0 {
        format!("./{}", node.path)
    } else {
        format!("{}{}", "../".repeat(depth), node.path)
    };
    resolves(&relative).then_some(relative)
}

fn query(text: &str, sel: Selection) -> Option<(usize, usize, &str)> {
    let end = byte(text, sel.single()?.index);
    let line = text[..end].rsplit('\n').next()?;
    let (before, q) = line.rsplit_once("[[")?;
    if q.contains(['[', ']', '|', '#', '^'])
        || q.len() > 512
        || before.ends_with('\\')
        || before.matches('`').count() % 2 != 0
    {
        return None;
    }
    Some((end - q.len(), end, q))
}

impl Links {
    pub fn open(&self) -> bool {
        !self.options.is_empty()
    }
    pub fn dismiss(&mut self) {
        self.dismissed = Some(self.from);
        self.options.clear();
    }
    pub fn step(&mut self, d: isize) {
        self.selected =
            (self.selected as isize + d).rem_euclid(self.options.len() as isize) as usize;
    }
    pub fn update(&mut self, text: &str, sel: Selection, graph: &Arc<Graph>, path: &str) {
        let Some((from, end, q)) = query(text, sel) else {
            self.options.clear();
            self.dismissed = None;
            return;
        };
        if self.dismissed == Some(from) {
            return;
        }
        self.dismissed = None;
        let weak = Arc::downgrade(graph);
        if self.graph.ptr_eq(&weak) && self.open() && self.query == q && self.from == from {
            return;
        }
        self.query = q.to_owned();
        self.from = from;
        self.end = end;
        self.selected = 0;
        self.options.clear();
        if !self.graph.ptr_eq(&weak) {
            self.graph = weak;
            let paths: Vec<_> = if !graph.files.is_empty() {
                graph.files.to_vec()
            } else {
                graph
                    .nodes
                    .iter()
                    .map(|n| {
                        if n.kind == Kind::Ghost {
                            String::new()
                        } else {
                            n.path.clone()
                        }
                    })
                    .collect()
            };
            self.index = Some((Index::new(&paths), paths));
        }
        let Some((idx, paths)) = self.index.as_ref() else {
            return;
        };
        let resolve_path = |target: &str| {
            idx.resolve_from(path, true, target)
                .and_then(|j| paths.get(j))
                .map(String::as_str)
        };
        let q = q.trim();
        let needle = q.to_lowercase();
        let resolved = resolve_path(q);
        let mut hits = Vec::new();
        for (i, n) in graph.nodes.iter().enumerate() {
            if n.kind == Kind::Ghost || n.path == path || n.path.contains(['[', ']', '|', '#', '^'])
            {
                continue;
            }
            if let Some(pos) = n.search.find(&needle) {
                let score = (
                    resolved != Some(n.path.as_str()),
                    !n.search
                        .rsplit('/')
                        .next()
                        .is_some_and(|name| name.starts_with(&needle)),
                    pos,
                    n.path.len(),
                    i,
                );
                if hits.len() < 5 || hits.last().is_some_and(|last| score < *last) {
                    let at = hits.partition_point(|item| item < &score);
                    hits.insert(at, score);
                    hits.truncate(5);
                }
            }
        }
        for (_, _, _, _, i) in hits {
            let n = &graph.nodes[i];
            if let Some(target) = shortest_valid_target(idx, paths, path, n) {
                self.options.push((n.path.clone(), target, false));
            }
        }
        if !q.is_empty() && resolved.is_none() {
            self.options
                .push((format!("Keep [[{q}]]"), q.to_owned(), false));
            self.options
                .push((format!("Create “{q}”"), q.to_owned(), true));
        }
    }

    pub fn accept(&mut self, text: &mut String) -> Option<(Selection, Option<String>)> {
        let (_, target, create) = self.options.get(self.selected)?;
        if text.get(self.from..self.end)? != self.query {
            return None;
        }
        let end = self.end
            + text[self.end..]
                .bytes()
                .take(2)
                .take_while(|b| *b == b']')
                .count();
        let caret = text[..self.from].chars().count() + target.chars().count() + 2;
        text.replace_range(self.from..end, &format!("{target}]]"));
        let create = create.then(|| target.clone());
        self.options.clear();
        Some((range(caret, caret), create))
    }

    pub fn draw(&mut self, ctx: &Context, id: Id, caret: Rect) -> bool {
        let t = tokens();
        let bounds = ctx.content_rect();
        let width = 270_f32.min(bounds.width() - 16.).max(100.);
        let height = self.options.len() as f32 * 28. + 16.;
        let y = if bounds.bottom() - caret.bottom() < height {
            caret.top() - height
        } else {
            caret.bottom() + 3.
        };
        let mut clicked = false;
        Area::new(id.with("links"))
            .order(Order::Foreground)
            .movable(false)
            .fixed_pos(pos2(caret.left() - 8., y))
            .show(ctx, |ui| {
                Frame::popup(ui.style())
                    .fill(t.elevated)
                    .stroke(Stroke::new(1_f32, t.strong))
                    .inner_margin(5)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.;
                        for (i, (label, _, _)) in self.options.iter().enumerate() {
                            let (r, response) =
                                ui.allocate_exact_size(vec2(width, 26.), Sense::click());
                            let active = i == self.selected;
                            if active || response.hovered() {
                                ui.painter().rect_filled(
                                    r,
                                    5,
                                    if active { t.purple_bg } else { t.hover },
                                );
                            }
                            let color = if active { t.lavender } else { t.secondary };
                            ui.painter().with_clip_rect(r.shrink2(vec2(7., 0.))).text(
                                r.left_center() + vec2(8., 0.),
                                Align2::LEFT_CENTER,
                                label,
                                FontId::proportional(13.),
                                color,
                            );
                            if response.clicked() {
                                self.selected = i;
                                clicked = true;
                            }
                        }
                    });
            });
        clicked
    }
}
