use super::*;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::{
        atomic::{AtomicBool, Ordering},
        Weak,
    },
    time::{Duration, Instant},
};

type GroupMatches = Result<Vec<usize>, String>;
#[derive(Default)]
struct Groups {
    epoch: u64,
    queries: Vec<String>,
    pending: Option<Instant>,
    job: Option<search::Job<(u64, Option<GroupMatches>)>>,
    matched: Vec<usize>,
    error: Option<String>,
}
impl Groups {
    fn apply_reply(&mut self, reply_epoch: u64, result: Option<GroupMatches>) {
        if reply_epoch != self.epoch {
            return;
        }
        match result {
            Some(Ok(matches)) => {
                self.matched = matches;
                self.error = None;
            }
            Some(Err(message)) => {
                self.matched.clear();
                self.error = Some(message);
            }
            None => {}
        }
    }
    fn poll(&mut self, g: &Arc<Graph>, style: &Style, ctx: &Context) {
        if !self.queries.iter().eq(style.groups.iter().map(|(q, _)| q)) {
            let same_len = self.queries.len() == style.groups.len();
            self.epoch = self.epoch.wrapping_add(1);
            self.queries = style.groups.iter().map(|(q, _)| q.clone()).collect();
            self.job = None;
            self.error = None;
            if !same_len || self.queries.is_empty() {
                self.matched.clear();
            }
            self.pending = (!self.queries.is_empty()).then(Instant::now);
        }
        if let Some(start) = self.pending {
            if let Some(remaining) = Duration::from_millis(160).checked_sub(start.elapsed()) {
                ctx.request_repaint_after(remaining);
                return;
            }
            self.pending = None;
            let graph = Arc::clone(g);
            let queries = self.queries.clone();
            let epoch = self.epoch;
            self.job = Some(search::Job::new(move |cancel| {
                let mut match_ids = vec![usize::MAX; graph.nodes.len()];
                for (k, query) in queries.into_iter().enumerate() {
                    if cancel.load(Ordering::Relaxed) {
                        return (epoch, None);
                    }
                    match search::color_matches(&graph, &query) {
                        Ok(bits) => {
                            for (id, hit) in match_ids.iter_mut().zip(bits) {
                                if *id == usize::MAX && hit {
                                    *id = k;
                                }
                            }
                        }
                        Err(message) => {
                            return (epoch, Some(Err(format!("Group {} · {message}", k + 1))));
                        }
                    }
                }
                (epoch, Some(Ok(match_ids)))
            }));
        }
        if let Some(status) = self.job.as_ref().map(|job| job.poll_status(ctx)) {
            match status {
                search::JobPoll::Pending => {}
                search::JobPoll::Completed((reply_epoch, result)) => {
                    self.job = None;
                    self.apply_reply(reply_epoch, result);
                }
                search::JobPoll::Canceled => {
                    self.job = None;
                }
                search::JobPoll::Failed => {
                    self.job = None;
                    self.matched.clear();
                    self.error = Some("Group search worker stopped unexpectedly.".into());
                }
            }
        }
    }
}

