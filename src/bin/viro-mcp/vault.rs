use serde_json::{json, Value};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use viro::{
    graph::{filters::score, Graph, Kind, Node},
    obsidian_uri,
    parse::{refresh_index, Files},
};

pub struct Vault {
    root: PathBuf,
    files: Files,
    graph: Graph,
    /// When file contents were last compared, not just timestamps.
    verified: Option<Instant>,
    verify_every: Duration,
    /// Set whenever a refresh fails or returns an incomplete inventory;
    /// results are withheld until a complete, verified scan rebuilds `graph`.
    needs_verified_rebuild: bool,
}
/// Timestamps catch normal edits; contents are re-read now and then to catch
/// tools that restore a file's modification time. `VIRO_MCP_VERIFY_SECONDS`
/// overrides the interval; 0 re-reads on every call.
fn verify_every() -> Duration {
    let seconds = std::env::var("VIRO_MCP_VERIFY_SECONDS")
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(300);
    Duration::from_secs(seconds)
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
            verified: None,
            verify_every: verify_every(),
            needs_verified_rebuild: true,
        }
    }

    // Only the launch argument selects a folder. Tool inputs are matched against
    // indexed keys, never opened as filesystem paths.
    pub fn refresh(&mut self) -> Result<usize, String> {
        // Each tool call refreshes, so a full content read on every call
        // costs about a second on a 20k-note vault.
        let verify = self.needs_verified_rebuild
            || self
                .verified
                .is_none_or(|t| t.elapsed() >= self.verify_every);
        let report = match refresh_index(&self.root, &mut self.files, &[], verify) {
            Ok(report) => report,
            Err(e) => {
                self.needs_verified_rebuild = true;
                return Err(e);
            }
        };
        if !report.complete {
            self.needs_verified_rebuild = true;
            let detail = report
                .warnings
                .first()
                .cloned()
                .unwrap_or_else(|| "incomplete scan".into());
            return Err(format!(
                "Index incomplete ({} warnings): {detail}. Results withheld until a verified scan completes.",
                report.warnings.len()
            ));
        }
        if self.needs_verified_rebuild {
            if !report.verified {
                return Err(
                    "Index recovery requires a verified scan before returning results.".into(),
                );
            }
            self.graph = Graph::build(&self.files);
            self.needs_verified_rebuild = false;
        } else if report.changed > 0 {
            self.graph = Graph::build(&self.files);
        }
        if report.verified {
            self.verified = Some(Instant::now());
        }
        Ok(0)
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

    pub fn get(
        &self,
        key: &str,
        preview: bool,
        links_limit: usize,
        links_offset: usize,
    ) -> Result<Value, Value> {
        if self.needs_verified_rebuild {
            return Err(
                json!({"error":"Index incomplete. Results withheld until a verified scan completes."}),
            );
        }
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
                .filter(|(_, n)| n.search == exact || n.search.ends_with(&suffix))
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
            ids.iter()
                .skip(links_offset)
                .take(links_limit)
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
            json!(links_offset.saturating_add(incoming.len()) < incoming_total);
        data["outgoing_truncated"] =
            json!(links_offset.saturating_add(outgoing.len()) < outgoing_total);
        data["incoming"] = json!(incoming);
        data["outgoing"] = json!(outgoing);
        Ok(data)
    }
}
