pub mod graph;
pub mod parse;
pub mod retrieval;
pub mod semantic;
use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use std::path::Path;
pub fn obsidian_uri(root: &Path, path: &str) -> String {
    let vault = root.file_name().unwrap_or_default().to_string_lossy();
    let path = path
        .len()
        .checked_sub(3)
        .and_then(|i| path.split_at_checked(i))
        .filter(|(_, ext)| ext.eq_ignore_ascii_case(".md"))
        .map_or(path, |(base, _)| base);
    format!(
        "obsidian://open?vault={}&file={}",
        utf8_percent_encode(&vault, NON_ALPHANUMERIC),
        utf8_percent_encode(path, NON_ALPHANUMERIC)
    )
}
