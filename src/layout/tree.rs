use eframe::egui::Vec2;
#[derive(Default)]
struct Cell {
    mean: Vec2,
    count: usize,
    size: f32,
    max_radius: f32,
    children: [usize; 4],
    leaf_start: usize,
    leaf_end: usize,
}

#[derive(Default)]
pub struct Tree {
    cells: Vec<Cell>,
    order: Vec<usize>,
    scratch: Vec<usize>,
}
impl Tree {
    #[cfg(test)]
    pub fn build(pos: &[Vec2], r: &[f32], ids: Vec<usize>) -> Self {
        let mut tree = Self::default();
        tree.rebuild(pos, r, &ids);
        tree
    }
    pub fn rebuild(&mut self, pos: &[Vec2], r: &[f32], ids: &[usize]) {
        self.cells.clear();
        self.order.clear();
        self.order.extend_from_slice(ids);
        self.scratch.resize(ids.len(), 0);
        let bound = ids
            .iter()
            .fold(1f32, |m, &i| m.max(pos[i].abs().max_elem()));
        self.add(pos, r, 0, ids.len(), Vec2::ZERO, bound);
    }
    fn add(
        &mut self,
        pos: &[Vec2],
        r: &[f32],
        start: usize,
        end: usize,
        center: Vec2,
        half: f32,
    ) -> usize {
        let index = self.cells.len();
        let count = end - start;
        let mut cell = Cell {
            count,
            size: half * 2.,
            ..Default::default()
        };
        for &i in &self.order[start..end] {
            cell.mean += pos[i];
            cell.max_radius = cell.max_radius.max(r[i]);
        }
        cell.mean /= count.max(1) as f32;
        self.cells.push(Cell::default());
        if count <= 4 || half < 0.1 {
            cell.leaf_start = start;
            cell.leaf_end = end;
        } else {
            let mut counts = [0usize; 4];
            for &i in &self.order[start..end] {
                let p = pos[i];
                counts[(p.x > center.x) as usize + 2 * (p.y > center.y) as usize] += 1;
            }
            let starts = [
                start,
                start + counts[0],
                start + counts[0] + counts[1],
                start + counts[0] + counts[1] + counts[2],
            ];
            let mut cursor = starts;
            for &i in &self.order[start..end] {
                let p = pos[i];
                let q = (p.x > center.x) as usize + 2 * (p.y > center.y) as usize;
                self.scratch[cursor[q]] = i;
                cursor[q] += 1;
            }
            self.order[start..end].copy_from_slice(&self.scratch[start..end]);
            for k in 0..4 {
                if counts[k] > 0 {
                    let offset = Vec2::new(
                        if k & 1 == 0 { -0.5 } else { 0.5 },
                        if k < 2 { -0.5 } else { 0.5 },
                    );
                    cell.children[k] = self.add(
                        pos,
                        r,
                        starts[k],
                        starts[k] + counts[k],
                        center + offset * half,
                        half * 0.5,
                    );
                }
            }
        }
        self.cells[index] = cell;
        index
    }
    pub fn force(&self, k: usize, i: usize, pos: &[Vec2], r: &[f32], repel: f32) -> Vec2 {
        let c = &self.cells[k];
        let d = pos[i] - c.mean;
        let dist2 = d.length_sq();
        // Descend near cells so that collision tests use individual radii.
        if dist2 > (c.size * 1.45 + r[i] + c.max_radius + 3.).powi(2) {
            return d * (repel * c.count as f32 / dist2);
        }
        let mut f = Vec2::ZERO;
        for &j in &self.order[c.leaf_start..c.leaf_end] {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearly_coincident_positions_remain_finite() {
        let positions = [Vec2::ZERO, Vec2::splat(1e-30)];
        let radii = [3., 5.];
        let tree = Tree::build(&positions, &radii, vec![0, 1]);
        assert!(tree.force(0, 0, &positions, &radii, 18.).is_finite());
    }

    #[test]
    fn rebuild_reuses_buffers_and_matches_fresh_build() {
        let positions: Vec<Vec2> = (0..32)
            .map(|i| Vec2::new((i as f32 * 17.3).sin() * 120., (i as f32 * 9.7).cos() * 90.))
            .collect();
        let radii = vec![4.0; positions.len()];
        let ids: Vec<usize> = (0..positions.len()).collect();

        let mut tree = Tree::default();
        tree.rebuild(&positions, &radii, &ids);
        let cap_cells = tree.cells.capacity();
        let cap_order = tree.order.capacity();
        let cap_scratch = tree.scratch.capacity();

        tree.rebuild(&positions, &radii, &ids);
        assert_eq!(tree.cells.capacity(), cap_cells);
        assert_eq!(tree.order.capacity(), cap_order);
        assert_eq!(tree.scratch.capacity(), cap_scratch);

        let fresh = Tree::build(&positions, &radii, ids);
        for i in 0..positions.len() {
            assert_eq!(
                tree.force(0, i, &positions, &radii, 18.),
                fresh.force(0, i, &positions, &radii, 18.)
            );
        }
    }
}
