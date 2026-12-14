use super::*;
use std::{fs, time::Duration};
#[test]
fn detects_edits_preserves_other_files() {
    let fixture = crate::fixture::Fixture::new();
    let dir = fixture.0.clone();
    let a = dir.join("A.md");
    let b = dir.join("B.md");
    let hidden = dir.join(".ignored");
    fs::create_dir(&hidden).unwrap();
    fs::write(hidden.join("C.md"), "[[Missing]]").unwrap();
    fs::write(&a, "[[B]]").unwrap();
    fs::write(&b, "B text").unwrap();
    let feed = start(dir.clone(), Context::default());
    let receive = || {
        let start = std::time::Instant::now();
        loop {
            if let Some(update) = feed.take() {
                assert!(update.error.is_empty(), "{}", update.error);
                if let Some(g) = update.graph {
                    break g;
                }
            }
            assert!(start.elapsed() < Duration::from_secs(6));
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    let before = receive();
    assert_eq!(before.notes, 2);
    assert_eq!(before.missing, 0);
    fs::write(&a, "[[C]]").unwrap();
    let after = receive();
    assert_eq!(after.missing, 1);
    assert_eq!(after.nodes[1].info.preview, "B text");
    fs::write(&a, "[[B]] and [[B]]").unwrap();
    let last = receive();
    assert_eq!(last.links, 2);
    assert_eq!(last.missing, 0);

    let dot = dir.join(".draft.md");
    fs::write(&dot, "[[A]]").unwrap();
    assert_eq!(receive().notes, 3);
    fs::write(&dot, "[[Missing]]").unwrap();
    assert_eq!(receive().missing, 1);
    drop(feed);
}

#[test]
fn cancelled_rescan_does_not_commit_a_partial_inventory() {
    let root = crate::fixture::Fixture::new();
    let file = root.0.join("Primary.md");
    fs::write(&file, "original").unwrap();
    let mut files = parse::Files::new();
    parse::refresh_index(&root.0, &mut files, &[], false).unwrap();
    fs::write(file, "updated").unwrap();
    let stop = AtomicBool::new(true);
    assert!(parse::refresh_index_cancellable(&root.0, &mut files, &[], true, &stop).is_err());
    assert_eq!(
        &*files["Primary.md"].data.as_ref().unwrap().0.source,
        "original"
    );
    stop.store(false, Ordering::Relaxed);
    parse::refresh_index_cancellable(&root.0, &mut files, &[], true, &stop).unwrap();
    assert_eq!(
        &*files["Primary.md"].data.as_ref().unwrap().0.source,
        "updated"
    );
}

#[test]
fn full_reconciliation_matches_fresh_scan_after_missed_changes() {
    let dir = crate::fixture::Fixture::new();
    let mut files = parse::Files::new();
    let a = dir.0.join("A.md");
    let b = dir.0.join("B.md");
    let c = dir.0.join("C.md");
    fs::write(&a, "[[B]]").unwrap();
    fs::write(&b, "hello").unwrap();
    let verify = |files: &mut parse::Files| {
        let report = parse::refresh_index(&dir.0, files, &[], true).unwrap();
        let mut fresh = parse::Files::new();
        let expected = parse::refresh_index(&dir.0, &mut fresh, &[], true).unwrap();
        assert_eq!(report.warnings.len(), expected.warnings.len());
        let a = Graph::build(files);
        let b = Graph::build(&fresh);
        assert_eq!(a.edges, b.edges);
        assert_eq!(a.occurrences, b.occurrences);
        assert_eq!(a.missing, b.missing);
        assert_eq!(a.nodes.len(), b.nodes.len());
        for (u, v) in a.nodes.iter().zip(&b.nodes) {
            assert_eq!(u.path, v.path);
            assert_eq!(u.info.source, v.info.source);
            assert_eq!(u.outgoing, v.outgoing);
            assert_eq!(u.incoming, v.incoming);
        }
    };
    verify(&mut files);
    let stamp = fs::metadata(&a).unwrap().modified().unwrap();
    fs::write(&a, "[[C]]").unwrap();
    fs::File::options()
        .write(true)
        .open(&a)
        .unwrap()
        .set_modified(stamp)
        .unwrap();
    verify(&mut files);
    fs::rename(&b, &c).unwrap();
    verify(&mut files);
    fs::write(&c, [0xfe, 0xff]).unwrap();
    verify(&mut files);
    fs::write(&c, "fixed").unwrap();
    verify(&mut files);
    fs::remove_file(c).unwrap();
    verify(&mut files);
}
#[test]
fn attachment_edits_skip_graph_rebuild() {
    let fixture = crate::fixture::Fixture::new();
    let mut files = parse::Files::new();
    let path = fixture.0.join("photo.png");
    fs::write(&path, "test").unwrap();
    assert_eq!(
        parse::refresh_index(&fixture.0, &mut files, &[], false)
            .unwrap()
            .changed,
        1
    );
    fs::write(&path, "changed").unwrap();
    let report = parse::refresh_index(&fixture.0, &mut files, &[], false).unwrap();
    assert!(report.media_changed);
    assert_eq!(report.changed, 0);
    fs::write(fixture.0.join("note.md"), "![Photo](photo.png)").unwrap();
    let report = parse::refresh_index(&fixture.0, &mut files, &[], false).unwrap();
    assert!(!report.media_changed);
    fs::remove_file(path).unwrap();
    let report = parse::refresh_index(&fixture.0, &mut files, &[], false).unwrap();
    assert!(report.media_changed);
    assert_eq!(report.changed, 1);
}
