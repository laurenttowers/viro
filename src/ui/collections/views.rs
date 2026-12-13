//! Read-only projections of a filtered collection. All dates use strict Gregorian ISO syntax.
use super::*;
use std::collections::BTreeMap;
#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub(super) struct Projection {
    pub date_key: String,
    pub lane_key: String,
    pub card: String,
    pub secondary: String,
    pub secondary_reverse: bool,
    pub aliases: BTreeMap<String, String>,
    pub freeze: bool,
    pub rules: Group,
}
#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub(super) struct Group {
    any: bool,
    conditions: Vec<(String, String)>,
    children: Vec<Group>,
}
impl Group {
    pub(super) fn active(&self) -> bool {
        self.conditions
            .iter()
            .any(|(key, _)| !key.trim().is_empty())
            || self.children.iter().any(Group::active)
    }
    pub fn matches(&self, n: &Node, props: &[(String, String)]) -> bool {
        let mut terms = self
            .conditions
            .iter()
            .filter(|(key, _)| !key.trim().is_empty())
            .map(|(key, v)| {
                let field = value(n, props, key.trim());
                if v.is_empty() {
                    field.is_empty()
                } else {
                    field.to_lowercase().contains(&v.to_lowercase())
                }
            })
            .chain(self.children.iter().map(|g| g.matches(n, props)))
            .peekable();
        if self.any {
            terms.peek().is_none() || terms.any(|v| v)
        } else {
            terms.all(|v| v)
        }
    }
    fn edit(&mut self, ui: &mut Ui, depth: usize) {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.any, false, "AND");
            ui.selectable_value(&mut self.any, true, "OR");
            if self.conditions.len() < 8 && ui.small_button("+ Rule").clicked() {
                self.conditions.push(("Tags".into(), String::new()));
            }
            if depth < 3 && self.children.len() < 3 && ui.small_button("+ Group").clicked() {
                self.children.push(Default::default());
            }
        });
        self.conditions.retain_mut(|(key, v)| {
            ui.horizontal(|ui| {
                ui.add(
                    TextEdit::singleline(key)
                        .desired_width(80.)
                        .char_limit(64)
                        .hint_text("Property"),
                );
                ui.add(
                    TextEdit::singleline(v)
                        .desired_width(92.)
                        .char_limit(120)
                        .hint_text("Contains"),
                );
                !ui.small_button("×").clicked()
            })
            .inner
        });
        let mut index = 0;
        self.children.retain_mut(|g| {
            index += 1;
            ui.indent(index, |ui| {
                g.edit(ui, depth + 1);
                !ui.small_button("Remove group").clicked()
            })
            .inner
        });
    }
}
impl Projection {
    pub fn edit(&mut self, ui: &mut Ui) {
        ui.set_max_width(360.);
        for (caption, v, hint) in [
            ("Date", &mut self.date_key, "date"),
            ("Kanban", &mut self.lane_key, "status"),
            ("Card detail", &mut self.card, "Tags"),
            ("Then sort by", &mut self.secondary, "Title"),
        ] {
            ui.horizontal(|ui| {
                ui.label(caption);
                ui.add(
                    TextEdit::singleline(v)
                        .hint_text(hint)
                        .desired_width(140.)
                        .char_limit(64),
                );
            });
        }
        if !self.secondary.trim().is_empty() {
            ui.checkbox(&mut self.secondary_reverse, "Descending secondary sort");
        }
        ui.checkbox(&mut self.freeze, "Freeze first table column");
        ui.label("Match properties · empty value means missing");
        ScrollArea::vertical()
            .max_height(280.)
            .show(ui, |ui| self.rules.edit(ui, 0));
    }
}
fn days(y: u32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            28 + u32::from(y.is_multiple_of(4) && (!y.is_multiple_of(100) || y.is_multiple_of(400)))
        }
        _ => 0,
    }
}
fn parse(raw: &str) -> Result<(u32, u32, u32), &'static str> {
    let s = raw.trim();
    let s = if let Some((date, time)) = s.split_once('T') {
        // Group by the date as written. A zone offset never changes the bucket.
        static ISO_TIME: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
        let valid = ISO_TIME.get_or_init(||regex::Regex::new(r"^(?:[01][0-9]|2[0-3]):[0-5][0-9](?::[0-5][0-9](?:\.[0-9]+)?)?(?:Z|[+-](?:[01][0-9]|2[0-3]):[0-5][0-9])?$").expect("constant ISO time pattern"));
        if !valid.is_match(time) {
            return Err("Invalid");
        }
        date
    } else {
        s
    };
    if s.is_empty() {
        return Err("Missing");
    }
    if s.contains('/') || s.contains('.') || s.as_bytes().get(2) == Some(&b'-') {
        return Err("Ambiguous");
    }
    if s.len() != 10
        || !s.is_ascii()
        || s.as_bytes()[4] != b'-'
        || s.as_bytes()[7] != b'-'
        || !s
            .bytes()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
    {
        return Err("Invalid");
    }
    let y = s[..4].parse().map_err(|_| "Invalid")?;
    let m = s[5..7].parse().map_err(|_| "Invalid")?;
    let d = s[8..].parse().map_err(|_| "Invalid")?;
    if y == 0 || d == 0 || d > days(y, m) {
        return Err("Invalid");
    }
    Ok((y, m, d))
}
fn first_weekday(y: u32, m: u32) -> u32 {
    let prev = y - 1;
    (prev * 365 + prev / 4 - prev / 100 + prev / 400 + (1..m).map(|m| days(y, m)).sum::<u32>()) % 7
}
fn field<'a>(s: &'a str, default: &'a str) -> &'a str {
    if s.trim().is_empty() {
        default
    } else {
        s.trim()
    }
}
impl Library {
    pub fn project(&mut self, g: &Graph, c: &Config) {
        self.buckets.clear();
        if c.mode < 4 {
            return;
        }
        let lane = c.mode == 4;
        let key = if lane {
            field(&c.projection.lane_key, "status")
        } else {
            field(&c.projection.date_key, "date")
        };
        for &i in &self.rows {
            let v = value(&g.nodes[i], &self.properties[i], key);
            let bucket = if lane {
                if v.trim().is_empty() {
                    String::new()
                } else {
                    v.trim().to_owned()
                }
            } else if matches!(key, "Modified" | "Created") && v == "Unknown" {
                "Missing".to_owned()
            } else {
                match parse(&v) {
                    Ok((y, m, d)) => format!("{y:04}-{m:02}-{d:02}"),
                    Err(err) => err.to_owned(),
                }
            };
            self.buckets.entry(bucket).or_default().push(i)
        }
    }
}
impl App {
    fn projected_card(&mut self, ui: &mut Ui, i: usize) {
        let n = &self.g.nodes[i];
        let k = field(&self.ws.db.projection.card, "Tags");
        let detail = value(n, &self.library.properties[i], k);
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), CONTROL), Sense::click());
        row_fill(ui, &r, false);
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), &n.title));
        let inner = rect.shrink2(vec2(8., 0.));
        ui.painter()
            .circle_filled(inner.left_center() + vec2(4., 0.), 3., n.color());
        let mut title = inner.with_min_x(inner.left() + 16.);
        if inner.width() >= 310. && !detail.is_empty() {
            let x = inner.left() + (inner.width() * 0.55).min(520.);
            title.max.x = x - 12.;
            records::line(
                ui,
                inner.with_min_x(x),
                &detail,
                FontId::proportional(META),
                tokens().muted,
                false,
            );
        }
        records::line(
            ui,
            title,
            &n.title,
            FontId::proportional(LABEL),
            tokens().text,
            false,
        );
        let r = r.on_hover_ui(|ui| {
            ui.label(&n.path);
            if !detail.is_empty() {
                ui.weak(&detail);
            }
        });
        if r.clicked() {
            self.open_note(i, None, commands::open_mode(ui.ctx()));
        }
    }
    fn kanban_lane(&mut self, ui: &mut Ui, key: &str, ids: &[usize]) {
        surface(tokens().panel, 9).show(ui, |ui| {
            ui.set_width(236.);
            ui.horizontal(|ui| {
                let color = if key.is_empty() {
                    tokens().secondary
                } else {
                    tokens().lavender
                };
                let count = ids.len().to_string();
                let reserved = ui
                    .painter()
                    .layout_no_wrap(
                        count.clone(),
                        TextStyle::Body.resolve(ui.style()),
                        tokens().muted,
                    )
                    .size()
                    .x;
                ui.allocate_ui_with_layout(
                    vec2(
                        (ui.available_width() - reserved - ui.spacing().item_spacing.x).max(1.),
                        22.,
                    ),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        badge(ui, field(key, "No property value"), color);
                    },
                );
                ui.weak(count);
            });
            ui.add_space(4.);
            let height = ui.available_height().max(80.);
            ScrollArea::vertical()
                .id_salt(("lane", key))
                .max_height(height)
                .auto_shrink([false, false])
                .show_rows(ui, 88., ids.len(), |ui, rows| {
                    for &i in &ids[rows] {
                        let n = &self.g.nodes[i];
                        let detail = value(
                            n,
                            &self.library.properties[i],
                            field(&self.ws.db.projection.card, "Tags"),
                        );
                        let (rect, r) =
                            ui.allocate_exact_size(vec2(ui.available_width(), 88.), Sense::click());
                        ui.painter()
                            .rect_filled(rect, tokens().radius.min(9), tokens().bg);
                        row_fill(ui, &r, false);
                        let center = rect.left_top() + vec2(20., 20.);
                        ui.painter()
                            .circle_filled(center, 12., n.color().gamma_multiply(0.15));
                        draw_scaled(ui, center, Icon::File, n.color(), 0.8);
                        let text = rect.shrink2(vec2(8., 0.));
                        search::draw(
                            ui,
                            text.with_min_x(center.x + 11.),
                            10.,
                            &n.title,
                            tokens().text,
                            14.,
                            1,
                        );
                        search::draw(ui, text, 36., &n.path, tokens().muted, 12., 1);
                        search::draw(ui, text, 60., &detail, tokens().lavender, 12., 1);
                        r.widget_info(|| {
                            WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), &n.title)
                        });
                        if r.on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_text(format!("{}\n{detail}", n.path))
                            .clicked()
                        {
                            self.open_note(i, None, commands::open_mode(ui.ctx()));
                        }
                    }
                });
        });
    }
    fn projected_list(&mut self, ui: &mut Ui, key: &str, ids: &[usize]) {
        ui.strong(format!("{key}  ·  {}", ids.len()));
        ScrollArea::vertical()
            .id_salt(key)
            .max_height(330.)
            .show_rows(ui, CONTROL, ids.len(), |ui, rows| {
                for &i in &ids[rows] {
                    self.projected_card(ui, i);
                }
            });
    }
    pub(super) fn projected(&mut self, ui: &mut Ui, mode: usize) {
        if mode == 3 {
            ScrollArea::vertical().id_salt("compact").show_rows(
                ui,
                CONTROL,
                self.library.rows.len(),
                |ui, rows| {
                    for index in rows {
                        self.projected_card(ui, self.library.rows[index]);
                    }
                },
            );
            return;
        }
        let buckets = std::mem::take(&mut self.library.buckets);
        if mode == 4 {
            ui.small("Read-only lanes · edit the property in your Markdown editor to move a card.");
            ScrollArea::horizontal().id_salt("lanes").show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    for (key, ids) in &buckets {
                        ui.vertical(|ui| self.kanban_lane(ui, key, ids));
                    }
                });
            });
        } else if mode == 5 {
            let months = buckets
                .keys()
                .filter(|k| parse(k).is_ok())
                .map(|k| &k[..7])
                .collect::<BTreeSet<_>>();
            let month = &mut self.library.month;
            if !months.contains(month.as_str()) {
                *month = months.first().copied().unwrap_or_default().to_owned();
            }
            if months.is_empty() {
                ui.weak("No valid dates. Choose a date field in Fields & rules.");
            } else {
                ComboBox::from_label("Month")
                    .selected_text(month.as_str())
                    .show_ui(ui, |ui| {
                        for m in months {
                            ui.selectable_value(month, m.into(), m);
                        }
                    });
            }
            let month = month.clone();
            ScrollArea::vertical().id_salt("month").show(ui, |ui| {
                if let Ok((y, m, _)) = parse(&format!("{month}-01")) {
                    let start = first_weekday(y, m);
                    for week in 0..(start + days(y, m)).div_ceil(7) {
                        ui.columns(7, |cols| {
                            for (idx, col) in cols.iter_mut().enumerate() {
                                if week == 0 {
                                    col.weak(["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"][idx]);
                                }
                                let day = (week * 7 + idx as u32 + 1).saturating_sub(start);
                                if !(1..=days(y, m)).contains(&day) {
                                    continue;
                                }
                                let key = format!("{month}-{day:02}");
                                if let Some(ids) = buckets.get(&key) {
                                    col.menu_button(format!("{day} ({})", ids.len()), |ui| {
                                        ui.set_width(220.);
                                        self.projected_list(ui, &key, ids);
                                    });
                                } else {
                                    col.weak(day.to_string());
                                }
                            }
                        });
                    }
                }
                for (key, ids) in buckets.iter().filter(|(key, _)| parse(key).is_err()) {
                    self.projected_list(ui, key, ids);
                }
            });
        } else {
            ScrollArea::vertical().id_salt("timeline").show(ui, |ui| {
                for (key, ids) in &buckets {
                    ui.collapsing(format!("{key}   ·   {}", ids.len()), |ui| {
                        self.projected_list(ui, key, ids)
                    });
                }
            });
        }
        self.library.buckets = buckets;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dates_are_unambiguous_and_leap_years_are_gregorian() {
        assert_eq!(parse("2024-02-29"), Ok((2024, 2, 29)));
        assert_eq!(parse("2025-02-29"), Err("Invalid"));
        assert_eq!(parse("1900-02-29"), Err("Invalid"));
        assert_eq!(parse("04/05/2025"), Err("Ambiguous"));
        assert_eq!(parse(""), Err("Missing"));
        assert_eq!(parse("2026-12-31Z"), Err("Invalid"));
        assert_eq!(parse("2024-02-29T23:59:59.3-04:00"), Ok((2024, 2, 29)));
        assert_eq!(parse("2024-01-05T10:00"), Ok((2024, 1, 5)));
        assert_eq!(parse("2024-01-05T10:99"), Err("Invalid"));
        assert_eq!(first_weekday(2024, 1), 0);
    }
    #[test]
    fn stable_numeric_keys_dates_and_missing_lanes_are_independent() {
        let ctx = Context::default();
        let mut a = App::new(Default::default(), &ctx);
        let files = [
            ("A.md", "2.5", "10.5", "Missing"),
            ("B.md", "-2.5", "4", ""),
            ("C.md", "2.5", "-3", "done"),
        ]
        .into_iter()
        .map(|(path, rank, score, status)| {
            let body = format!("---\nrank: {rank}\nscore: {score}\nstatus: {status}\n---\nBody");
            (
                path.into(),
                crate::parse::File {
                    stamp: (std::time::UNIX_EPOCH, 0),
                    data: Some(crate::parse::scan(&body)),
                },
            )
        })
        .collect();
        a.g = Arc::new(Graph::build(&files));
        a.index_library();
        a.ws.db.mode = 4;
        a.ws.db.sort = "rank".into();
        a.ws.db.reverse = true;
        a.ws.db.projection.secondary = "score".into();
        a.refresh_records();
        assert_eq!(a.library.rows, [2, 0, 1]);
        assert_eq!(a.library.buckets["Missing"], [0]);
        assert_eq!(a.library.buckets[""], [1]);
        a.ws.db.projection.secondary_reverse = true;
        a.ws.db.projection.date_key = "Created".into();
        a.ws.db.mode = 5;
        a.refresh_records();
        assert_eq!(a.library.rows, [0, 2, 1]);
        assert_eq!(a.library.buckets["Missing"], [0, 2, 1]);
    }
    #[test]
    fn projections_share_filters_and_do_not_change_source() {
        let ctx = Context::default();
        let mut a = App::new(Default::default(), &ctx);
        let files = [
            ("A.md", "---\ndate: 2024-02-29\nstatus: done\n---\nOne"),
            ("B.md", "---\ndate: 01/02/03\n---\nTwo"),
        ]
        .into_iter()
        .map(|(p, s)| {
            (
                p.into(),
                crate::parse::File {
                    stamp: (std::time::UNIX_EPOCH, 0),
                    data: Some(crate::parse::scan(s)),
                },
            )
        })
        .collect();
        a.g = Arc::new(Graph::build(&files));
        let before = a.g.nodes[0].info.source.clone();
        for mode in 0..=6 {
            a.ws.db.mode = mode;
            let _ = ctx.run(Default::default(), |ctx| {
                CentralPanel::default().show(ctx, |ui| a.collection(ui, false));
            });
            assert_eq!(a.library.rows.len(), 2);
            if mode == 4 {
                assert_eq!(a.library.buckets["done"], [0]);
            }
            if mode >= 5 {
                assert_eq!(a.library.buckets["Ambiguous"], [1]);
            }
        }
        a.ws.db.projection.rules.children.push(Group {
            any: true,
            conditions: vec![
                ("status".into(), "done".into()),
                ("Title".into(), "X".into()),
            ],
            ..Default::default()
        });
        a.refresh_records();
        assert_eq!(a.library.rows, [0]);
        assert_eq!(before, a.g.nodes[0].info.source);
    }
}
