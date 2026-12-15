use super::*;
use crate::graph::{filters::Filters, Graph};
fn targets(text: &str) -> Vec<String> {
    scan(text).1.into_iter().map(|r| r.target).collect()
}
#[test]
fn wiki_subpaths_aliases_and_tables() {
    assert_eq!(
        targets(r"[[A\|a]] [[B#heading]] ![[C#^block|x]] [[D^abc]] [[#local]] [[E.md]]"),
        ["A", "B", "C", "D", "E.md"]
    );
}
#[test]
fn skips_code_and_non_files() {
    assert_eq!(targets("~~~rs\n[[X]]\n~~~\n````\n[[Y]]\n```\n[[Z]]\n````\n`[[I]]` ``a`[[J]]`` [[ok]] [x](dir/) [[1,2],[3,4]] [a](#here) [b](mailto:a) [c](https://example.test) [d](obsidian:open)"),["ok"]);
}
#[test]
fn sibling_shortest_and_suffix() {
    let idx = Index::new(
        &[
            "X/INDEX.md",
            "Long/Work/Index.md",
            "Long/Work/a.md",
            "NotWork/INDEX.md",
            "B.md",
        ]
        .map(String::from),
    );
    assert_eq!(idx.resolve(2, true, "InDex.MD"), Some(1));
    assert_eq!(idx.resolve(4, true, "index"), Some(0));
    assert_eq!(idx.resolve(4, true, "work/index"), Some(1));
    assert_eq!(idx.resolve(4, true, "ork/index"), None);
}
#[test]
fn markdown_relative_encoded() {
    let idx = Index::new(&["docs/sub/A.md", "docs/a test.md", "docs/a (1).png"].map(String::from));
    let (_, links) = scan("[test](../a%20test.md#part) ![image](../a%20(1).png)");
    assert_eq!(links.len(), 2);
    for (i, link) in links.iter().enumerate() {
        assert_eq!(idx.resolve(0, link.wiki, &link.target), Some(i + 1))
    }
    assert_eq!(idx.resolve(0, false, "../../../docs/a test.md"), None);
}
#[test]
fn markdown_vault_root_and_shortest_paths_resolve_from_any_folder() {
    let idx = Index::new(&["A/src.md", "B/Note.md", "A/Local.md", "C/Local.md"].map(String::from));
    // Obsidian's "absolute path in vault" and "shortest path" link formats.
    assert_eq!(idx.resolve(0, false, "B/Note.md"), Some(1));
    assert_eq!(idx.resolve(0, false, "Note.md"), Some(1));
    assert_eq!(idx.resolve(0, false, "/B/Note.md"), Some(1));
    // A sibling still wins over a same-named note elsewhere.
    assert_eq!(idx.resolve(0, false, "Local.md"), Some(2));
    // Explicit ./ and ../ paths stay strictly relative.
    assert_eq!(idx.resolve(0, false, "./Note.md"), None);
    assert_eq!(idx.resolve(0, false, "../B/Note.md"), Some(1));
    assert_eq!(idx.resolve(0, false, "Missing.md"), None);
}
#[test]
fn marks_and_preview() {
    let (i,_)=scan("---\ntags: [A, b/c]\n---\n# Title #ignored\n> [!warning] Orin conflict 1 or 2\n#yes `#no` (not in Orin)\n<!-- tldr:start --> Body <!-- tldr:end -->");
    assert_eq!(i.tags, ["A", "b/c", "yes"]);
    assert_eq!(i.cuts, 1);
    assert_eq!(i.preview, "Body");
    assert!(i.conflict.unwrap().ends_with("1 or 2"));
}
#[test]
fn reciprocal_edges_and_local_depth() {
    let f = [
        ("A.md", "[[B]][[B]]"),
        ("B.md", "[[A]][[C]]"),
        ("C.md", "[[D]]"),
        ("D.md", "[[missing]]"),
    ]
    .into_iter()
    .map(|(p, s)| {
        (
            p.into(),
            File {
                stamp: (SystemTime::UNIX_EPOCH, 0),
                data: Some(scan(s)),
            },
        )
    })
    .collect();
    let g = Graph::build(&f);
    assert_eq!(g.nodes[0].degree(), 2);
    assert_eq!(g.edges.len(), 4);
    assert_eq!(g.links, 6);
    for depth in 1..=3 {
        let filter = Filters {
            local: true,
            depth,
            ..Default::default()
        };
        assert_eq!(
            filter.visible(&g, Some(0)).iter().filter(|v| **v).count(),
            depth + 1
        );
    }
}