#[derive(Default)]
pub(in crate::ui) struct Analysis {
    snapshot: Weak<Graph>,
    mode: Option<Mode>,
    pub(in crate::ui) shift: Vec<Vec2>,
    colors: Vec<Color32>,
    groups: Groups,
    clustering_epoch: u64,
    clustering_started: bool,
    clustering: Option<(u64, search::Job<Vec<usize>>)>,
    order: Vec<(u64, bool)>,
    rank: Vec<usize>,
    tags: Vec<(String, Vec<usize>)>,
}
impl Analysis {
    pub(in crate::ui) fn prepare(&mut self, g: &Arc<Graph>, style: &Style) -> bool {
        let weak = Arc::downgrade(g);
        let changed = !weak.ptr_eq(&self.snapshot);
        if changed {
            *self = Self {
                snapshot: weak,
                ..Default::default()
            };
            let mut tags = BTreeMap::<String, Vec<usize>>::new();
            for (i, n) in g.nodes.iter().take(g.notes).enumerate() {
                for tag in &n.info.tags {
                    tags.entry(tag.to_lowercase()).or_default().push(i);
                }
            }
            self.tags = tags.into_iter().collect();
            self.tags
                .sort_by_key(|(_, ids)| std::cmp::Reverse(ids.len()));
        }
        if self.mode == Some(style.mode) {
            return changed;
        }
        self.mode = Some(style.mode);
        self.clustering = None;
        self.colors = g.nodes.iter().map(|n| n.color()).collect();
        self.shift = vec![Vec2::ZERO; g.nodes.len()];
        match style.mode {
            Mode::Domains => {
                for (i, n) in g.nodes.iter().enumerate() {
                    if let Ok(k) = g.domains.binary_search(&n.domain) {
                        self.shift[i] =
                            Vec2::angled(k as f32 * std::f32::consts::TAU / g.domains.len() as f32)
                                * 1500.;
                    }
                }
            }
            Mode::Communities => {
                let graph = Arc::clone(g);
                self.clustering_epoch = self.clustering_epoch.wrapping_add(1);
                self.clustering_started = true;
                self.clustering = Some((
                    self.clustering_epoch,
                    search::Job::new(move |cancel| communities(&graph, cancel)),
                ));
            }
            Mode::Bridges => {
                for (i, n) in g.nodes.iter().enumerate().take(g.notes) {
                    let count = n
                        .neighbors()
                        .filter(|&j| j < g.notes && g.nodes[j].domain != n.domain)
                        .map(|j| &g.nodes[j].domain)
                        .collect::<HashSet<_>>()
                        .len();
                    self.colors[i] = if count == 0 {
                        n.color().gamma_multiply(0.23)
                    } else {
                        Color32::GOLD.gamma_multiply((0.49 + count as f32 * 0.17).min(1.))
                    };
                }
            }
            Mode::Timeline => {
                let mut stamps = g
                    .nodes
                    .iter()
                    .take(g.notes)
                    .enumerate()
                    .map(|(i, n)| {
                        let approx = n.info.created == 0;
                        let stamp = if approx {
                            n.info.modified
                        } else {
                            n.info.created
                        };
                        (if stamp == 0 { u64::MAX } else { stamp }, approx, i)
                    })
                    .collect::<Vec<_>>();
                stamps.sort_unstable();
                self.rank = vec![0; g.nodes.len()];
                self.order.clear();
                for (k, (stamp, approx, id)) in stamps.into_iter().enumerate() {
                    self.rank[id] = k + 1;
                    self.order.push((stamp, approx));
                }
            }
            Mode::Links => {}
        }
        changed
    }
    pub(in crate::ui) fn take_clustering_started(&mut self) -> bool {
        std::mem::take(&mut self.clustering_started)
    }
    pub(in crate::ui) fn poll_groups(
        &mut self,
        g: &Arc<Graph>,
        style: &Style,
        ctx: &Context,
    ) -> bool {
        self.groups.poll(g, style, ctx);
        let status = self
            .clustering
            .as_ref()
            .map(|(epoch, job)| (*epoch, job.poll_status(ctx)));
        let Some((epoch, status)) = status else {
            return false;
        };
        match status {
            search::JobPoll::Pending => false,
            search::JobPoll::Canceled | search::JobPoll::Failed => {
                self.clustering = None;
                false
            }
            search::JobPoll::Completed(groups) => {
                self.clustering = None;
                if epoch != self.clustering_epoch || groups.len() != g.notes {
                    return false;
                }
                let mut sizes = HashMap::<usize, usize>::new();
                for k in &groups {
                    *sizes.entry(*k).or_default() += 1;
                }
                let mut clusters = sizes
                    .into_iter()
                    .filter(|(_, size)| *size > 1)
                    .collect::<Vec<_>>();
                clusters.sort_unstable_by_key(|&(id, size)| (std::cmp::Reverse(size), id));
                let rank: HashMap<_, _> = clusters
                    .iter()
                    .enumerate()
                    .map(|(i, &(id, _))| (id, i))
                    .collect();
                for (i, key) in groups.into_iter().enumerate() {
                    if let Some(&index) = rank.get(&key) {
                        let k = index as f32;
                        self.colors[i] =
                            ecolor::Hsva::new((0.618034 * k).fract(), 0.66, 1., 1.).into();
                        self.shift[i] = Vec2::angled(2.399963 * k) * (k + 1.).sqrt() * 1100.;
                    } else {
                        self.colors[i] = tokens().muted
                    }
                }
                true
            }
        }
    }
    pub(super) fn error(&self) -> Option<&str> {
        self.groups.error.as_deref()
    }
    pub(in crate::ui) fn color(
        &self,
        id: usize,
        style: &Style,
        fallback: Option<Color32>,
    ) -> Color32 {
        self.groups
            .matched
            .get(id)
            .and_then(|&k| style.groups.get(k))
            .map_or(fallback.unwrap_or(self.colors[id]), |(_, rgb)| {
                Color32::from_rgb(rgb[0], rgb[1], rgb[2])
            })
    }
    pub(in crate::ui) fn visible(&self, id: usize, progress: f32) -> bool {
        self.mode != Some(Mode::Timeline)
            || self.rank[id] <= (progress * self.order.len() as f32).ceil() as usize
    }
    pub(super) fn current_stamp(&self, progress: f32) -> Option<(u64, bool)> {
        let count = (progress * self.order.len() as f32).ceil() as usize;
        self.order
            .get(count.checked_sub(1)?)
            .copied()
            .filter(|(stamp, _)| *stamp != u64::MAX)
    }
    pub(in crate::ui) fn tags(
        &self,
        marks: &mut gpu::Batch,
        paint: &Painter,
        screen: &[Pos2],
        shown: &[bool],
        zoom: f32,
    ) {
        let color = Color32::from_rgb(53, 233, 221);
        for (k, (tag, ids)) in self.tags.iter().enumerate() {
            let members = ids.iter().copied().filter(|&j| shown[j]);
            let (sum, count) = members.clone().fold((Vec2::ZERO, 0usize), |(sum, n), j| {
                (sum + screen[j].to_vec2(), n + 1)
            });
            if count == 0 {
                continue;
            }
            let p = (sum / count as f32 + Vec2::angled(k as f32 * 2.399963) * 44. * zoom).to_pos2();
            if !paint.clip_rect().contains(p) {
                continue;
            }
            for id in members {
                marks.edge(p, screen[id], 0.6, color.gamma_multiply(0.24));
            }
            marks.disk(p, (3.5 * zoom).clamp(2., 9.), color);
            if zoom > 1.1 || k < 8 {
                paint.text(
                    p + vec2(7., -5.),
                    Align2::LEFT_CENTER,
                    format!("#{tag}"),
                    FontId::monospace(11.),
                    color,
                );
            }
        }
    }
}

