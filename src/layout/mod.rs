mod tree;
use crate::graph::{Graph, Kind};
use eframe::egui::{Context, Vec2};
use std::{
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{sync_channel, SyncSender},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
#[derive(Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Forces {
    pub repel: f32,
    pub distance: f32,
    pub strength: f32,
    pub center: f32,
}
impl Default for Forces {
    fn default() -> Self {
        Self {
            repel: 18.,
            distance: 65.,
            strength: 0.024,
            center: 0.012,
        }
    }
}
pub enum Cmd {
    Heat,
    Freeze(bool),
    Pin(usize, Option<Vec2>),
    Set(Forces),
    Visible(Vec<bool>),
    /// Unpin every node, return it to its initial layout coordinate and reheat.
    Reset,
}
static NEXT_WORKER_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Default)]
pub struct Frame {
    pub pos: Vec<Vec2>,
    pub pinned: Vec<bool>,
    pub active: bool,
}
pub struct VersionedFrame {
    pub worker_id: u64,
    pub applied_seq: u64,
    pub frame: Frame,
}
impl VersionedFrame {
    pub fn is_current(&self, worker_id: u64, requested_seq: u64) -> bool {
        self.worker_id == worker_id && self.applied_seq >= requested_seq
    }
}
pub struct Worker {
    id: u64,
    wake: SyncSender<()>,
    pending: Arc<Mutex<Pending>>,
    pub frame: Arc<Mutex<Option<Frame>>>,
    published_seq: Arc<AtomicU64>,
    applied_seq: Arc<AtomicU64>,
}
/// Simulation ticks after a full reheat.
const HEAT: u32 = 200;
/// The deterministic starting coordinate of node `i`, independent of saved positions.
fn seed(g: &Graph, i: usize) -> Vec2 {
    let n = &g.nodes[i];
    let angle = i as f32 * 2.399963;
    if n.root() {
        return Vec2::angled(angle) * 30.;
    }
    let domain = g.domains.binary_search(&n.domain).unwrap_or(0) as f32 * std::f32::consts::TAU
        / g.domains.len().max(1) as f32;
    Vec2::angled(domain) * 430. + Vec2::angled(angle) * ((i * 7919 % 1000) as f32).sqrt() * 9.
}
/// Initial layout coordinates for every node, used on first index and by [`Cmd::Reset`].
pub fn seeds(g: &Graph) -> Vec<Vec2> {
    (0..g.nodes.len()).map(|i| seed(g, i)).collect()
}
// A busy simulation needs the latest controls and final pointer coordinates,
// not a growing backlog of full visibility maps or drag events.
#[derive(Default)]
struct Pending {
    heat: bool,
    reset: bool,
    paused: Option<bool>,
    forces: Option<Forces>,
    visible: Option<Vec<bool>>,
    pins: std::collections::BTreeMap<usize, (Option<Vec2>, bool)>,
    next_seq: u64,
    latest_seq: u64,
    barrier_seq: u64,
}
impl Pending {
    fn push(&mut self, c: Cmd) -> u64 {
        self.next_seq += 1;
        let seq = self.next_seq;
        self.latest_seq = seq;
        match c {
            Cmd::Heat => {
                self.heat = true;
                self.paused = Some(false);
            }
            Cmd::Reset => {
                // Earlier pins in this batch are superseded; later ones apply after the reset.
                self.pins.clear();
                self.reset = true;
                self.heat = true;
                self.paused = Some(false);
                self.barrier_seq = seq;
            }
            Cmd::Freeze(value) => self.paused = Some(value),
            Cmd::Set(forces) => self.forces = Some(forces),
            Cmd::Visible(map) => self.visible = Some(map),
            Cmd::Pin(i, point) => {
                let pin = self.pins.entry(i).or_default();
                pin.1 = point.is_some();
                if point.is_some() {
                    pin.0 = point;
                }
                self.barrier_seq = seq;
            }
        }
        seq
    }
    fn take_batch(&mut self) -> (Self, u64) {
        let seq = self.latest_seq;
        let batch = Self {
            heat: std::mem::take(&mut self.heat),
            reset: std::mem::take(&mut self.reset),
            paused: self.paused.take(),
            forces: self.forces.take(),
            visible: self.visible.take(),
            pins: std::mem::take(&mut self.pins),
            next_seq: 0,
            latest_seq: seq,
            barrier_seq: self.barrier_seq,
        };
        (batch, seq)
    }
}
impl Worker {
    pub fn worker_id(&self) -> u64 {
        self.id
    }
    #[cfg(test)]
    pub fn applied_seq(&self) -> u64 {
        self.applied_seq.load(Ordering::Acquire)
    }
    pub fn send_seq(&self, cmd: Cmd) -> u64 {
        let is_barrier = matches!(cmd, Cmd::Pin(..) | Cmd::Reset);
        let seq = {
            let mut pending = self.pending.lock().unwrap();
            let seq = pending.push(cmd);
            if is_barrier {
                // Lock order is always `pending` -> `frame`. Drop any buffered pre-command frame.
                let mut slot = self.frame.lock().unwrap();
                if self.published_seq.load(Ordering::Acquire) < seq {
                    *slot = None;
                }
            }
            seq
        };
        // A full wake channel means a drain is already scheduled.
        let _ = self.wake.try_send(());
        seq
    }
    pub fn take_versioned(&self, requested_seq: u64) -> Option<VersionedFrame> {
        let mut slot = self.frame.lock().unwrap();
        let published = self.published_seq.load(Ordering::Acquire);
        let applied = self.applied_seq.load(Ordering::Acquire).max(published);
        if published < requested_seq {
            return None;
        }
        slot.take().map(|frame| VersionedFrame {
            worker_id: self.id,
            applied_seq: applied,
            frame,
        })
    }
}
/// The worker thread's simulation state.
struct Sim {
    pos: Vec<Vec2>,
    pinned: Vec<bool>,
    velocity: Vec<Vec2>,
    radii: Vec<f32>,
    shown: Vec<bool>,
    ids: Vec<usize>,
    tree: tree::Tree,
    forces: Forces,
    paused: bool,
    left: u32,
    applied_seq: u64,
}
impl Sim {
    fn new(g: &Graph, old: &Saved, forces: Forces, paused: bool) -> (Self, bool) {
        let mut restored = 0;
        let mut pos = Vec::with_capacity(g.nodes.len());
        let mut pinned = Vec::with_capacity(g.nodes.len());
        for (i, n) in g.nodes.iter().enumerate() {
            let (p, pin) = if let Some(&saved) = old.get(&n.path) {
                restored += 1;
                saved
            } else {
                (seed(g, i), false)
            };
            pos.push(p);
            pinned.push(pin);
        }
        let cached = restored == g.nodes.iter().filter(|n| n.kind != Kind::Ghost).count();
        let shown: Vec<_> = g.nodes.iter().map(|n| n.kind == Kind::Note).collect();
        let sim = Self {
            velocity: vec![Vec2::ZERO; g.nodes.len()],
            radii: g.nodes.iter().map(|n| n.radius()).collect(),
            ids: (0..shown.len()).filter(|&i| shown[i]).collect(),
            tree: tree::Tree::default(),
            shown,
            pos,
            pinned,
            forces,
            paused,
            left: if cached {
                0
            } else if restored > 0 {
                40
            } else {
                HEAT
            },
            applied_seq: 0,
        };
        (sim, cached)
    }
    fn active(&self) -> bool {
        !self.paused && self.left > 0
    }
    fn frame(&self) -> Frame {
        Frame {
            pos: self.pos.clone(),
            pinned: self.pinned.clone(),
            active: self.active(),
        }
    }
    fn apply(&mut self, g: &Graph, updates: Pending) -> bool {
        let mut changed = false;
        if let Some(value) = updates.paused {
            if self.paused != value {
                self.paused = value;
                changed = true;
            }
        }
        if let Some(new) = updates.forces {
            if self.forces != new {
                self.forces = new;
                self.left = 140;
                changed = true;
            }
        }
        if updates.reset {
            self.pos = seeds(g);
            self.pinned.fill(false);
            self.velocity.fill(Vec2::ZERO);
            changed = true;
        }
        if updates.heat && self.left != HEAT {
            self.left = HEAT;
            changed = true;
        }
        if let Some(v) = updates.visible.filter(|v| v != &self.shown) {
            self.shown = v;
            self.ids.clear();
            self.ids
                .extend((0..self.pos.len()).filter(|&i| self.shown[i]));
            self.left = self.left.max(55);
            changed = true;
        }
        for (i, (point, pin)) in updates.pins {
            if i >= self.pos.len() {
                continue;
            }
            let moved = point.is_some_and(|v| self.pos[i] != v);
            let pin_changed = self.pinned[i] != pin;
            self.pinned[i] = pin;
            if let Some(v) = point {
                self.pos[i] = v;
            }
            if moved || pin_changed || self.velocity[i] != Vec2::ZERO {
                self.velocity[i] = Vec2::ZERO;
                self.left = self.left.max(45);
                changed = true;
            }
        }
        changed
    }
    fn step(&mut self, g: &Graph) {
        self.tree.rebuild(&self.pos, &self.radii, &self.ids);
        let (pos, velocity, f) = (&mut self.pos, &mut self.velocity, self.forces);
        let temp = (self.left as f32 / 90.).min(1.);
        for &i in &self.ids {
            velocity[i] +=
                (self.tree.force(0, i, pos, &self.radii, f.repel) - pos[i] * f.center) * temp
        }
        for &(i, j) in &g.edges {
            if self.shown[i] && self.shown[j] {
                let d = pos[j] - pos[i];
                let pull = d * ((1. - f.distance / d.length().max(1.)) * f.strength * temp);
                velocity[i] += pull / (g.nodes[i].degree() as f32).sqrt();
                velocity[j] -= pull / (g.nodes[j].degree() as f32).sqrt();
            }
        }
        for &i in &self.ids {
            if !self.pinned[i] {
                velocity[i] *= 0.78;
                let v = velocity[i];
                pos[i] += v * (22. * temp / v.length().max(0.01)).min(1.)
            }
        }
        self.left -= 1;
    }
}
pub type Saved = std::collections::HashMap<String, (Vec2, bool)>;
pub fn spawn(
    g: Arc<Graph>,
    old: Saved,
    ctx: Context,
    forces: Forces,
    frozen: bool,
) -> (Worker, Frame) {
    let worker_id = NEXT_WORKER_ID.fetch_add(1, Ordering::Relaxed);
    let (mut sim, cached) = Sim::new(&g, &old, forces, frozen);
    let first = Frame {
        active: !cached && !frozen,
        ..sim.frame()
    };
    let (wake, rx) = sync_channel(1);
    let pending = Arc::new(Mutex::new(Pending::default()));
    let inbox = Arc::clone(&pending);
    let frame = Arc::new(Mutex::new(None));
    let output = frame.clone();
    let published_seq = Arc::new(AtomicU64::new(0));
    let applied_seq = Arc::new(AtomicU64::new(0));
    let out_published = Arc::clone(&published_seq);
    let out_applied = Arc::clone(&applied_seq);
    std::thread::spawn(move || loop {
        let begin = Instant::now();
        let ready = if !sim.active() {
            if inbox.lock().unwrap().latest_seq > sim.applied_seq {
                let _ = rx.try_recv();
                true
            } else {
                if rx.recv().is_err() {
                    return;
                }
                true
            }
        } else {
            match rx.try_recv() {
                Ok(()) => true,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
                Err(std::sync::mpsc::TryRecvError::Empty) => false,
            }
        };
        let mut changed = false;
        let mut batch_barrier = 0;
        if ready {
            let (updates, seq) = inbox.lock().unwrap().take_batch();
            batch_barrier = updates.barrier_seq;
            changed = sim.apply(&g, updates);
            sim.applied_seq = sim.applied_seq.max(seq);
            out_applied.store(sim.applied_seq, Ordering::Release);
        }
        let stepped = if sim.active() {
            sim.step(&g);
            true
        } else {
            false
        };
        let need_publish =
            changed || stepped || batch_barrier > out_published.load(Ordering::Acquire);
        if need_publish {
            // Lock order is always `inbox` -> `output`.
            let pending = inbox.lock().unwrap();
            if sim.applied_seq < pending.barrier_seq {
                continue;
            }
            let mut slot = output.lock().unwrap();
            *slot = Some(sim.frame());
            out_published.store(sim.applied_seq, Ordering::Release);
            drop(slot);
            drop(pending);
            ctx.request_repaint();
        }
        if stepped {
            if let Some(d) = Duration::from_millis(15).checked_sub(begin.elapsed()) {
                std::thread::sleep(d)
            }
        }
    });
    (
        Worker {
            id: worker_id,
            wake,
            pending,
            frame,
            published_seq,
            applied_seq,
        },
        first,
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    fn graph() -> Graph {
        let files = [
            ("A/One.md", "[[Two]]"),
            ("B/Two.md", "[[Three]]"),
            ("Three.md", ""),
        ]
        .into_iter()
        .map(|(path, source)| {
            (
                path.into(),
                crate::parse::File {
                    stamp: (std::time::UNIX_EPOCH, 0),
                    data: Some(crate::parse::scan(source)),
                },
            )
        })
        .collect();
        Graph::build(&files)
    }
    #[test]
    fn busy_layout_keeps_last_position_and_bounds_input_by_node_count() {
        let mut commands = Pending::default();
        for i in 0..5000 {
            commands.push(Cmd::Visible(vec![i % 2 == 0, true]));
            commands.push(Cmd::Pin(0, Some(Vec2::splat(i as f32))));
        }
        commands.push(Cmd::Pin(0, None));
        commands.push(Cmd::Pin(1, Some(Vec2::ZERO)));
        commands.push(Cmd::Heat);
        commands.push(Cmd::Freeze(true));
        assert_eq!(commands.paused, Some(true));
        assert_eq!(commands.pins.len(), 2);
        assert_eq!(commands.pins[&0], (Some(Vec2::splat(4999.)), false));
        assert_eq!(commands.pins[&1], (Some(Vec2::ZERO), true));
        assert_eq!(commands.visible, Some(vec![false, true]));
    }
    #[test]
    fn reset_unpins_every_node_and_restores_default_coordinates() {
        let g = graph();
        let defaults = seeds(&g);
        // Every node was dragged away from its seed and pinned in an earlier session.
        let saved: Saved = g
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.path.clone(), (Vec2::splat(900. + i as f32), true)))
            .collect();
        let (mut sim, cached) = Sim::new(&g, &saved, Forces::default(), true);
        assert!(cached && !sim.active());
        assert!(sim.pinned.iter().all(|&p| p));
        assert!(sim.pos.iter().zip(&defaults).all(|(p, d)| p != d));
        sim.velocity.fill(Vec2::splat(5.));

        let mut updates = Pending::default();
        updates.push(Cmd::Pin(0, Some(Vec2::splat(-50.))));
        updates.push(Cmd::Reset);
        sim.apply(&g, updates);

        assert_eq!(sim.pos, defaults, "positions return to the initial layout");
        assert!(sim.pinned.iter().all(|&p| !p), "every node is unpinned");
        assert!(sim.velocity.iter().all(|&v| v == Vec2::ZERO));
        assert!(
            !sim.paused && sim.left == HEAT && sim.active(),
            "simulation reheats"
        );
        assert!(sim.frame().active);
        // Seeds are deterministic, so a reset always lands on the same layout.
        assert_eq!(seeds(&g), defaults);
    }
    #[test]
    fn pins_after_a_reset_in_the_same_batch_still_apply() {
        let g = graph();
        let (mut sim, _) = Sim::new(&g, &Saved::default(), Forces::default(), false);
        let mut updates = Pending::default();
        updates.push(Cmd::Reset);
        updates.push(Cmd::Pin(1, Some(Vec2::splat(7.))));
        sim.apply(&g, updates);
        assert!(sim.pinned.iter().enumerate().all(|(i, &p)| p == (i == 1)));
        assert_eq!(sim.pos[1], Vec2::splat(7.));
        assert_eq!(sim.pos[0], seeds(&g)[0]);
    }
    #[test]
    fn warm_snapshot_preserves_saved_pins_and_seeds_only_misses_deterministically() {
        let g = graph();
        let expected_seeds = seeds(&g);
        let mut saved = Saved::new();
        saved.insert(g.nodes[0].path.clone(), (Vec2::new(42., -17.), true));
        let (sim, cached) = Sim::new(&g, &saved, Forces::default(), false);
        assert!(!cached);
        assert_eq!(sim.pos[0], Vec2::new(42., -17.));
        assert!(sim.pinned[0]);
        for i in 1..g.nodes.len() {
            assert_eq!(sim.pos[i], expected_seeds[i]);
            assert!(!sim.pinned[i]);
        }
    }
    #[test]
    fn noop_commands_skip_republish_while_advancing_applied_seq() {
        let g = Arc::new(graph());
        let saved: Saved = g
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.path.clone(), (Vec2::splat(10. + i as f32), false)))
            .collect();
        let (mut sim, cached) = Sim::new(&g, &saved, Forces::default(), true);
        assert!(cached && !sim.active());

        // Identical freeze and visibility mask return false (no-op).
        let mut noop = Pending::default();
        noop.push(Cmd::Freeze(true));
        noop.push(Cmd::Visible(vec![true; g.nodes.len()]));
        assert!(!sim.apply(&g, noop));

        // On a live worker, no-op commands advance applied_seq without publishing a frame.
        let (worker, first) = spawn(
            Arc::clone(&g),
            saved,
            Context::default(),
            Forces::default(),
            true,
        );
        assert!(!first.active);
        let seq1 = worker.send_seq(Cmd::Visible(vec![true; g.nodes.len()]));
        let seq2 = worker.send_seq(Cmd::Freeze(true));
        let deadline = Instant::now() + Duration::from_secs(5);
        while worker.applied_seq() < seq2 {
            assert!(Instant::now() < deadline, "worker did not acknowledge seq");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(seq2 > seq1);
        assert!(
            worker.frame.lock().unwrap().is_none(),
            "no-op commands must not republish frames"
        );
    }
    #[test]
    fn pin_and_reset_barrier_rejects_stale_frames_and_versions_worker_ids() {
        let g = Arc::new(graph());
        let saved: Saved = g
            .nodes
            .iter()
            .map(|n| (n.path.clone(), (Vec2::splat(500.), true)))
            .collect();
        let (w1, _) = spawn(
            Arc::clone(&g),
            saved.clone(),
            Context::default(),
            Forces::default(),
            true,
        );
        let (w2, _) = spawn(
            Arc::clone(&g),
            saved,
            Context::default(),
            Forces::default(),
            true,
        );
        assert_ne!(w1.worker_id(), w2.worker_id());

        // Send a Pin barrier and wait for a versioned frame that matches worker_id and seq.
        let pin_seq = w1.send_seq(Cmd::Pin(0, Some(Vec2::new(12., -34.))));
        let deadline = Instant::now() + Duration::from_secs(5);
        let vf = loop {
            if let Some(vf) = w1.take_versioned(pin_seq) {
                break vf;
            }
            assert!(Instant::now() < deadline, "worker never published pin ack");
            std::thread::sleep(Duration::from_millis(2));
        };
        assert!(vf.is_current(w1.worker_id(), pin_seq));
        assert!(!vf.is_current(w2.worker_id(), pin_seq));
        assert!(!vf.is_current(w1.worker_id(), pin_seq + 1));
        assert_eq!(vf.frame.pos[0], Vec2::new(12., -34.));
        assert!(vf.frame.pinned[0]);

        // Seed a stale frame in the buffer and verify send_seq(Reset) clears it immediately.
        *w1.frame.lock().unwrap() = Some(Frame {
            pos: vec![Vec2::splat(999.); g.nodes.len()],
            pinned: vec![true; g.nodes.len()],
            active: false,
        });
        let reset_seq = w1.send_seq(Cmd::Reset);
        assert!(reset_seq > pin_seq);
        // Any frame we receive now must be from >= reset_seq and unpinned.
        let deadline = Instant::now() + Duration::from_secs(5);
        let after = loop {
            if let Some(vf) = w1.take_versioned(reset_seq) {
                break vf;
            }
            assert!(
                Instant::now() < deadline,
                "worker never published reset ack"
            );
            std::thread::sleep(Duration::from_millis(2));
        };
        assert!(after.is_current(w1.worker_id(), reset_seq));
        assert!(after.frame.pinned.iter().all(|&p| !p));
    }
}
