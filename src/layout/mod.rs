mod tree;
use crate::graph::{Graph, Kind};
use eframe::egui::{Context, Vec2};
use std::{
    sync::{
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
pub struct Frame {
    pub pos: Vec<Vec2>,
    pub pinned: Vec<bool>,
    pub active: bool,
}
pub struct Worker {
    wake: SyncSender<()>,
    pending: Arc<Mutex<Pending>>,
    pub frame: Arc<Mutex<Option<Frame>>>,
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
    let domain = g.domains.iter().position(|s| s == &n.domain).unwrap_or(0) as f32
        * std::f32::consts::TAU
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
}
impl Pending {
    fn push(&mut self, c: Cmd) {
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
            }
        }
    }
}
impl Worker {
    pub fn send(&self, cmd: Cmd) {
        self.pending.lock().unwrap().push(cmd);
        // A full wake channel means a drain is already scheduled.
        let _ = self.wake.try_send(());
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
    forces: Forces,
    paused: bool,
    left: u32,
}
impl Sim {
    fn new(g: &Graph, old: &Saved, forces: Forces, paused: bool) -> (Self, bool) {
        let mut restored = 0;
        let (pos, pinned) = seeds(g)
            .into_iter()
            .zip(&g.nodes)
            .map(|(seed, n)| {
                old.get(&n.path)
                    .copied()
                    .inspect(|_| restored += 1)
                    .unwrap_or((seed, false))
            })
            .unzip();
        let cached = restored == g.nodes.iter().filter(|n| n.kind != Kind::Ghost).count();
        let shown: Vec<_> = g.nodes.iter().map(|n| n.kind == Kind::Note).collect();
        let sim = Self {
            velocity: vec![Vec2::ZERO; g.nodes.len()],
            radii: g.nodes.iter().map(|n| n.radius()).collect(),
            ids: (0..shown.len()).filter(|&i| shown[i]).collect(),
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
    fn apply(&mut self, g: &Graph, updates: Pending) {
        if let Some(value) = updates.paused {
            self.paused = value
        }
        if let Some(new) = updates.forces {
            self.forces = new;
            self.left = 140
        }
        if updates.reset {
            self.pos = seeds(g);
            self.pinned.fill(false);
            self.velocity.fill(Vec2::ZERO);
        }
        if updates.heat {
            self.left = HEAT
        }
        if let Some(v) = updates.visible.filter(|v| v != &self.shown) {
            self.shown = v;
            self.ids = (0..self.pos.len()).filter(|&i| self.shown[i]).collect();
            self.left = self.left.max(55)
        }
        for (i, (point, pin)) in updates.pins {
            self.pinned[i] = pin;
            if let Some(v) = point {
                self.pos[i] = v
            }
            self.velocity[i] = Vec2::ZERO;
            self.left = self.left.max(45)
        }
    }
    fn step(&mut self, g: &Graph) {
        let (pos, velocity, f) = (&mut self.pos, &mut self.velocity, self.forces);
        let tree = tree::Tree::build(pos, &self.radii, self.ids.clone());
        let temp = (self.left as f32 / 90.).min(1.);
        for &i in &self.ids {
            velocity[i] += (tree.force(0, i, pos, &self.radii, f.repel) - pos[i] * f.center) * temp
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
    std::thread::spawn(move || loop {
        let begin = Instant::now();
        let ready = if !sim.active() {
            if rx.recv().is_err() {
                return;
            }
            true
        } else {
            match rx.try_recv() {
                Ok(()) => true,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
                Err(std::sync::mpsc::TryRecvError::Empty) => false,
            }
        };
        if ready {
            let updates = std::mem::take(&mut *inbox.lock().unwrap());
            sim.apply(&g, updates);
        }
        if sim.active() {
            sim.step(&g);
        }
        *output.lock().unwrap() = Some(sim.frame());
        ctx.request_repaint();
        if let Some(d) = Duration::from_millis(15).checked_sub(begin.elapsed()) {
            std::thread::sleep(d)
        }
    });
    (
        Worker {
            wake,
            pending,
            frame,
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
}
