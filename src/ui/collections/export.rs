//! Stream a snapshot of the selected rows and visible fields to local app storage.
use super::*;
use std::{
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};

#[derive(Clone, Copy)]
enum Format {
    Csv,
    Json,
}
fn csv_line(out: &mut impl Write, values: impl Iterator<Item = String>) -> io::Result<()> {
    for (i, cell) in values.enumerate() {
        if i > 0 {
            out.write_all(b",")?
        }
        // Spreadsheet applications may evaluate formula prefixes even inside CSV quotes.
        let guard = if cell.trim_start().starts_with(['=', '+', '-', '@'])
            || cell.starts_with(['\t', '\r', '\n'])
        {
            "'"
        } else {
            ""
        };
        write!(out, "\"{}{}\"", guard, cell.replace('"', "\"\""))?;
    }
    out.write_all(b"\r\n")
}
fn stream(
    mut out: impl Write,
    format: Format,
    graph: &Graph,
    rows: &[usize],
    columns: &[String],
    cancel: &AtomicBool,
    gate: Option<&update::Cancel>,
) -> io::Result<()> {
    let is_cancelled =
        || cancel.load(Ordering::Acquire) || gate.is_some_and(update::Cancel::cancelled);
    match format {
        Format::Csv => csv_line(&mut out, columns.iter().cloned())?,
        Format::Json => out.write_all(b"[")?,
    }
    for (j, &id) in rows.iter().enumerate() {
        if is_cancelled() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let n = &graph.nodes[id];
        let props = search::properties(&n.info.source);
        let values = columns.iter().map(|key| value(n, &props, key));
        match format {
            Format::Csv => csv_line(&mut out, values)?,
            Format::Json => {
                if j > 0 {
                    out.write_all(b",")?
                }
                use serde::ser::{SerializeMap, Serializer};
                let mut json = serde_json::Serializer::new(&mut out);
                let mut record = json.serialize_map(Some(columns.len()))?;
                for (key, v) in columns.iter().zip(values) {
                    record.serialize_entry(key, &v)?;
                }
                record.end()?;
            }
        }
    }
    if matches!(format, Format::Json) {
        out.write_all(b"]")?
    }
    out.flush()
}

/// Atomically publishes `staged` to `target` without replacing an existing file.
fn publish_new(staged: &Path, target: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::MoveFileExW;
        let src: Vec<u16> = staged
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let dst: Vec<u16> = target
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: Both pointers are valid NUL-terminated UTF-16 paths; flags=0 forbids overwrite.
        let ok = unsafe { MoveFileExW(src.as_ptr(), dst.as_ptr(), 0) };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        std::fs::hard_link(staged, target)?;
        let _ = std::fs::remove_file(staged);
        Ok(())
    }
}