#[test]
fn repeated_backlinks_keep_their_exact_source_locations() {
    let raw="# First\r\n    [[B|alias]] and [[B#part]]\r\n~~~\r\n# Ignored\r\n[[B]]\r\n~~~\r\n## Last\r\n[go](B.md)";
    let f = [("A.md", raw), ("B.md", "")]
        .into_iter()
        .map(|(name, text)| {
            (
                name.into(),
                File {
                    stamp: (SystemTime::UNIX_EPOCH, 0),
                    data: Some(scan(text)),
                },
            )
        })
        .collect();
    let g = Graph::build(&f);
    let info = &g.nodes[0].info;
    let refs = &g.occurrences[&(0, 1)];
    assert_eq!(refs.len(), 3);
    for (&pos, expected) in refs.iter().zip(["[[B|alias]]", "[[B#part]]", "[go](B.md)"]) {
        assert!(info.source[pos..].starts_with(expected))
    }
    assert_eq!(info.headings.len(), 2);
    assert_eq!(info.lines.partition_point(|&p| p <= refs[2]), 8);
}

#[test]
fn comments_escapes_and_metadata_keep_live_offsets() {
    let text="---\n# comment\ncolor: #ff8800\ntags: [real]\n---\n# Heading\n\\[[B]] <!-- [[B]]\n[[B]] --> é [[B]]";
    let (info, refs) = scan(text);
    assert_eq!(info.tags, ["real"]);
    assert_eq!(&*info.headings, &[text.find("# Heading").unwrap()]);
    assert_eq!(refs.len(), 1);
    assert_eq!(scan_document("<!-- [[B]] -->", true).1.len(), 1);
    assert_eq!(refs[0].offset, text.rfind("[[B]]").unwrap());
    assert_eq!(scan("---\n---\nBody").0.preview, "Body");
    assert_eq!(targets("[go](A%23B.md#Heading)"), ["A#B.md"]);
}
#[test]
fn saved_depth_is_bounded() {
    let filters: Filters = serde_json::from_str(r#"{"depth":1000000000}"#).unwrap();
    assert_eq!(filters.depth, 3);
}
#[test]
fn notes_in_any_common_encoding_are_indexed() {
    assert_eq!(decode("Café".into()), "Café");
    assert_eq!(decode(b"Caf\xe9 \x93q\x94".to_vec()), "Café “q”");
    let utf16le: Vec<u8> = [0xFF, 0xFE]
        .into_iter()
        .chain("Ñu".encode_utf16().flat_map(u16::to_le_bytes))
        .collect();
    assert_eq!(decode(utf16le), "Ñu");
    let utf16be: Vec<u8> = [0xFE, 0xFF]
        .into_iter()
        .chain("Ñu".encode_utf16().flat_map(u16::to_be_bytes))
        .collect();
    assert_eq!(decode(utf16be), "Ñu");

    let dir = std::env::temp_dir().join(format!("viro-encoding-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("latin.md"), b"Caf\xe9 [[Other]]").unwrap();
    std::fs::write(dir.join("Other.md"), "x").unwrap();
    let mut files = Files::new();
    let report = refresh_index(&dir, &mut files, &[], false).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    let (info, refs) = files["latin.md"].data.as_ref().unwrap();
    assert_eq!(info.source.as_ref(), "Café [[Other]]");
    assert_eq!(refs[0].target, "Other");
    std::fs::remove_dir_all(dir).unwrap();
}
