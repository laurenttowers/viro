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
    pub fn resolve(&self, src: usize, wiki: bool, target: &str) -> Option<usize> {
        let folder = dir(&self.lower[src]);
        let t = target.to_lowercase().replace('\\', "/");
        // Markdown paths are relative. Prevent traversal beyond the indexed root.
        if !wiki || t.starts_with("../") || t.starts_with("./") {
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
            return self
                .paths
                .get(&key)
                .or_else(|| self.paths.get(&format!("{key}.md")))
                .copied();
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
