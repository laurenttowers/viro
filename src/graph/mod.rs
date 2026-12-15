pub mod filters;
use crate::parse::{Files, Index, Info};
use eframe::egui::Color32;
use std::{collections::HashMap, sync::OnceLock};
#[derive(PartialEq, Clone, Copy)]
pub enum Kind {
    Note,
    Attachment,
    Ghost,
}

#[test]
fn indexed_lookup_preserves_exact_and_unambiguous_case_rules() {
    use crate::parse::{scan, File};
    let files = [
        ("Case.md", "[[Missing]] [[Image.png]]"),
        ("case.md", ""),
        ("Été.md", ""),
    ]
    .into_iter()
    .map(|(p, text)| {
        (
            p.into(),
            File {
                stamp: (std::time::UNIX_EPOCH, 0),
                data: Some(scan(text)),
            },
        )
    })
    .chain([(
        "Image.png".into(),
        File {
            stamp: (std::time::UNIX_EPOCH, 0),
            data: None,
        },
    )])
    .collect();
    let graph = Graph::build(&files);
    for (i, n) in graph.nodes.iter().enumerate() {
        assert_eq!(graph.path_id(&n.path), Some(i));
    }
    assert_eq!(graph.path_id("CASE.MD"), None);
    assert_eq!(graph.path_id("ÉTÉ.MD"), graph.path_id("Été.md"));
    assert_eq!(graph.path_id("IMAGE.PNG"), graph.path_id("Image.png"));
    assert_eq!(graph.path_id("MISSING"), None);
    assert!(graph.path_id("Missing").is_some());
    assert!(graph.path_id("Image.png").is_some());
}
pub struct Node {
    pub path: String,
    pub title: String,
    pub domain: String,
    pub kind: Kind,
    pub info: Info,
    pub incoming: Vec<usize>,
    pub outgoing: Vec<usize>,
    pub search: String,
}
impl Node {
    fn new(path: &str, kind: Kind, info: Info) -> Self {
        let title = path.rsplit('/').next().unwrap();
        let title = if kind == Kind::Note {
            &title[..title.len() - 3]
        } else {
            title
        };
        Self {
            title: title.into(),
            search: path.to_lowercase(),
            domain: path.split_once('/').map_or("Root", |x| x.0).into(),
            path: path.into(),
            kind,
            info,
            incoming: vec![],
            outgoing: vec![],
        }
    }
    pub fn degree(&self) -> usize {
        self.incoming.len() + self.outgoing.len()
    }
    pub fn root(&self) -> bool {
        self.kind == Kind::Note && self.domain == "Root"
    }
    pub fn radius(&self) -> f32 {
        3.0 + 0.64 * (self.degree() as f32).sqrt() + if self.root() { 6. } else { 0. }
    }
    pub fn color(&self) -> Color32 {
        if self.kind == Kind::Ghost {
            return Color32::GRAY;
        }
        color(&self.domain)
    }
    pub fn neighbors(&self) -> impl Iterator<Item = usize> + '_ {
        self.incoming.iter().chain(&self.outgoing).copied()
    }
}
/// Per-domain colour overrides from `%LOCALAPPDATA%\\viro\\domains.json`, a JSON
/// object mapping a top-level folder name to `"#rrggbb"`. Read once per process;
/// a missing or malformed file leaves every domain on the generated palette.
fn domain_colors() -> &'static HashMap<String, Color32> {
    static COLORS: OnceLock<HashMap<String, Color32>> = OnceLock::new();
    COLORS.get_or_init(|| {
        std::env::var_os("LOCALAPPDATA")
            .map(|base| {
                std::path::Path::new(&base)
                    .join("viro")
                    .join("domains.json")
            })
            .and_then(|path| std::fs::read(path).ok())
            .map_or_else(HashMap::new, |bytes| parse_domain_colors(&bytes))
    })
}
fn parse_domain_colors(bytes: &[u8]) -> HashMap<String, Color32> {
    serde_json::from_slice::<HashMap<String, String>>(bytes)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(domain, hex)| Some((domain, Color32::from_hex(&hex).ok()?)))
        .collect()
}
pub fn color(domain: &str) -> Color32 {
    if let Some(&c) = domain_colors().get(domain) {
        return c;
    }
    let [r, g, b] = match domain {
        "Root" => [255; 3],
        _ => {
            // Stable across vaults and bounded even for very long domain names.
            let palette = [
                [149, 171, 203],
                [129, 193, 175],
                [213, 164, 134],
                [184, 158, 216],
                [139, 190, 213],
                [211, 150, 170],
                [191, 188, 133],
                [153, 185, 149],
            ];
            let key = domain
                .bytes()
                .take(64)
                .fold(0_u32, |h, b| (h ^ u32::from(b)).wrapping_mul(16777619));
            palette[(key >> 29) as usize]
        }
    };
    Color32::from_rgb(r, g, b)
}
#[test]
fn domain_colors_accept_hex_and_skip_bad_entries() {
    let colors = parse_domain_colors(br##"{"Notes": "#9b7bff", "Bad": "blue", "Short": "#12"}"##);
    assert_eq!(colors.get("Notes"), Some(&Color32::from_rgb(155, 123, 255)));
    assert!(!colors.contains_key("Bad"));
    assert!(parse_domain_colors(b"not json").is_empty());
}
/// Direction of links between an origin node and a peer node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PairDirection {
    None,
    Incoming,
    Outgoing,
    Both,
}
#[derive(Default)]
pub struct Graph {
    /// Resolver inventory. Only the note prefix shares IDs with `nodes`.
    pub files: std::sync::Arc<[String]>,
    pub nodes: Vec<Node>,
    pub edges: Vec<(usize, usize)>,
    pub occurrences: HashMap<(usize, usize), Vec<usize>>,
    pub notes: usize,
    pub links: usize,
    pub attachments: usize,
    pub missing: usize,
    pub domains: Vec<String>,
    // Sorted node IDs share the original strings, including case-colliding paths.
    path_order: Vec<usize>,
}
impl Graph {
    pub fn pair_direction(&self, origin: usize, peer: usize) -> PairDirection {
        let incoming = self.occurrences.contains_key(&(peer, origin));
        let outgoing = self.occurrences.contains_key(&(origin, peer));
        match (incoming, outgoing) {
            (true, true) => PairDirection::Both,
            (true, false) => PairDirection::Incoming,
            (false, true) => PairDirection::Outgoing,
            (false, false) => PairDirection::None,
        }
    }
    pub fn path_id(&self, path: &str) -> Option<usize> {
        if path.is_empty() {
            return None;
        }
        // Notes are already sorted by exact path. Keep this common case allocation-free.
        if let Ok(i) = self.nodes[..self.notes].binary_search_by(|n| n.path.as_str().cmp(path)) {
            return Some(i);
        }
        let folded = path.to_lowercase();
        let start = self
            .path_order
            .partition_point(|&i| self.nodes[i].search < folded);
        let mut candidate = None;
        let mut ambiguous = false;
        for &i in &self.path_order[start..] {
            let n = &self.nodes[i];
            if n.search != folded {
                break;
            }
            if n.path == path {
                return Some(i);
            }
            if n.kind != Kind::Ghost && candidate.replace(i).is_some() {
                ambiguous = true;
            }
        }
        candidate.filter(|_| !ambiguous)
    }
    pub fn build(files: &Files) -> Self {
        let mut paths: Vec<_> = files.keys().cloned().collect();
        paths.sort_unstable_by(|a, b| {
            files[b]
                .data
                .is_some()
                .cmp(&files[a].data.is_some())
                .then(a.cmp(b))
        });
        let index = Index::new(&paths);
        let mut g = Self::default();
        for p in &paths {
            if let Some((info, _)) = &files[p].data {
                g.nodes.push(Node::new(p, Kind::Note, info.clone()))
            }
        }
        g.notes = g.nodes.len();
        let mut extra = HashMap::new();

        for (i, p) in paths.iter().take(g.notes).enumerate() {
            for reference in &files[p].data.as_ref().unwrap().1 {
                let t = &reference.target;
                g.links += 1;
                let j = match index.resolve(i, reference.wiki, t) {
                    Some(j) if j < g.notes => j,
                    result => {
                        let (name, kind) = if let Some(j) = result {
                            g.attachments += 1;
                            (&paths[j], Kind::Attachment)
                        } else {
                            g.missing += 1;
                            (t, Kind::Ghost)
                        };
                        *extra
                            .entry((result, name.to_lowercase()))
                            .or_insert_with(|| {
                                g.nodes.push(Node::new(name, kind, Info::default()));
                                g.nodes.len() - 1
                            })
                    }
                };
                let offsets = g.occurrences.entry((i, j)).or_default();
                offsets.push(reference.offset);
                if offsets.len() == 1 {
                    g.nodes[i].outgoing.push(j);
                    g.nodes[j].incoming.push(i);
                    if i != j && !g.occurrences.contains_key(&(j, i)) {
                        g.edges.push((i, j))
                    }
                }
            }
        }
        g.domains = g
            .nodes
            .iter()
            .filter(|n| n.kind != Kind::Ghost)
            .map(|n| n.domain.clone())
            .collect();
        g.path_order = (0..g.nodes.len()).collect();
        g.path_order
            .sort_unstable_by_key(|&i| (&g.nodes[i].search, i));
        g.domains.sort();
        g.domains.dedup();
        g.files = paths.into();
        g
    }
    pub fn report(&self) {
        let conflicts = self
            .nodes
            .iter()
            .filter(|n| n.info.conflict.is_some())
            .count();
        let resolved = self.links - self.missing - self.attachments;
        println!("Notes: {}", self.notes);
        println!("Links: {}", self.links);
        println!("Resolved: {resolved}");
        println!("Unresolved: {}", self.missing);
        println!("Attachments: {}", self.attachments);
        println!("Conflict notes: {conflicts}");
        println!("Unique pairs: {}", self.edges.len());
        for n in self.nodes.iter().filter(|n| n.kind == Kind::Ghost) {
            println!("  {} <- {}", n.path, self.nodes[n.incoming[0]].path)
        }
    }
}

#[test]
fn pair_direction_classifies_exact_directed_pairs_even_with_self_links() {
    use crate::parse::{scan, File};
    let files = [
        ("Center.md", "[[Center]] [[Out]] [[Both]]"),
        ("In.md", "[[Center]]"),
        ("Out.md", "[[In]]"),
        ("Both.md", "[[Center]]"),
    ]
    .into_iter()
    .map(|(p, text)| {
        (
            p.into(),
            File {
                stamp: (std::time::UNIX_EPOCH, 0),
                data: Some(scan(text)),
            },
        )
    })
    .collect();
    let g = Graph::build(&files);
    let center = g.path_id("Center.md").unwrap();
    let inc = g.path_id("In.md").unwrap();
    let out = g.path_id("Out.md").unwrap();
    let both = g.path_id("Both.md").unwrap();
    assert_eq!(g.pair_direction(center, inc), PairDirection::Incoming);
    assert_eq!(g.pair_direction(center, out), PairDirection::Outgoing);
    assert_eq!(g.pair_direction(center, both), PairDirection::Both);
    assert_eq!(g.pair_direction(inc, both), PairDirection::None);
    assert_eq!(g.pair_direction(out, inc), PairDirection::Outgoing);
}
