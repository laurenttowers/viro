use super::{network::Client, registry::Entry, *};
use serde::de::{Error, SeqAccess, Visitor};
use sha2::{Digest, Sha256};
use std::io::{BufReader, Read};
const LIMIT: u64 = 8 * 1024 * 1024;
#[derive(Default)]
pub(super) struct Catalog {
    pub entries: Vec<Entry>,
    pub skipped: usize,
    pub offline: bool,
}
struct Entries;
impl<'de> Visitor<'de> for Entries {
    type Value = Catalog;
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a community registry array")
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> std::result::Result<Catalog, A::Error> {
        let mut list = Catalog::default();
        let mut seen = std::collections::HashSet::new();
        while let Some(value) = seq.next_element::<Json>()? {
            if list.entries.len() + list.skipped >= 20_000 {
                return Err(A::Error::custom("registry entry limit"));
            }
            match serde_json::from_value::<Entry>(value) {
                Ok(mut e) if e.valid() && seen.insert(e.id.clone()) => {
                    e.index();
                    list.entries.push(e)
                }
                _ => list.skipped += 1,
            }
        }
        if list.entries.is_empty() && list.skipped > 0 {
            return Err(A::Error::custom("no valid registry entries"));
        }
        Ok(list)
    }
}
impl<'de> Deserialize<'de> for Catalog {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        d.deserialize_seq(Entries)
    }
}
// Capture the bounded response while parsing, so the ETag always belongs to these exact bytes.
struct Capture<R> {
    reader: R,
    raw: Vec<u8>,
}
impl<R: Read> Read for Capture<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.reader.read(buf)?;
        self.raw.extend_from_slice(&buf[..n]);
        Ok(n)
    }
}
pub(super) fn parse(reader: impl Read) -> Result<(Catalog, Vec<u8>)> {
    let mut capture = Capture {
        reader: reader.take(LIMIT + 1),
        raw: vec![],
    };
    let list = serde_json::from_reader(BufReader::new(&mut capture))?;
    if capture.raw.len() as u64 > LIMIT {
        return Err("registry exceeds 8 MiB".into());
    }
    Ok((list, capture.raw))
}
pub(super) fn save(path: &Path, tag: &str, raw: &[u8]) -> Result<()> {
    if tag.len() > 1024 || !clean_display(tag) {
        return Err("invalid registry ETag".into());
    }
    cache::replace(path, |f| {
        writeln!(f, "{tag}")?;
        f.write_all(raw)
    })?;
    Ok(())
}
pub(super) fn load(path: &Path) -> Result<(String, String)> {
    let raw = read(path, LIMIT + 1025)?;
    let (tag, data) = raw.split_once('\n').ok_or("invalid registry cache")?;
    if tag.len() > 1024 || !clean_display(tag) {
        return Err("invalid registry ETag".into());
    }
    Ok((tag.into(), data.into()))
}
pub(super) fn refresh(client: &Client, url: &str, dir: &Path) -> Result<Catalog> {
    network::validate(&url::Url::parse(url)?, false)?;
    let path = dir.join(format!(
        "registry-{:x}.cache",
        Sha256::digest(url.as_bytes())
    ));
    let cached = load(&path).ok();
    let tag = cached
        .as_ref()
        .map(|(tag, _)| tag.as_str())
        .filter(|s| !s.is_empty());
    let response = client.get(url, false, tag);
    match response {
        Ok(res) if res.status() == 200 => {
            let etag = res
                .headers()
                .get("etag")
                .and_then(|s| s.to_str().ok())
                .unwrap_or_default()
                .to_owned();
            let (list, raw) = parse(res.into_body().into_reader())?;
            save(&path, &etag, &raw)?;
            Ok(list)
        }
        Ok(res) if res.status() == 404 => Err("registry not found".into()),
        other => {
            let Some((_, raw)) = cached else {
                other?;
                return Err("missing registry cache".into());
            };
            let (mut list, _) = parse(raw.as_bytes())?;
            list.offline = other.is_err();
            Ok(list)
        }
    }
}
