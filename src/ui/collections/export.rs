//! Stream a snapshot of the selected rows and visible fields to local app storage.
use super::*;
use std::{
    io::{self, Write},
    sync::atomic::{AtomicBool, Ordering},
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
) -> io::Result<()> {
    match format {
        Format::Csv => csv_line(&mut out, columns.iter().cloned())?,
        Format::Json => out.write_all(b"[")?,
    }
    for (j, &id) in rows.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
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
            if ui.button("Cancel export").clicked() {
                self.platform.exporting = None;
                self.platform.warning("Export canceled");
            }
            return;
        }
        ui.menu_button("Export", |ui| {
            ui.label("Visible fields and filtered rows · local app storage");
            for (ext, format) in [("csv", Format::Csv), ("json", Format::Json)] {
                if ui.button(ext.to_uppercase()).clicked() {
                    let graph = Arc::clone(&self.g);
                    let rows = self.library.rows.clone();
                    let columns: Vec<_> = self.ws.db.columns.iter().map(|p| p.0.clone()).collect();
                    let root = self.root.clone();
                    self.platform.exporting = Some(search::Job::new(move |cancel| {
                        let dir = cache::directory(&root).ok()?;
                        let stamp = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .ok()?
                            .as_nanos();
                        let name = format!("viro-records-{stamp}.{ext}");
                        let path = dir.join(&name);
                        let file = std::fs::File::create_new(&path).ok()?;
                        let result = stream(
                            io::BufWriter::new(&file),
                            format,
                            &graph,
                            &rows,
                            &columns,
                            cancel,
                        )
                        .and_then(|()| file.sync_all());
                        drop(file);
                        if result.is_err() || cancel.load(Ordering::Relaxed) {
                            // Only the newly created output belongs to this operation.
                            let _ = std::fs::remove_file(path);
                            return None;
                        }
                        Some(name)
                    }));
                    ui.close();
                }
            }
        });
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
        )
        .unwrap();
        assert_eq!(bytes, br#"[{"Title":"Second","Path":"Second.md"}]"#);
        assert!(stream(
            vec![],
            Format::Json,
            &g,
            &[1],
            &["Title".into()],
            &AtomicBool::new(true)
        )
        .is_err());
    }
}
