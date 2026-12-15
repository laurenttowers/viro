use std::collections::HashMap;
pub struct Index {
    paths: HashMap<String, usize>,
    names: HashMap<String, Vec<usize>>,
    lower: Vec<String>,
}
fn stem(s: &str) -> &str {
    s.strip_suffix(".md").unwrap_or(s)
}
fn dir(s: &str) -> &str {
    s.rsplit_once('/').map_or("", |x| x.0)
}
impl Index {
    pub fn new(paths: &[String]) -> Self {
        let lower: Vec<_> = paths.iter().map(|p| p.to_lowercase()).collect();
        let mut names = HashMap::<String, Vec<usize>>::new();
        let mut exact = HashMap::new();
        for (i, p) in lower.iter().enumerate() {
            exact.insert(p.clone(), i);
            names
                .entry(stem(p.rsplit('/').next().unwrap()).into())
                .or_default()
                .push(i)
        }
        Self {
            paths: exact,
            names,
            lower,
        }
    }
    /// Resolves `t` (lowercase, forward slashes) against `folder`, or against
    /// the vault root when it starts with `/`. Never climbs above the root.
    fn relative(&self, folder: &str, t: &str) -> Option<usize> {
        let mut parts: Vec<_> = folder.split('/').filter(|x| !x.is_empty()).collect();
        if t.starts_with('/') {
            parts.clear()
        }
        for part in t.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    parts.pop()?;
                }
                _ => parts.push(part),
            }
        }
        let key = parts.join("/");
        self.paths
            .get(&key)
            .or_else(|| self.paths.get(&format!("{key}.md")))
            .copied()
    }
    pub fn resolve(&self, src: usize, wiki: bool, target: &str) -> Option<usize> {
        self.resolve_in_folder(dir(&self.lower[src]), wiki, target)
    }
    pub fn resolve_from(&self, source_path: &str, wiki: bool, target: &str) -> Option<usize> {
        let source = source_path.to_lowercase().replace('\\', "/");
        self.resolve_in_folder(dir(&source), wiki, target)
    }
    fn resolve_in_folder(&self, folder: &str, wiki: bool, target: &str) -> Option<usize> {
        let t = target.to_lowercase().replace('\\', "/");
        // Explicitly relative paths resolve only from the linking note.
        if t.starts_with("../") || t.starts_with("./") {
            return self.relative(folder, &t);
        }
        // Markdown links are tried relative to the note first. Obsidian also
        // writes them as vault-root or shortest paths, which the name lookup
        // below resolves from anywhere.
        if !wiki {
            if let Some(i) = self.relative(folder, &t) {
                return Some(i);
            }
        }
        // Compare complete suffix components, then prefer siblings and the shortest path.
        let key = stem(t.trim_start_matches('/'));
        self.names
            .get(key.rsplit('/').next()?)?
            .iter()
            .copied()
            .filter(|&i| {
                let p = stem(&self.lower[i]);
                p.strip_suffix(key)
                    .is_some_and(|prefix| prefix.is_empty() || prefix.ends_with('/'))
                    && (!t.ends_with(".md") || self.lower[i].ends_with(".md"))
            })
            .min_by_key(|&i| {
                let p = &self.lower[i];
                (dir(p) != folder, p.len(), i)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_from_matches_all_file_index_including_unlinked_attachments() {
        let files = vec![
            "Drafts/Signal.md".to_owned(),
            "History/Diagram.md".to_owned(),
            "Drafts/Diagram".to_owned(),
        ];
        let index = Index::new(&files);
        assert_eq!(
            index.resolve_from("Drafts/Signal.md", true, "Diagram"),
            Some(2),
            "sibling attachment wins short spelling"
        );
        assert_eq!(
            index.resolve_from("Drafts/Signal.md", true, "History/Diagram"),
            Some(1)
        );
        assert_eq!(
            index.resolve_from("Drafts/Unsaved.md", true, "History/Diagram"),
            Some(1)
        );
        assert_eq!(
            index.resolve_from("Drafts/Unsaved.md", false, "../History/Diagram.md"),
            Some(1)
        );
    }
}
