use serde_json::{json, Value};
use std::path::PathBuf;
use viro::retrieval::{self, accepts, aliases, metadata};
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
        // A file can be locked or rewritten without a timestamp change.
        // Withhold even metadata until every note can still be read.
        let report = refresh_index(&self.root, &mut self.files, &[], true)
            .map_err(|_| "Space unavailable".to_owned())?;
        if !report.complete || !report.verified {
            self.graph = Graph::default();
            self.files.clear();
            return Err(
                "Index incomplete. Results withheld until a verified scan completes.".into(),
            );
        }
        if report.changed > 0 || self.graph.files.len() != self.files.len() {
            self.graph = Graph::build(&self.files)
        }
        Ok(report.changed)
    }
    pub fn execute(&mut self, name: &str, a: &Value) -> Result<Value, Value> {
        match name {
            "get_note" => self.get(a["note"].as_str().unwrap(), a),
            "search_notes" => Ok(self.search(a["query"].as_str().unwrap().trim(), a)),
            _ => {
                let data = retrieval::run(&self.root, &self.graph, name, a)?;
                // Initial inference can be much slower than a file edit. Do not publish
                // results from a generation whose inputs have changed during that time.
                if (data["mode"] == "hybrid"
                    || data["mode"] == "semantic"
                    || data["fallback"].is_string())
                    && self.refresh() != Ok(0)
                {
                    return Err(
                        json!({"error":"Space changed or became inaccessible. Retry with a verified scan."}),
                    );
                }
                Ok(data)
            }
        }
    }
    fn notes(&self) -> &[Node] {
        &self.graph.nodes[..self.graph.notes]
    }

    pub fn search(&self, query: &str, a: &Value) -> Value {
        let limit = a["limit"].as_u64().unwrap_or(20) as usize;
        let offset = a["offset"].as_u64().unwrap_or(0) as usize;
        let q = query.to_lowercase().replace('\\', "/");
        let mut matches: Vec<_> = self
            .notes()
            .iter()
            .filter_map(|n| {
                if !accepts(n, a) {
                    return None;
                }
                let title = n.title.to_lowercase();
                let rank = if title == q || n.search == q {
                    0
                } else if a["aliases"] == true
                    && aliases(n).iter().any(|s| s.to_lowercase().contains(&q))
                {
                    1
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
            .map(|(_, n)| {
                let mut data = if a["compact"] == true {
                    json!({"path":n.path,"title":n.title})
                } else {
                    summary(n)
                };
                metadata(n, &mut data, a);
                data
            })
            .collect();
        json!({"total":matches.len(),"offset":offset,"matches":results})
    }

    pub fn get(&self, key: &str, a: &Value) -> Result<Value, Value> {
        let preview = a["include_preview"]
            .as_bool()
            .unwrap_or(a["compact"] != true);
        let links_limit = a["links_limit"].as_u64().unwrap_or(100) as usize;
        let links_offset = a["links_offset"].as_u64().unwrap_or(0) as usize;
        let incoming_offset = a["incoming_offset"]
            .as_u64()
            .map_or(links_offset, |x| x as usize);
        let outgoing_offset = a["outgoing_offset"]
            .as_u64()
            .map_or(links_offset, |x| x as usize);
        let normalized = key.trim().replace('\\', "/");
        let is_path_lookup =
            normalized.contains('/') || normalized.to_ascii_lowercase().ends_with(".md");
        let query = normalized.to_lowercase();
        let choices: Vec<_> = if is_path_lookup {
            let exact = if query.ends_with(".md") {
                query
            } else {
                format!("{query}.md")
            };
            self.notes()
                .iter()
                .enumerate()
                .filter(|(_, n)| n.search == exact)
                .collect()
        } else {
            let exact = format!("{query}.md");
            let suffix = format!("/{query}.md");
            self.notes()
                .iter()
                .enumerate()
                .filter(|(_, n)| {
                    n.search == exact
                        || n.search.ends_with(&suffix)
                        || a["aliases"] == true
                            && aliases(n).iter().any(|s| s.to_lowercase() == query)
                })
                .collect()
        };
        let [(id, n)] = choices.as_slice() else {
            return Err(if choices.is_empty() {
                json!({"error":"Note not found. Use search_notes for title or path suggestions."})
            } else {
                json!({
                    "error":"Ambiguous note. Retry with a complete space-relative path including .md.",
                    "candidates_total": choices.len(),
                    "candidates": choices.iter().take(100).map(|(_,n)|&n.path).collect::<Vec<_>>()
                })
            });
        };
        let links = |ids: &[usize], out: bool| {
            let (offset, field) = if out {
                (outgoing_offset, "outgoing_limit")
            } else {
                (incoming_offset, "incoming_limit")
            };
            let limit = if a["compact"] == true {
                0
            } else {
                a[field].as_u64().map_or(links_limit, |x| x as usize)
            };
            ids.iter().skip(offset).take(limit)
                .map(|&j| {
                    let target = &self.graph.nodes[j];
                    let pair = if out { (*id, j) } else { (j, *id) };
                    let kind = match target.kind {
                        Kind::Note => "note",
                        Kind::Ghost => "unresolved",
                        Kind::Attachment => "attachment",
                    };
                    json!({"title":target.title,"path":target.path,"kind":kind,"occurrences":self.graph.occurrences[&pair].len()})
                })
                .collect::<Vec<_>>()
        };
        let incoming = links(&n.incoming, false);
        let outgoing = links(&n.outgoing, true);
        let incoming_total = n.incoming.len();
        let outgoing_total = n.outgoing.len();
        let mut data = summary(n);
        data["tags"] = json!(n.info.tags);
        data["conflict"] = json!(n.info.conflict);
        data["not_in_orin_count"] = json!(n.info.cuts);
        data["obsidian_uri"] = json!(obsidian_uri(&self.root, &n.path));
        if preview {
            data["preview"] = json!(n.info.preview)
        }
        data["links_limit"] = json!(links_limit);
        data["links_offset"] = json!(links_offset);
        data["incoming_total"] = json!(incoming_total);
        data["outgoing_total"] = json!(outgoing_total);
        data["incoming_truncated"] =
            json!(incoming_offset.saturating_add(incoming.len()) < incoming_total);
        data["outgoing_truncated"] =
            json!(outgoing_offset.saturating_add(outgoing.len()) < outgoing_total);
        data["incoming"] = json!(incoming);
        data["outgoing"] = json!(outgoing);
        metadata(n, &mut data, a);
        data["incoming_offset"] = json!(incoming_offset);
        data["outgoing_offset"] = json!(outgoing_offset);
        Ok(data)
    }
}
