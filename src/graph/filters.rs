use super::{Graph, Kind};
use std::collections::HashSet;
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Filters {
    pub hidden: HashSet<String>,
    pub attachments: bool,
    pub ghosts: bool,
    pub orphans: bool,
    pub tag: String,
    pub min: usize,
    pub local: bool,
    #[serde(deserialize_with = "read_depth")]
    pub depth: usize,
}
fn read_depth<'de, D: serde::Deserializer<'de>>(d: D) -> Result<usize, D::Error> {
    Ok(<usize as serde::Deserialize>::deserialize(d)?.clamp(1, 3))
}
impl Default for Filters {
    fn default() -> Self {
        Self {
            hidden: HashSet::new(),
            attachments: false,
            ghosts: false,
            orphans: true,
            tag: String::new(),
            min: 0,
            local: false,
            depth: 1,
        }
    }
}
impl Filters {
    pub fn visible(&self, g: &Graph, selected: Option<usize>) -> Vec<bool> {
        let tag = self.tag.trim().trim_start_matches('#').to_lowercase();
        let allowed: Vec<_> = g
            .nodes
            .iter()
            .map(|n| {
                (n.kind == Kind::Ghost || !self.hidden.contains(&n.domain))
                    && match n.kind {
                        Kind::Attachment => self.attachments,
                        Kind::Ghost => self.ghosts,
                        Kind::Note => {
                            (self.orphans || n.degree() > 0)
                                && n.degree() >= self.min
                                && (tag.is_empty()
                                    || n.info.tags.iter().any(|s| s.to_lowercase().contains(&tag)))
                        }
                    }
            })
            .collect();
        if let Some(i) = selected.filter(|_| self.local) {
            let mut seen = vec![false; allowed.len()];
            seen[i] = true;
            let mut frontier = vec![i];
            for _ in 0..self.depth.min(3) {
                if frontier.is_empty() {
                    break;
                }
                let mut next = vec![];
                for u in frontier {
                    for j in g.nodes[u].neighbors() {
                        if allowed[j] && !seen[j] {
                            seen[j] = true;
                            next.push(j)
                        }
                    }
                }
                frontier = next
            }
            seen
        } else {
            allowed
        }
    }
}
pub fn score(s: &str, q: &str) -> Option<i32> {
    let mut last = 0;
    let mut cost = 0;
    for c in q.chars() {
        let gap = s[last..].find(c)?;
        cost += gap as i32;
        last += gap + c.len_utf8()
    }
    Some(cost * 4 + s.len() as i32)
}
