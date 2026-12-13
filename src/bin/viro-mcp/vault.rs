use serde_json::{json, Value};
use std::path::PathBuf;
use viro::{
    graph::{filters::score, Graph, Kind, Node},
    obsidian_uri,
    parse::{refresh_index, Files},
};

pub struct Vault {
    root: PathBuf,
    files: Files,
    graph: Graph,
}

fn summary(n: &Node) -> Value {
    json!({"title":n.title,"path":n.path,"domain":n.domain,
        "incoming_count":n.incoming.len(),"outgoing_count":n.outgoing.len()})
}

impl Vault {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            files: Files::new(),
            graph: Graph::default(),
        }
    }

    // Only the launch argument selects a folder. Tool inputs are matched against
    // indexed keys, never opened as filesystem paths.
    pub fn refresh(&mut self) -> Result<usize, String> {
        let report = refresh_index(&self.root, &mut self.files, &[], true)?;
        if report.changed > 0 {
            self.graph = Graph::build(&self.files);
        }
        Ok(report.warnings.len())
    }
    fn notes(&self) -> &[Node] {
        &self.graph.nodes[..self.graph.notes]
    }

    pub fn search(&self, query: &str, limit: usize, offset: usize) -> Value {
        let q = query.to_lowercase().replace('\\', "/");
        let mut matches: Vec<_> = self
            .notes()
            .iter()
            .filter_map(|n| {
                let title = n.title.to_lowercase();
                let rank = if title == q || n.search == q {
                    0
                } else if let Some(s) = score(&title, &q) {
                    s + 1
                } else {
                    score(&n.search, &q)? + 1000
                };
                Some((rank, n))
            })
            .collect();
        matches.sort_by_key(|(r, _)| *r);
        let results: Vec<_> = matches
            .iter()
            .skip(offset)
            .take(limit)
            .map(|(_, n)| summary(n))
            .collect();
        json!({"total":matches.len(),"offset":offset,"matches":results})
    }

    pub fn get(&self, key: &str, preview: bool) -> Result<Value, Value> {
        let query = key.replace('\\', "/").to_lowercase();
        let stem = query.strip_suffix(".md").unwrap_or(&query);
        let suffix = format!("/{stem}.md");
        let exact = format!("{stem}.md");
        let mut choices: Vec<_> = self
            .notes()
            .iter()
            .enumerate()
            .filter(|(_, n)| n.search == exact || n.search.ends_with(&suffix))
            .collect();
        // A supplied full path wins over a longer path with the same suffix.
        if query.contains('/') || query.ends_with(".md") {
            if let Some(&hit) = choices.iter().find(|(_, n)| n.search == exact) {
                choices = vec![hit]
            }
        }
        let [(id, n)] = choices.as_slice() else {
            return Err(if choices.is_empty() {
                json!({"error":"Note not found. Use search_notes for title or path suggestions."})
            } else {
                json!({"error":"Ambiguous note. Retry with a complete vault-relative path including .md.",
                "candidates":choices.iter().map(|(_,n)|&n.path).collect::<Vec<_>>()})
            });
        };
        let links = |ids: &[usize], out: bool| {
            ids.iter().map(|&j|{
            let target=&self.graph.nodes[j];
            let pair=if out{(*id,j)}else{(j,*id)};
            let kind=match target.kind{Kind::Note=>"note",Kind::Ghost=>"unresolved",Kind::Attachment=>"attachment"};
            json!({"title":target.title,"path":target.path,"kind":kind,"occurrences":self.graph.occurrences[&pair].len()})
        }).collect::<Vec<_>>()
        };
        let mut data = summary(n);
        data["tags"] = json!(n.info.tags);
        data["conflict"] = json!(n.info.conflict);
        data["not_in_orin_count"] = json!(n.info.cuts);
        data["obsidian_uri"] = json!(obsidian_uri(&self.root, &n.path));
        if preview {
            data["preview"] = json!(n.info.preview)
        }
        data["incoming"] = json!(links(&n.incoming, false));
        data["outgoing"] = json!(links(&n.outgoing, true));
        Ok(data)
    }
}
