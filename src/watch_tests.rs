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

#[test]
fn watcher_debt_retains_dirty_paths_and_verify_across_incomplete_passes() {
    let mut debt = WatchDebt::default();
    let a = PathBuf::from("A.md");
    let b = PathBuf::from("B.md");
    debt.record_paths([a.clone()]);

    // A failed pass promotes verification debt and preserves attempted paths.
    let (paths, verify) = debt.snapshot();
    assert!(!verify);
    debt.finish_pass(&paths, Err("temporary error"));
    let (paths, verify) = debt.snapshot();
    assert!(verify);
    assert!(paths.contains(&a));

    // A partial (incomplete) pass keeps verification pending and keeps both old and new paths.
    debt.record_paths([b.clone()]);
    let (paths, _) = debt.snapshot();
    let partial = parse::Refresh {
        changed: 0,
        warnings: vec!["unreadable file".into()],
        media_changed: false,
        complete: false,
        verified: false,
    };
    debt.finish_pass(&paths, Ok(&partial));
    let (paths, verify) = debt.snapshot();
    assert!(verify);
    assert!(paths.contains(&a) && paths.contains(&b));

    // A complete but unverified pass cannot clear pending verification debt.
    let unverified = parse::Refresh {
        changed: 0,
        warnings: vec![],
        media_changed: false,
        complete: true,
        verified: false,
    };
    debt.finish_pass(&paths, Ok(&unverified));
    let (paths, verify) = debt.snapshot();
    assert!(verify);
    assert!(paths.contains(&a) && paths.contains(&b));

    // Only a complete, verified pass clears verification debt and paths.
    let verified_pass = parse::Refresh {
        changed: 0,
        warnings: vec![],
        media_changed: false,
        complete: true,
        verified: true,
    };
    debt.finish_pass(&paths, Ok(&verified_pass));
    let (paths, verify) = debt.snapshot();
    assert!(!verify);
    assert!(paths.is_empty());
}

#[cfg(windows)]
#[test]
fn incomplete_scan_reports_unverified_until_unreadable_file_recovers() {
    use std::os::windows::fs::OpenOptionsExt;

    let fixture = crate::fixture::Fixture::new();
    let a = fixture.0.join("A.md");
    let locked = fixture.0.join("Locked.md");
    fs::write(&a, "v1").unwrap();
    fs::write(&locked, "secret").unwrap();

    let mut files = parse::Files::new();
    let ok = parse::refresh_index(&fixture.0, &mut files, &[], true).unwrap();
    assert!(ok.complete && ok.verified);

    // Hold exclusive share_mode(0) so reading Locked.md fails during refresh.
    let guard = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(0)
        .open(&locked)
        .unwrap();
    let partial = parse::refresh_index(&fixture.0, &mut files, &[], true).unwrap();
    assert!(!partial.complete);
    assert!(!partial.verified);
    assert!(!partial.warnings.is_empty());

    drop(guard);
    let recovered = parse::refresh_index(&fixture.0, &mut files, &[], true).unwrap();
    assert!(recovered.complete && recovered.verified);
    assert!(recovered.warnings.is_empty());
}

#[test]
fn duplicate_save_and_line_ending_only_events_skip_redundant_rebuild() {
    let fixture = crate::fixture::Fixture::new();
    let note = fixture.0.join("Note.md");
    fs::write(&note, "hello\nworld").unwrap();
    let mut files = parse::Files::new();
    let initial = parse::refresh_index(&fixture.0, &mut files, &[], false).unwrap();
    assert_eq!(initial.changed, 1);

    // A duplicate watcher event for the exact same save is a proven no-op.
    let dup =
        parse::refresh_index(&fixture.0, &mut files, std::slice::from_ref(&note), false).unwrap();
    assert_eq!(dup.changed, 0);
    assert!(dup.complete);

    // Same normalized text and same-second timestamp (only CRLF line ending changed):
    // updates stamp without triggering a redundant graph rebuild.
    let stamp = fs::metadata(&note).unwrap().modified().unwrap();
    fs::write(&note, "hello\r\nworld").unwrap();
    fs::File::options()
        .write(true)
        .open(&note)
        .unwrap()
        .set_modified(stamp)
        .unwrap();
    let crlf_only =
        parse::refresh_index(&fixture.0, &mut files, std::slice::from_ref(&note), false).unwrap();
    assert_eq!(crlf_only.changed, 0);
    assert_eq!(files["Note.md"].stamp.1, "hello\r\nworld".len() as u64);

    // An actual text edit (even with the same byte length and restored timestamp) IS detected.
    fs::write(&note, "HELLO\r\nworld").unwrap();
    fs::File::options()
        .write(true)
        .open(&note)
        .unwrap()
        .set_modified(stamp)
        .unwrap();
    let real_edit =
        parse::refresh_index(&fixture.0, &mut files, std::slice::from_ref(&note), false).unwrap();
    assert_eq!(real_edit.changed, 1);
    assert_eq!(
        files["Note.md"].data.as_ref().unwrap().0.source.as_ref(),
        "HELLO\nworld"
    );
}
