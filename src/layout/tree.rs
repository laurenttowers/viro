use eframe::egui::Vec2;
#[derive(Default)]
struct Cell {
    mean: Vec2,
    count: usize,
    size: f32,
    max_radius: f32,
    children: [usize; 4],
    leaf: Vec<usize>,
}

#[test]
fn nearly_coincident_positions_remain_finite() {
    let positions = [Vec2::ZERO, Vec2::splat(1e-30)];
    let radii = [3., 5.];
    let tree = Tree::build(&positions, &radii, vec![0, 1]);
    assert!(tree.force(0, 0, &positions, &radii, 18.).is_finite());
}
#[derive(Default)]
pub struct Tree(Vec<Cell>);
impl Tree {
    pub fn build(pos: &[Vec2], r: &[f32], ids: Vec<usize>) -> Self {
        let bound = ids
            .iter()
            .fold(1f32, |m, &i| m.max(pos[i].abs().max_elem()));
        let mut tree = Self::default();
        tree.add(pos, r, ids, Vec2::ZERO, bound);
        tree
    }
    fn add(&mut self, pos: &[Vec2], r: &[f32], ids: Vec<usize>, center: Vec2, half: f32) -> usize {
        let index = self.0.len();
        let count = ids.len();
        let mut cell = Cell {
            count,
            size: half * 2.,
            ..Default::default()
        };
        for &i in &ids {
            cell.mean += pos[i];
            cell.max_radius = cell.max_radius.max(r[i])
        }
        cell.mean /= count.max(1) as f32;
        self.0.push(Cell::default());
        if count <= 4 || half < 0.1 {
            cell.leaf = ids
        } else {
            let mut buckets: [Vec<usize>; 4] = Default::default();
            for i in ids {
                let p = pos[i];
                buckets[(p.x > center.x) as usize + 2 * (p.y > center.y) as usize].push(i)
            }
            for (k, b) in buckets.into_iter().enumerate() {
                if !b.is_empty() {
                    let offset = Vec2::new(
                        if k & 1 == 0 { -0.5 } else { 0.5 },
                        if k < 2 { -0.5 } else { 0.5 },
                    );
                    cell.children[k] = self.add(pos, r, b, center + offset * half, half * 0.5);
                }
            }
        }
        self.0[index] = cell;
        index
    }
    pub fn force(&self, k: usize, i: usize, pos: &[Vec2], r: &[f32], repel: f32) -> Vec2 {
        let c = &self.0[k];
        let d = pos[i] - c.mean;
        let dist2 = d.length_sq();
        // Descend near cells so that collision tests use individual radii.
        if dist2 > (c.size * 1.45 + r[i] + c.max_radius + 3.).powi(2) {
            return d * (repel * c.count as f32 / dist2);
        }
        let mut f = Vec2::ZERO;
        for &j in &c.leaf {
            if i != j {
                let mut delta = pos[i] - pos[j];
                if delta == Vec2::ZERO {
                    delta.x = if i < j { -0.1 } else { 0.1 }
                }
                let len = delta.length().max(0.001);
                let overlap = (r[i] + r[j] + 3. - len).max(0.);
                f += delta * (repel / (len * len + 16.) + overlap * 0.38 / len);
            }
        }
        for &child in &c.children {
            if child != 0 {
                f += self.force(child, i, pos, r, repel)
            }
        }
        f
    }
}