fn create_stage(dir: &Path) -> io::Result<(PathBuf, std::fs::File)> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    loop {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let tmp = dir.join(format!(".viro-export-{}.{}.tmp", std::process::id(), n));
        match std::fs::File::create_new(&tmp) {
            Ok(file) => return Ok((tmp, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
}

struct ExportSpec<'a> {
    format: Format,
    graph: &'a Graph,
    rows: &'a [usize],
    columns: &'a [String],
}

fn stage_and_publish(
    dir: &Path,
    spec: &ExportSpec<'_>,
    cancel: &AtomicBool,
    gate: &update::Cancel,
    publish: impl FnOnce(&Path) -> io::Result<String>,
) -> io::Result<String> {
    let (tmp, file) = create_stage(dir)?;
    let write_res = stream(
        io::BufWriter::new(&file),
        spec.format,
        spec.graph,
        spec.rows,
        spec.columns,
        cancel,
        Some(gate),
    )
    .and_then(|()| file.sync_all());
    drop(file);
    let result = match write_res {
        Ok(()) => {
            if cancel.load(Ordering::Acquire) || !gate.commit() {
                Err(io::ErrorKind::Interrupted.into())
            } else {
                publish(&tmp)
            }
        }
        Err(e) => Err(e),
    };
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

fn export_to_dir(
    dir: &Path,
    spec: &ExportSpec<'_>,
    ext: &str,
    cancel: &AtomicBool,
    gate: &update::Cancel,
) -> io::Result<String> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| io::Error::other("system clock before unix epoch"))?
        .as_nanos();
    stage_and_publish(dir, spec, cancel, gate, |tmp| {
        for attempt in 0u32..16 {
            let name = if attempt == 0 {
                format!("viro-records-{stamp}.{ext}")
            } else {
                format!("viro-records-{stamp}-{attempt}.{ext}")
            };
            let target = dir.join(&name);
            match publish_new(tmp, &target) {
                Ok(()) => return Ok(name),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "export destination already exists",
        ))
    })
}
impl App {
    pub(in crate::ui) fn poll_records_export(&mut self, ctx: &Context) {
        if let Some(result) = self
            .platform
            .exporting
            .as_ref()
            .and_then(|job| job.poll(ctx))
        {
            self.platform.exporting = None;
            match result {
                Some(name) => self
                    .platform
                    .notify(&format!("Saved {name} · Settings → Space"), false),
                None => self
                    .platform
                    .notify("Record export failed. Check storage access.", true),
            }
        }
    }
    pub(super) fn export_menu(&mut self, ui: &mut Ui) {
        if self.platform.exporting.is_some() {
            ui.spinner();
            if ui_button(ui, "Cancel export", ButtonVariant::Danger).clicked() {
                self.platform.exporting = None;
                self.platform.warning("Export canceled");
            }
            return;
        }
        ui_menu_button(
            ui,
            Some(Icon::External),
            "Export",
            ButtonVariant::Secondary,
            |ui| {
                self.refresh_records();
                ui_menu_section(ui, "EXPORT VISIBLE ROWS");
                for (ext, format) in [("csv", Format::Csv), ("json", Format::Json)] {
                    if ui_menu_item(
                        ui,
                        Some(Icon::External),
                        &format!("Export as {}", ext.to_uppercase()),
                        "",
                        false,
                        !self.library.rows.is_empty(),
                    )
                    .on_hover_text("Visible fields and filtered rows · local app storage")
                    .clicked()
                    {
                        let graph = Arc::clone(&self.g);
                        let rows = self.library.rows.clone();
                        let columns: Vec<_> =
                            self.ws.db.columns.iter().map(|p| p.0.clone()).collect();
                        let root = self.root.clone();
                        self.platform.exporting = Some(search::Job::new(move |cancel| {
                            let dir = cache::directory(&root).ok()?;
                            let gate = update::Cancel::default();
                            let spec = ExportSpec {
                                format,
                                graph: &graph,
                                rows: &rows,
                                columns: &columns,
                            };
                            export_to_dir(&dir, &spec, ext, cancel, &gate).ok()
                        }));
                        ui.close();
                    }
                }
            },
        );
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn csv_escapes_quotes_and_spreadsheet_formulas() {
        let mut bytes = vec![];
        csv_line(
            &mut bytes,
            ["x,\"y\"", " =1+1"].into_iter().map(str::to_string),
        )
        .unwrap();
        assert_eq!(bytes, b"\"x,\"\"y\"\"\",\"' =1+1\"\r\n");
    }
    #[test]
    fn json_uses_only_requested_rows_and_columns() {
        let files = ["First.md", "Second.md"]
            .into_iter()
            .map(|p| {
                (
                    p.into(),
                    crate::parse::File {
                        stamp: (std::time::UNIX_EPOCH, 0),
                        data: Some(crate::parse::scan("private body")),
                    },
                )
            })
            .collect();
        let g = Graph::build(&files);
        let mut bytes = vec![];
        stream(
            &mut bytes,
            Format::Json,
            &g,
            &[1],
            &["Title".into()],
            &AtomicBool::new(false),
            None,
        )
        .unwrap();
        assert_eq!(bytes, br#"[{"Title":"Second"}]"#);
        bytes.clear();
        stream(
            &mut bytes,
            Format::Json,
            &g,
            &[1],
            &["Title".into(), "Path".into()],
            &AtomicBool::new(false),
            None,
        )
        .unwrap();
        assert_eq!(bytes, br#"[{"Title":"Second","Path":"Second.md"}]"#);
        assert!(stream(
            vec![],
            Format::Json,
            &g,
            &[1],
            &["Title".into()],
            &AtomicBool::new(true),
            None,
        )
        .is_err());
    }

    #[test]
    fn staged_export_publishes_atomically_never_overwrites_and_cleans_up_on_cancel() {
        let dir = crate::fixture::Fixture::new();
        let files = [("Alpha.md", "hello"), ("Beta.md", "world")]
            .into_iter()
            .map(|(p, body)| {
                (
                    p.into(),
                    crate::parse::File {
                        stamp: (std::time::UNIX_EPOCH, 0),
                        data: Some(crate::parse::scan(body)),
                    },
                )
            })
            .collect();
        let g = Graph::build(&files);
        let cols = vec!["Title".into(), "Path".into()];

        // Cancelled via gate before commit leaves zero files (no partial final or temp).
        let cancelled_gate = update::Cancel::default();
        assert!(cancelled_gate.cancel());
        let all_spec = ExportSpec {
            format: Format::Json,
            graph: &g,
            rows: &[0, 1],
            columns: &cols,
        };
        assert!(export_to_dir(
            &dir.0,
            &all_spec,
            "json",
            &AtomicBool::new(false),
            &cancelled_gate,
        )
        .is_err());
        assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 0);

        // Successful staged export publishes complete output and leaves no temp files.
        let gate = update::Cancel::default();
        let one_spec = ExportSpec {
            format: Format::Json,
            graph: &g,
            rows: &[0],
            columns: &cols,
        };
        let name =
            export_to_dir(&dir.0, &one_spec, "json", &AtomicBool::new(false), &gate).unwrap();
        assert!(gate.committed());
        assert!(!gate.cancel());
        assert_eq!(
            std::fs::read(dir.0.join(&name)).unwrap(),
            br#"[{"Title":"Alpha","Path":"Alpha.md"}]"#
        );
        assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 1);

        // Publishing onto an existing target fails without overwriting and cleans up temp.
        let existing = dir.0.join("existing.json");
        std::fs::write(&existing, b"keep-me").unwrap();
        let err = stage_and_publish(
            &dir.0,
            &one_spec,
            &AtomicBool::new(false),
            &update::Cancel::default(),
            |tmp| {
                publish_new(tmp, &existing)?;
                Ok("existing.json".into())
            },
        )
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&existing).unwrap(), b"keep-me");
        let entries: Vec<_> = std::fs::read_dir(&dir.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(!entries.iter().any(|n| n.ends_with(".tmp")), "{entries:?}");
    }
}