// Deterministic local modularity maximization (Louvain local-move phase).
// Use one undirected edge for reciprocal links, and ignore non-note nodes.
fn communities(g: &Graph, cancel: &AtomicBool) -> Vec<usize> {
    let mut adjacent = vec![vec![]; g.notes];
    for &(a, b) in &g.edges {
        if cancel.load(Ordering::Relaxed) {
            return Vec::new();
        }
        if a < g.notes && b < g.notes {
            adjacent[a].push(b);
            adjacent[b].push(a);
        }
    }
    let mut labels = (0..g.notes).collect::<Vec<_>>();
    let mut total = adjacent.iter().map(Vec::len).collect::<Vec<_>>();
    let edges = total.iter().sum::<usize>();
    let mut weights = vec![0usize; g.notes];
    let mut candidates = Vec::new();
    for _ in 0..20 {
        let mut moved = false;
        for (i, neighbors) in adjacent.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Vec::new();
            }
            let old = labels[i];
            let degree = neighbors.len();
            total[old] -= degree;
            for &j in neighbors {
                let c = labels[j];
                if weights[c] == 0 {
                    candidates.push(c);
                }
                weights[c] += 1;
            }
            let gain = |c: usize| (weights[c] * edges) as i64 - (total[c] * degree) as i64;
            let mut best = old;
            for &candidate in &candidates {
                if gain(candidate) > gain(best) {
                    best = candidate;
                }
            }
            for c in candidates.drain(..) {
                weights[c] = 0;
            }
            labels[i] = best;
            moved |= best != old;
            total[best] += degree;
        }
        if !moved {
            break;
        }
    }
    labels
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::{scan, File};
    #[test]
    fn dense_communities_and_time_filter() {
        let files = ["[[B]][[C]]", "[[C]]", "[[D]]", "[[E]][[F]]", "[[F]]", ""]
            .into_iter()
            .enumerate()
            .map(|(i, raw)| {
                let mut data = scan(raw);
                data.0.modified = 100 - i as u64;
                (
                    format!("{}.md", (b'A' + i as u8) as char),
                    File {
                        stamp: (std::time::UNIX_EPOCH, 0),
                        data: Some(data),
                    },
                )
            })
            .collect();
        let g = Arc::new(Graph::build(&files));
        let labels = communities(&g, &AtomicBool::new(false));
        assert!(communities(&g, &AtomicBool::new(true)).is_empty());
        let ctx = Context::default();
        let style = Style {
            mode: Mode::Communities,
            ..Default::default()
        };
        let mut lens = Analysis::default();
        lens.prepare(&g, &style);
        assert!(lens.take_clustering_started());
        assert!(!lens.take_clustering_started());
        let start = Instant::now();
        let mut completed = false;
        while lens.clustering.is_some() {
            completed |= lens.poll_groups(&g, &style, &ctx);
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::yield_now();
        }
        assert!(completed);
        assert!(!lens.poll_groups(&g, &style, &ctx));
        assert_eq!(lens.shift[0], lens.shift[2]);
        assert_ne!(lens.shift[2], lens.shift[3]);
        assert_eq!(labels[0], labels[2]);
        assert_ne!(labels[2], labels[3]);
        assert_eq!(labels[3], labels[5]);
        let mut a = Analysis::default();
        a.prepare(
            &g,
            &Style {
                mode: Mode::Timeline,
                ..Default::default()
            },
        );
        assert!(a.visible(4, 0.5));
        assert!(!a.visible(2, 0.5));
        assert_eq!(a.current_stamp(0.5), Some((97, true)));
        assert_eq!(collections::date(951782400), "2000-02-29");
    }

    #[test]
    fn invalid_group_query_clears_stale_matches_and_rejects_stale_epochs() {
        let mut groups = Groups {
            epoch: 2,
            matched: vec![0, 0],
            ..Default::default()
        };
        // Stale epoch reply is ignored completely.
        groups.apply_reply(1, Some(Ok(vec![1, 1])));
        assert_eq!(groups.matched, [0, 0]);
        assert!(groups.error.is_none());

        // Current epoch error clears stale membership matches and surfaces error.
        groups.apply_reply(2, Some(Err("Group 1 · Missing closing )".into())));
        assert!(groups.matched.is_empty());
        assert_eq!(groups.error.as_deref(), Some("Group 1 · Missing closing )"));

        // Subsequent valid query restores matches and clears error.
        groups.epoch = 3;
        groups.apply_reply(3, Some(Ok(vec![0, usize::MAX])));
        assert_eq!(groups.matched, [0, usize::MAX]);
        assert!(groups.error.is_none());
    }
}
