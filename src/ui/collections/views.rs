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
#[derive(Clone, Default, PartialEq)]
pub(super) struct Group {
    any: bool,
    conditions: Vec<Condition>,
    children: Vec<Group>,
}

impl Serialize for Group {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Typed<'a> {
            #[serde(flatten)]
            rule: &'a Condition,
            #[serde(skip_serializing_if = "Option::is_none")]
            position: Option<usize>,
        }
        #[derive(Serialize)]
        struct Wire<'a> {
            any: bool,
            conditions: Vec<&'a (String, String)>,
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            typed_conditions: Vec<Typed<'a>>,
            children: &'a [Group],
        }

        // Older builds require tuples in conditions. Only interleaved rules need
        // positions to restore the same editor order after splitting the lists.
        let mut wire = Wire {
            any: self.any,
            conditions: Vec::new(),
            typed_conditions: Vec::new(),
            children: &self.children,
        };
        let last_legacy = self
            .conditions
            .iter()
            .rposition(|r| matches!(r, Condition::Legacy(_)));
        for (i, rule) in self.conditions.iter().enumerate() {
            match rule {
                Condition::Legacy(pair) => wire.conditions.push(pair),
                Condition::Typed { .. } => wire.typed_conditions.push(Typed {
                    rule,
                    position: last_legacy.is_some_and(|last| i < last).then_some(i),
                }),
            }
        }
        wire.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Group {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Default, Deserialize)]
        #[serde(default)]
        struct Wire {
            any: bool,
            conditions: Vec<serde_json::Value>,
            typed_conditions: Vec<serde_json::Value>,
            children: Vec<Group>,
        }

        let wire = Wire::deserialize(deserializer)?;
        // Decode each entry independently, including typed rules written into
        // conditions by intermediate builds. A bad rule must not cost the session.
        let mut original = wire.conditions.into_iter().filter_map(|value| {
            if value["op"].is_string() || value.as_array().is_some_and(|pair| pair.len() == 2) {
                serde_json::from_value(value).ok()
            } else {
                None
            }
        });
        let mut conditions = Vec::new();
        for value in wire
            .typed_conditions
            .into_iter()
            .filter(|value| value["op"].is_string())
        {
            let position = value
                .get("position")
                .and_then(serde_json::Value::as_u64)
                .and_then(|p| usize::try_from(p).ok())
                .unwrap_or(usize::MAX);
            if let Ok(rule) = serde_json::from_value::<Condition>(value) {
                conditions.extend(
                    original
                        .by_ref()
                        .take(position.saturating_sub(conditions.len())),
                );
                conditions.push(rule);
            }
        }
        conditions.extend(original);
        Ok(Self {
            any: wire.any,
            conditions,
            children: wire.children,
        })
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
enum Condition {
    Legacy((String, String)),
    Typed {
        key: String,
        op: RuleOp,
        operand: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum RuleOp {
    Legacy,
    Contains,
    Is,
    Exists,
    IsBlank,
    IsMissing,
    Greater,
    AtLeast,
    Less,
    AtMost,
    Before,
    After,
    #[serde(other)]
    Unknown,
}
impl RuleOp {
    const OPTIONS: &'static [(Self, &'static str)] = &[
        (Self::Contains, "Contains"),
        (Self::Is, "Is exactly"),
        (Self::Exists, "Exists"),
        (Self::IsBlank, "Is blank"),
        (Self::IsMissing, "Is missing"),
        (Self::Greater, "Number >"),
        (Self::AtLeast, "Number ≥"),
        (Self::Less, "Number <"),
        (Self::AtMost, "Number ≤"),
        (Self::Before, "Before date"),
        (Self::After, "After date"),
        (Self::Legacy, "Legacy match"),
    ];

    fn label(self) -> &'static str {
        Self::OPTIONS
            .iter()
            .find(|&&(op, _)| op == self)
            .map_or("Unsupported", |&(_, label)| label)
    }

    fn requires_operand(self) -> bool {
        !matches!(
            self,
            Self::Exists | Self::IsBlank | Self::IsMissing | Self::Unknown
        )
    }

    fn valid_operand(self, expected: &str) -> bool {
        match self {
            Self::Unknown => false,
            Self::Greater | Self::AtLeast | Self::Less | Self::AtMost => {
                rule_number(expected).is_some()
            }
            Self::Before | Self::After => parse(expected).is_ok(),
            Self::Is | Self::Contains => !expected.trim().is_empty(),
            _ => true,
        }
    }

    fn matches(self, field: Option<&str>, expected: &str) -> bool {
        if !self.valid_operand(expected) {
            return false;
        }
        match self {
            Self::Unknown => false,
            Self::Legacy => {
                let field = field.unwrap_or_default();
                if expected.is_empty() {
                    field.is_empty()
                } else {
                    field.to_lowercase().contains(&expected.to_lowercase())
                }
            }
            Self::Exists => field.is_some(),
            Self::IsBlank => field.is_some_and(|s| s.trim().is_empty()),
            Self::IsMissing => field.is_none(),
            Self::Contains => {
                field.is_some_and(|s| s.to_lowercase().contains(&expected.to_lowercase()))
            }
            Self::Is => {
                field.is_some_and(|s| s.trim().to_lowercase() == expected.trim().to_lowercase())
            }
            Self::Greater | Self::AtLeast | Self::Less | Self::AtMost => {
                let Some((left, right)) = field.and_then(rule_number).zip(rule_number(expected))
                else {
                    return false;
                };
                match self {
                    Self::Greater => left > right,
                    Self::AtLeast => left >= right,
                    Self::Less => left < right,
                    Self::AtMost => left <= right,
                    _ => false,
                }
            }
            Self::Before | Self::After => {
                let Some((left, right)) =
                    field.and_then(|v| parse(v).ok()).zip(parse(expected).ok())
                else {
                    return false;
                };
                if self == Self::Before {
                    left < right
                } else {
                    left > right
                }
            }
        }
    }
}

fn rule_number(text: &str) -> Option<f64> {
    text.trim().parse::<f64>().ok().filter(|x| x.is_finite())
}

fn rule_field<'a>(
    n: &Node,
    props: &'a [(String, String)],
    key: &str,
) -> Option<std::borrow::Cow<'a, str>> {
    use std::borrow::Cow;
    match key {
        "Created" if n.info.created == 0 => None,
        "Modified" if n.info.modified == 0 => None,
        "Title" | "Path" | "Domain" | "Tags" | "Words" | "Incoming" | "Outgoing" | "Degree"
        | "Conflict" | "Created" | "Modified" | "Properties" => {
            Some(Cow::Owned(value(n, props, key)))
        }
        _ => props
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| Cow::Borrowed(v.as_str())),
    }
}

impl Condition {
    fn parts(&self) -> (&str, RuleOp, &str) {
        match self {
            Self::Legacy((key, operand)) => (key, RuleOp::Legacy, operand),
            Self::Typed { key, op, operand } => (key, *op, operand),
        }
    }

    fn edit(&mut self, ui: &mut Ui) -> bool {
        let (key, mut op, operand) = match self {
            Self::Legacy((key, operand)) => (key, RuleOp::Legacy, operand),
            Self::Typed { key, op, operand } => (key, *op, operand),
        };
        let prior = op;
        let mut remove = false;
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                let width = (ui.available_width() - CONTROL_SM - SPACE_XS).max(44.);
                limited_input(ui, key, "Property name", Some(width), 64);
                remove = icon_button(ui, Icon::Close, "Remove property rule").clicked();
            });
            ui.horizontal_wrapped(|ui| {
                ui_select(ui, "operator", op.label(), 104., &mut op, RuleOp::OPTIONS);
                if op.requires_operand() {
                    let hint = match op {
                        RuleOp::Before | RuleOp::After => "YYYY-MM-DD",
                        RuleOp::Greater | RuleOp::AtLeast | RuleOp::Less | RuleOp::AtMost => {
                            "Number"
                        }
                        RuleOp::Legacy => "Contains; blank matches blank or missing",
                        _ => "Value",
                    };
                    let width = ui.available_width().clamp(84., 210.);
                    limited_input(ui, operand, hint, Some(width), 120);
                }
            });
            if !op.valid_operand(operand) && !key.trim().is_empty() {
                ui.weak("This rule needs a valid value; it currently matches nothing.");
            }
        });
        if op != prior {
            let pair = (std::mem::take(key), std::mem::take(operand));
            *self = if op == RuleOp::Legacy {
                Self::Legacy(pair)
            } else {
                Self::Typed {
                    key: pair.0,
                    op,
                    operand: pair.1,
                }
            };
        }
        !remove
    }
}

impl Group {
    pub(super) fn active(&self) -> bool {
        self.conditions
            .iter()
            .any(|rule| !rule.parts().0.trim().is_empty())
            || self.children.iter().any(Group::active)
    }

    pub fn matches(&self, n: &Node, props: &[(String, String)]) -> bool {
        let rules = self.conditions.iter().filter_map(|rule| {
            let (key, op, expected) = rule.parts();
            let key = key.trim();
            if key.is_empty() {
                return None;
            }
            if op == RuleOp::Legacy {
                // Preserve the old field lookup and blank/missing behavior.
                Some(op.matches(Some(&value(n, props, key)), expected))
            } else {
                Some(op.matches(rule_field(n, props, key).as_deref(), expected))
            }
        });
        let mut terms = rules
            .chain(
                self.children
                    .iter()
                    .filter(|child| child.active())
                    .map(|child| child.matches(n, props)),
            )
            .peekable();
        if self.any {
            terms.peek().is_none() || terms.any(|matches| matches)
        } else {
            terms.all(|matches| matches)
        }
    }

    fn edit(&mut self, ui: &mut Ui, depth: usize) {
        ui.horizontal(|ui| {
            ui_segmented(ui, "logic", &mut self.any, &[(false, "AND"), (true, "OR")]);
        });
        ui.horizontal_wrapped(|ui| {
            if self.conditions.len() < 8
                && ui_icon_text_button(ui, Icon::Plus, "Rule", ButtonVariant::Secondary).clicked()
            {
                self.conditions.push(Condition::Typed {
                    key: String::new(),
                    op: RuleOp::Contains,
                    operand: String::new(),
                });
            }
            if depth < 3
                && self.children.len() < 3
                && ui_icon_text_button(ui, Icon::Plus, "Group", ButtonVariant::Secondary).clicked()
            {
                self.children.push(Default::default());
            }
        });
        let mut rule_index = 0;
        self.conditions.retain_mut(|rule| {
            rule_index += 1;
            ui.push_id(("property-rule", rule_index), |ui| rule.edit(ui))
                .inner
        });
        let mut index = 0;
        self.children.retain_mut(|g| {
            index += 1;
            ui.indent(("rule-group", index), |ui| {
                let remove = ui
                    .horizontal(|ui| {
                        ui.allocate_ui_with_layout(
                            vec2((ui.available_width() - CONTROL - SPACE_SM).max(1.), CONTROL),
                            Layout::top_down(Align::Min),
                            |ui| ui_menu_section(ui, &format!("Group {index}")),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            icon_button(ui, Icon::Close, "Remove group").clicked()
                        })
                        .inner
                    })
                    .inner;
                g.edit(ui, depth + 1);
                !remove
            })
            .inner
        });
    }
}
fn limited_input(ui: &mut Ui, text: &mut String, hint: &str, width: Option<f32>, limit: usize) {
    if ui_text_input(ui, text, hint, width).changed() {
        if let Some((end, _)) = text.char_indices().nth(limit) {
            text.truncate(end);
        }
    }
}
impl Projection {
    pub fn edit(&mut self, ui: &mut Ui) {
        ui.set_width(268.);
        ui.spacing_mut().indent = SPACE_SM;
        ScrollArea::vertical()
            .max_height((ui.ctx().content_rect().height() * 0.65).min(520.))
            .show(ui, |ui| {
                ui_menu_section(ui, "FIELDS");
                for (caption, v, hint) in [
                    ("Date", &mut self.date_key, "date"),
                    ("Kanban", &mut self.lane_key, "status"),
                    ("Card detail", &mut self.card, "Tags"),
                    ("Then sort by", &mut self.secondary, "Title"),
                ] {
                    ui.horizontal(|ui| {
                        ui.add_sized([92., CONTROL_MD], Label::new(caption).halign(Align::Min));
                        limited_input(ui, v, hint, None, 64);
                    });
                }
                if !self.secondary.trim().is_empty() {
                    ui_toggle(ui, &mut self.secondary_reverse, "Descending secondary sort");
                }
                ui_toggle(ui, &mut self.freeze, "Freeze first table column");
                ui_menu_separator(ui);
                ui_menu_section(ui, "MATCH PROPERTIES");
                ui.weak("Use Exists, Is blank or Is missing to distinguish empty fields.");
                self.rules.edit(ui, 0);
            });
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
// Only YAML blanks around a lane name are padding. Trimming Unicode
// whitespace could redirect a write to a different property.
fn lane_key(s: &str) -> &str {
    match s.trim_matches([' ', '\t']) {
        "" => "status",
        key => key,
    }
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
        self.lane_fields.clear();
        self.lane_targets.clear();
        if c.mode < 4 {
            return;
        }
        let lane = c.mode == 4;
        let key = if lane {
            lane_key(&c.projection.lane_key)
        } else {
            field(&c.projection.date_key, "date")
        };
        // A user property is read like the writer reads it: the top-level
        // field only, decoded, never a nested key or a formatted value.
        let fields = lane && frontmatter::is_writable_lane_key(key);
        for &i in &self.rows {
            if fields {
                let source = &g.nodes[i].info.source;
                let field = frontmatter::inspect(source).lane_field(key);
                let bucket = match &field {
                    frontmatter::LaneField::Absent => String::new(),
                    frontmatter::LaneField::Text(text) => {
                        let label = text.trim();
                        if label == text && !label.is_empty() {
                            self.lane_targets.insert(label.to_owned());
                        }
                        label.to_owned()
                    }
                    frontmatter::LaneField::Other { label, .. } => label
                        .clone()
                        .or_else(|| {
                            search::property_rows(source)
                                .into_iter()
                                .find(|(k, _, line)| k == key && line.is_some())
                                .map(|row| row.1)
                        })
                        .unwrap_or_default()
                        .trim()
                        .to_owned(),
                };
                self.lane_fields.insert(i, field);
                self.buckets.entry(bucket).or_default().push(i);
                continue;
            }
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
/// A Kanban edit chosen in a lane. Lanes only offer these in writable spaces.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum LaneAction {
    /// Set the lane property of a note through its draft, only while the note
    /// still holds the value its card showed (`from`).
    Move {
        note: usize,
        from: Result<frontmatter::Expected, &'static str>,
        to: String,
    },
    /// Open New note prefilled with this lane value.
    New(String),
    /// Revert the last saved move.
    Undo,
}
impl App {
    /// The lane property, when this window may write it to notes.
    pub(super) fn writable_lane_key(&self) -> Option<String> {
        let key = lane_key(&self.ws.db.projection.lane_key);
        (self.author.is_open() && frontmatter::is_writable_lane_key(key)).then(|| key.to_owned())
    }
    /// The Move action for card `i`, checked against the field its card shows.
    fn lane_move(&self, i: usize, to: &str) -> LaneAction {
        LaneAction::Move {
            note: i,
            from: self
                .library
                .lane_fields
                .get(&i)
                .map_or(Err("This lane can't be edited here."), |f| f.expected()),
            to: to.to_owned(),
        }
    }
    pub(super) fn lane_action(&mut self, key: &str, action: LaneAction) {
        match action {
            LaneAction::Move { note, from, to } => {
                let Some(n) = self.g.nodes.get(note).filter(|_| note < self.g.notes) else {
                    return;
                };
                let (path, title) = (n.path.clone(), n.title.clone());
                let from = match from {
                    Ok(from) => from,
                    Err(e) => {
                        self.platform.warning(&format!("Can't move {title}. {e}"));
                        return;
                    }
                };
                let mut before = String::new();
                let result = self.edit_frontmatter(&path, true, |src| {
                    before = src.to_owned();
                    frontmatter::set_expected(src, key, &from, &to)
                });
                match result {
                    Ok(author::EditOutcome::Unchanged) => self
                        .platform
                        .notify(&format!("{title} is already in {to}."), false),
                    // Both are followed to their save, which reports the move
                    // and makes it undoable; a draft waits for its autosave.
                    Ok(outcome) => {
                        let after = self.author.draft_text(&path).unwrap_or_default().to_owned();
                        let tracked =
                            author::BoardMove::new(&path, &title, key, &to, before, after);
                        self.author.track_move(tracked);
                        self.platform.notify(
                            &if outcome == author::EditOutcome::Saving {
                                format!("Moving {title} to {to}…")
                            } else {
                                format!(
                                    "Moved {title} to {to} in its unsaved draft. It's saved with the note."
                                )
                            },
                            false,
                        );
                    }
                    Err(e) if e == frontmatter::CHANGED => self.platform.warning(&format!(
                        "{title} changed since the board was shown, so it was not moved."
                    )),
                    Err(e) => self.platform.warning(&format!("Can't move {title}. {e}")),
                }
            }
            LaneAction::Undo => self.undo_board_move(),
            LaneAction::New(lane) => match frontmatter::set_or_insert_scalar("", key, &lane) {
                Ok(text) => self.new_note_with_text("", text),
                Err(e) => self
                    .platform
                    .warning(&format!("Can't start a note in this lane. {e}")),
            },
        }
    }
    fn projected_card(&mut self, ui: &mut Ui, i: usize) {
        let n = &self.g.nodes[i];
        let k = field(&self.ws.db.projection.card, "Tags");
        let detail = value(n, &self.library.properties[i], k);
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), CONTROL), Sense::click());
        row_fill(ui, &r, false);
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), &n.title));
        let inner = rect.shrink2(vec2(8., 0.));
        paint_squircle_filled(
            ui.painter(),
            Rect::from_center_size(inner.left_center() + vec2(4., 0.), Vec2::splat(6.)),
            2.,
            n.color(),
        );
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
        let r = r
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_ui(|ui| {
                ui.label(&n.path);
                if !detail.is_empty() {
                    ui.weak(&detail);
                }
            });
        if r.clicked() {
            self.open_note(i, None, commands::open_mode(ui.ctx()));
        }
    }
    fn kanban_lane(
        &mut self,
        ui: &mut Ui,
        key: &str,
        ids: &[usize],
        lanes: &[String],
        writable: bool,
    ) -> Option<LaneAction> {
        let mut action = None;
        let new_here = writable && lanes.iter().any(|l| l == key);
        squircle_panel(
            ui,
            tokens().panel,
            Stroke::new(1_f32, tokens().border),
            radius_lg(),
            Margin::same(10),
            |ui| {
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
                        .x
                        + if new_here {
                            CONTROL + ui.spacing().item_spacing.x
                        } else {
                            0.
                        };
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
                    if new_here && icon_button(ui, Icon::Plus, "New in this lane").clicked() {
                        action = Some(LaneAction::New(key.to_owned()));
                    }
                });
                ui.spacing_mut().item_spacing.y = SPACE_SM;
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
                            let (rect, r) = ui.allocate_exact_size(
                                vec2(ui.available_width(), 88.),
                                Sense::click(),
                            );
                            records::card_surface(ui, &r, radius_md());
                            let center = rect.left_top() + vec2(24., 24.);
                            records::file_mark(ui, center, n);
                            let text = rect.shrink2(vec2(SPACE_MD, 0.));
                            let title = text
                                .with_min_y(rect.top() + 12.)
                                .with_max_y(rect.top() + 36.);
                            records::line(
                                ui,
                                title.with_min_x(center.x + 22.),
                                &n.title,
                                semibold(14.),
                                tokens().text,
                                false,
                            );
                            records::line(
                                ui,
                                title.translate(vec2(0., 25.)),
                                &n.path,
                                FontId::proportional(12.),
                                tokens().muted,
                                false,
                            );
                            records::line(
                                ui,
                                title.translate(vec2(0., 46.)),
                                &detail,
                                medium(12.),
                                tokens().lavender,
                                false,
                            );
                            r.widget_info(|| {
                                WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), &n.title)
                            });
                            let r = r
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .on_hover_text(format!("{}\n{detail}", n.path));
                            if writable {
                                studio_context_menu(&r, 236., |ui| {
                                    ui.label(
                                        RichText::new("Move to lane")
                                            .font(medium(12.))
                                            .color(tokens().muted),
                                    );
                                    let reason = self
                                        .library
                                        .lane_fields
                                        .get(&i)
                                        .map(frontmatter::LaneField::expected);
                                    if let Some(Err(reason)) = reason {
                                        ui.weak(reason);
                                        return;
                                    }
                                    let mut any = false;
                                    for lane in lanes.iter().filter(|l| l.as_str() != key) {
                                        any = true;
                                        if ui_menu_item(ui, None, lane, "", false, true).clicked() {
                                            action = Some(self.lane_move(i, lane));
                                            ui.close();
                                        }
                                    }
                                    if !any {
                                        ui.weak("No other lanes yet.");
                                    }
                                });
                            }
                            if r.clicked() {
                                self.open_note(i, None, commands::open_mode(ui.ctx()));
                            }
                        }
                    });
            },
        );
        action
    }
    fn projected_list(&mut self, ui: &mut Ui, key: &str, ids: &[usize]) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(key).font(semibold(14.)));
            badge(ui, &ids.len().to_string(), tokens().muted);
        });
        self.projected_rows(ui, key, ids);
    }
    fn projected_rows(&mut self, ui: &mut Ui, key: &str, ids: &[usize]) {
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
            squircle_panel(
                ui,
                tokens().panel,
                Stroke::new(1_f32, tokens().border),
                radius_lg(),
                Margin::same(6),
                |ui| {
                    ScrollArea::vertical()
                        .id_salt("compact")
                        .auto_shrink([false, true])
                        .show_rows(ui, CONTROL, self.library.rows.len(), |ui, rows| {
                            for index in rows {
                                self.projected_card(ui, self.library.rows[index]);
                            }
                        });
                },
            );
            return;
        }
        let buckets = std::mem::take(&mut self.library.buckets);
        if mode == 4 {
            let lane_key = self.writable_lane_key();
            let mut action = None;
            ui.horizontal(|ui| {
                ui.small(if lane_key.is_some() {
                    "Right-click a card to move it to another lane, or add a note with + on a lane."
                } else {
                    "Open a note and edit its Markdown property to move it between lanes."
                });
                let undo = lane_key
                    .as_ref()
                    .and(self.author.last_move())
                    .map(|m| format!("Undo moving {} to {}", m.title, m.lane));
                if let Some(label) = undo {
                    if ui.small_button(label).clicked() {
                        action = Some(LaneAction::Undo);
                    }
                }
            });
            // Only exact decoded values are destinations; labels of lists,
            // comments or other formatted values are never written.
            let lanes = self
                .library
                .lane_targets
                .iter()
                .cloned()
                .collect::<Vec<_>>();
            ScrollArea::horizontal().id_salt("lanes").show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    for (key, ids) in &buckets {
                        let picked = ui
                            .vertical(|ui| {
                                self.kanban_lane(ui, key, ids, &lanes, lane_key.is_some())
                            })
                            .inner;
                        action = action.take().or(picked);
                    }
                });
            });
            if let (Some(key), Some(action)) = (&lane_key, action) {
                self.lane_action(key, action);
            }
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
                let options = months.into_iter().map(|m| (m, m)).collect::<Vec<_>>();
                let index = options
                    .iter()
                    .position(|(m, _)| *m == month.as_str())
                    .unwrap_or_default();
                let mut selected = options[index].0;
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled_ui(index > 0, |ui| {
                            icon_button(ui, Icon::Back, "Previous month")
                        })
                        .inner
                        .clicked()
                    {
                        selected = options[index - 1].0;
                    }
                    ui_select(ui, "month", selected, 150., &mut selected, &options);
                    if ui
                        .add_enabled_ui(index + 1 < options.len(), |ui| {
                            icon_button(ui, Icon::Forward, "Next month")
                        })
                        .inner
                        .clicked()
                    {
                        selected = options[index + 1].0;
                    }
                });
                if selected != month {
                    *month = selected.to_owned();
                }
            }
            let month = month.clone();
            ScrollArea::vertical().id_salt("month").show(ui, |ui| {
                if let Ok((y, m, _)) = parse(&format!("{month}-01")) {
                    let start = first_weekday(y, m);
                    ui.columns(7, |cols| {
                        for (col, label) in cols
                            .iter_mut()
                            .zip(["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"])
                        {
                            col.vertical_centered(|ui| {
                                ui.label(
                                    RichText::new(label).font(medium(12.)).color(tokens().muted),
                                )
                            });
                        }
                    });
                    for week in 0..(start + days(y, m)).div_ceil(7) {
                        ui.columns(7, |cols| {
                            for (idx, col) in cols.iter_mut().enumerate() {
                                let day = (week * 7 + idx as u32 + 1).saturating_sub(start);
                                if !(1..=days(y, m)).contains(&day) {
                                    continue;
                                }
                                let key = format!("{month}-{day:02}");
                                let ids = buckets.get(&key);
                                let (rect, r) = col.allocate_exact_size(
                                    vec2(col.available_width(), 58.),
                                    if ids.is_some() {
                                        Sense::click()
                                    } else {
                                        Sense::hover()
                                    },
                                );
                                let t = tokens();
                                let hover = ink(
                                    col,
                                    r.id.with("day"),
                                    ids.is_some() && r.hovered(),
                                    if t.motion_hover_glow { HOVER_TIME } else { 0. },
                                );
                                let base = if ids.is_some() { t.elevated } else { t.panel };
                                paint_squircle(
                                    col.painter(),
                                    rect,
                                    radius_md(),
                                    base.lerp_to_gamma(t.hover, hover),
                                    Stroke::new(1_f32, t.border.lerp_to_gamma(t.accent, hover)),
                                );
                                col.painter().text(
                                    rect.center_top() + vec2(0., 6.),
                                    Align2::CENTER_TOP,
                                    day.to_string(),
                                    medium(13.),
                                    if ids.is_some() { t.text } else { t.muted },
                                );
                                if let Some(ids) = ids {
                                    let pill = Rect::from_center_size(
                                        rect.center() + vec2(0., 12.),
                                        vec2((rect.width() - 4.).min(48.), 20.),
                                    );
                                    paint_squircle_filled(
                                        col.painter(),
                                        pill,
                                        radius_xs(),
                                        t.purple_bg,
                                    );
                                    col.painter_at(pill).text(
                                        pill.center(),
                                        Align2::CENTER_CENTER,
                                        ids.len().to_string(),
                                        medium(11.5),
                                        t.lavender,
                                    );
                                    r.widget_info(|| {
                                        WidgetInfo::labeled(
                                            WidgetType::Button,
                                            col.is_enabled(),
                                            format!("{key} · {} notes", ids.len()),
                                        )
                                    });
                                    let r = r
                                        .on_hover_cursor(CursorIcon::PointingHand)
                                        .on_hover_text(format!("{key} · {} notes", ids.len()));
                                    ui_popup_menu(
                                        &r,
                                        Some(262.),
                                        PopupCloseBehavior::CloseOnClick,
                                        |ui| {
                                            self.projected_list(ui, &key, ids);
                                        },
                                    );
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
                    let mut state = collapsing_header::CollapsingState::load_with_default_open(
                        ui.ctx(),
                        ui.make_persistent_id(("date", key)),
                        false,
                    );
                    let icon = if state.is_open() {
                        Icon::ChevronDown
                    } else {
                        Icon::ChevronRight
                    };
                    let (rect, response) = ui.allocate_exact_size(
                        vec2(ui.available_width(), CONTROL_MD),
                        Sense::click(),
                    );
                    row_fill(ui, &response, false);
                    let mut count = ui.new_child(
                        UiBuilder::new()
                            .max_rect(rect.shrink2(vec2(SPACE_SM, 0.)))
                            .layout(Layout::right_to_left(Align::Center)),
                    );
                    badge(&mut count, &ids.len().to_string(), tokens().secondary);
                    draw_icon(
                        ui,
                        rect.left_center() + vec2(16., 0.),
                        icon,
                        tokens().secondary,
                    );
                    ellipsis(
                        ui,
                        rect.with_min_x(rect.left() + 34.)
                            .with_max_x(count.min_rect().left() - SPACE_SM),
                        key,
                        medium(13.),
                        tokens().text,
                        Align::Min,
                    );
                    response.widget_info(|| {
                        WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), key)
                    });
                    if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        state.toggle(ui);
                    }
                    state.show_body_unindented(ui, |ui| self.projected_rows(ui, key, ids));
                }
            });
        }
        self.library.buckets = buckets;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn rule_test_graph() -> Graph {
        let files = [(
            "A.md".into(),
            crate::parse::File {
                stamp: (std::time::UNIX_EPOCH, 0),
                data: Some(crate::parse::scan("A")),
            },
        )]
        .into_iter()
        .collect();
        Graph::build(&files)
    }

    #[test]
    fn collection_typed_rules_preserve_legacy_and_distinguish_missing() {
        let raw = r#"{"any":false,"conditions":[["status","done"],["owner",""]]}"#;
        let legacy: Group = serde_json::from_str(raw).unwrap();
        let graph = rule_test_graph();
        let node = &graph.nodes[0];
        let props = vec![("status".to_owned(), "undone".to_owned())];
        assert!(legacy.matches(node, &props));
        let disk = serde_json::to_value(&legacy).unwrap();
        assert!(disk["conditions"][0].is_array());
        assert!(disk.get("typed_conditions").is_none());
        assert!(!RuleOp::Is.matches(Some("undone"), "done"));
        assert!(RuleOp::Is.matches(Some(" Done "), "done"));
        assert!(RuleOp::Exists.matches(Some(""), ""));
        assert!(!RuleOp::Exists.matches(None, ""));
        assert!(RuleOp::IsBlank.matches(Some(" "), ""));
        assert!(!RuleOp::IsBlank.matches(None, ""));
        assert!(RuleOp::IsMissing.matches(None, ""));
        assert!(!RuleOp::IsMissing.matches(Some(""), ""));
    }

    #[test]
    fn collection_typed_rules_serialize_separately_for_legacy_readers() {
        #[derive(Deserialize)]
        struct LegacyGroup {
            conditions: Vec<(String, String)>,
        }
        let raw = serde_json::json!({"conditions": [
            ["status", "draft"], {"key": "score", "op": "greater", "operand": "7"},
            ["owner", "Ada"]
        ]});
        let group: Group = serde_json::from_value(raw).unwrap();
        let disk = serde_json::to_value(&group).unwrap();
        let legacy: LegacyGroup = serde_json::from_value(disk.clone()).unwrap();
        assert_eq!(
            legacy.conditions,
            [
                ("status".into(), "draft".into()),
                ("owner".into(), "Ada".into())
            ]
        );
        assert_eq!(disk["typed_conditions"].as_array().unwrap().len(), 1);
        assert_eq!(disk["typed_conditions"][0]["key"], "score");
        assert_eq!(disk["typed_conditions"][0]["op"], "greater");
        assert_eq!(disk["typed_conditions"][0]["operand"], "7");
        assert!(serde_json::from_value::<Group>(disk).unwrap() == group);
    }

    #[test]
    fn collection_typed_rules_skip_damage_and_keep_workspace_tabs() {
        let raw = serde_json::json!({
            "tabs": [{"page":{"view":"Note","path":"Draft.md"}}, {"page":{"view":"Library"}}],
            "active": 1,
            "db": {"projection": {"rules": {
                "conditions": [
                    null, ["broken"], ["bad", "is", "tuple"], ["status", "done"],
                    {"key":"owner","op":"exists","operand":""}
                ],
                "typed_conditions": [
                    {"key":"score","op":"future_op","operand":"3"},
                    {"key":"bad","op":5,"operand":""}, ["bad", "tuple"], {"op":"is"}
                ]
            }}}
        });
        let (ws, repairs) = Workspace::decode_repaired(raw.to_string().as_bytes()).unwrap();
        assert!(repairs.is_empty());
        assert_eq!(ws.tabs.len(), 2);
        assert_eq!(ws.tabs[0].page.view, View::Note);
        assert_eq!(ws.tabs[0].page.path, "Draft.md");
        assert_eq!(ws.view(), View::Library);
        let group = &ws.db.projection.rules;
        assert_eq!(group.conditions.len(), 3);
        assert_eq!(
            group.conditions[0].parts(),
            ("status", RuleOp::Legacy, "done")
        );
        assert_eq!(group.conditions[1].parts(), ("owner", RuleOp::Exists, ""));
        let (_, op, operand) = group.conditions[2].parts();
        assert_eq!(op, RuleOp::Unknown);
        assert!(!op.valid_operand(operand));
        assert_eq!(op.label(), "Unsupported");
        assert!(!op.requires_operand());
        assert!(!op.matches(Some("3"), operand));
        assert!(!op.matches(None, operand));
        assert!(!RuleOp::OPTIONS.iter().any(|&(option, _)| option == op));
        let graph = rule_test_graph();
        let props = [
            ("status".into(), "done".into()),
            ("owner".into(), "Ada".into()),
            ("score".into(), "3".into()),
        ];
        assert!(!group.matches(&graph.nodes[0], &props));
    }

    #[test]
    fn collection_typed_rules_compare_finite_numbers_and_dates() {
        assert!(RuleOp::Greater.matches(Some("12"), "7"));
        assert!(!RuleOp::Greater.matches(Some("3"), "7"));
        assert!(!RuleOp::Greater.matches(Some("inf"), "7"));
        assert!(RuleOp::AtLeast.matches(Some("-7.25"), "-7.25"));
        assert!(RuleOp::Before.matches(Some("2024-02-29"), "2024-03-01"));
        assert!(!RuleOp::Before.matches(Some("02/03/2024"), "2024-03-01"));
        assert!(!RuleOp::After.matches(Some("2024-02-29"), "2024-02-30"));
    }

    #[test]
    fn collection_empty_or_child_does_not_widen_active_rules() {
        let rule: Group = serde_json::from_str(
            r#"{"any":true,"conditions":[{"key":"status","op":"is","operand":"done"}],"children":[{}]}"#,
        ).unwrap();
        let graph = rule_test_graph();
        let node = &graph.nodes[0];
        assert!(!rule.matches(node, &[("status".into(), "undone".into())]));
        assert!(rule.matches(node, &[("status".into(), "done".into())]));
        assert!(Group::default().matches(node, &[]));
    }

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
                Condition::Legacy(("status".into(), "done".into())),
                Condition::Legacy(("Title".into(), "X".into())),
            ],
            ..Default::default()
        });
        a.refresh_records();
        assert_eq!(a.library.rows, [0]);
        assert_eq!(before, a.g.nodes[0].info.source);
    }

    /// A writable board over real files: the index is built from disk, so the
    /// projection, the action, the save and the reindex are all exercised.
    struct Board {
        _fixture: crate::fixture::Fixture,
        root: std::path::PathBuf,
        ctx: Context,
        app: App,
        names: Vec<&'static str>,
    }

    impl Board {
        fn new(notes: &[(&'static str, &str)]) -> Self {
            let fixture = crate::fixture::Fixture::new();
            let root = fixture.0.join("space");
            std::fs::create_dir(&root).unwrap();
            let store = crate::ui::storage::Store::at(&root, &fixture.0).unwrap();
            for (path, text) in notes {
                store.create(path, text).unwrap();
            }
            let ctx = Context::default();
            let mut app = App::new(root.clone(), &ctx);
            app.author.reopen_from(Ok(store));
            app.ws.db.mode = 4;
            let mut board = Self {
                _fixture: fixture,
                root,
                ctx,
                app,
                names: notes.iter().map(|n| n.0).collect(),
            };
            board.reindex();
            board
        }
        fn reindex(&mut self) {
            let files: crate::parse::Files = self
                .names
                .iter()
                .map(|path| {
                    let text = self.disk(path);
                    (
                        (*path).into(),
                        crate::parse::File {
                            stamp: (std::time::UNIX_EPOCH, 0),
                            data: Some(crate::parse::scan(&text)),
                        },
                    )
                })
                .collect();
            self.app.g = Arc::new(Graph::build(&files));
            self.app.library = Default::default();
            self.app.index_library();
            self.app.refresh_records();
        }
        fn disk(&self, path: &str) -> String {
            std::fs::read_to_string(self.root.join(path)).unwrap()
        }
        fn id(&self, path: &str) -> usize {
            self.app.g.path_id(path).unwrap()
        }
        fn lane(&self, path: &str) -> &str {
            let i = self.id(path);
            let (lane, _) = self
                .app
                .library
                .buckets
                .iter()
                .find(|(_, ids)| ids.contains(&i))
                .unwrap();
            lane
        }
        fn targets(&self) -> Vec<&str> {
            self.app
                .library
                .lane_targets
                .iter()
                .map(String::as_str)
                .collect()
        }
        fn act(&mut self, action: LaneAction) {
            self.app.lane_action("status", action);
        }
        fn move_to(&mut self, path: &str, lane: &str) {
            let action = self.app.lane_move(self.id(path), lane);
            self.act(action);
        }
        /// Ticks the desk like frames do until a board report arrives.
        fn settle(&mut self) -> Vec<(String, bool)> {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            loop {
                let app = &mut self.app;
                app.author
                    .tick(&self.ctx, &mut app.feed, &app.root, &app.ws.tabs);
                let reports = app.author.take_reports();
                if !reports.is_empty() {
                    return reports;
                }
                assert!(std::time::Instant::now() < deadline, "no board report");
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
        /// A few ticks that must not report anything.
        fn quiet(&mut self) {
            for _ in 0..5 {
                let app = &mut self.app;
                app.author
                    .tick(&self.ctx, &mut app.feed, &app.root, &app.ws.tabs);
                assert!(app.author.take_reports().is_empty());
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
    }

    #[test]
    fn kanban_lane_actions_use_drafts_and_never_write_new_notes_early() {
        let notes = [
            ("A.md", "---\n# lane\nstatus: todo\nowner: me\n---\n# A\n"),
            ("B.md", "---\nstatus: [todo]\n---\n# B\n"),
            ("C.md", "# C\n"),
            ("D.md", "---\nstatus: todo # soon\n---\n# D\n"),
        ];
        let mut b = Board::new(&notes);
        assert_eq!(b.app.writable_lane_key().as_deref(), Some("status"));

        // Move edits only the lane value, through the draft, preserving the rest.
        b.move_to("A.md", "In review");
        assert_eq!(
            b.app.author.draft_text("A.md"),
            Some("---\n# lane\nstatus: In review\nowner: me\n---\n# A\n")
        );
        assert!(b.app.author.dirty("A.md"));
        assert_eq!(b.disk("A.md"), notes[0].1);

        // Notes without frontmatter gain a clean block.
        b.move_to("C.md", "Done");
        assert_eq!(
            b.app.author.draft_text("C.md"),
            Some("---\nstatus: Done\n---\n\n# C\n")
        );

        // Complex or commented YAML is refused and left byte-identical.
        for (path, text) in [notes[1], notes[3]] {
            b.move_to(path, "Done");
            assert!(!b.app.author.dirty(path), "{path}");
            assert!(b.app.author.draft_text(path).is_none_or(|t| t == text));
        }

        // New in this lane only prepares the confirmation dialog.
        let before = std::fs::read_dir(&b.root).unwrap().count();
        b.act(LaneAction::New("a: b".into()));
        assert!(b.app.author.modal());
        assert_eq!(
            b.app.author.create_text(),
            Some("---\nstatus: 'a: b'\n---\n\n")
        );
        assert_eq!(std::fs::read_dir(&b.root).unwrap().count(), before);

        // Computed or invalid lane properties are never offered for writing.
        for key in [
            "Tags",
            "Modified",
            "a:b",
            "null",
            "01",
            "1",
            "status\u{a0}",
            "\u{a0}",
        ] {
            b.app.ws.db.projection.lane_key = key.into();
            assert_eq!(b.app.writable_lane_key(), None, "{key}");
        }
        let ctx = Context::default();
        let mut read_only = App::new(Default::default(), &ctx);
        read_only.author = Default::default();
        assert_eq!(read_only.writable_lane_key(), None, "read-only window");
    }

    #[test]
    fn lanes_follow_the_top_level_field_and_offer_only_decoded_values() {
        let mut b = Board::new(&[
            (
                "N.md",
                "---\nmeta:\n  status: inner\nstatus: outer\n---\n# N\n",
            ),
            ("Q.md", "---\nstatus: 'don''t'\n---\n# Q\n"),
            ("C.md", "---\nstatus: todo # later\n---\n# C\n"),
            ("L.md", "---\nstatus: [a, b]\n---\n# L\n"),
            ("M.md", "---\nmeta:\n  status: inner\n---\n# M\n"),
            ("T.md", "---\nstatus: todo\n---\n# T\n"),
        ]);
        assert_eq!(b.lane("N.md"), "outer");
        assert_eq!(b.lane("Q.md"), "don't");
        assert_eq!(b.lane("C.md"), "todo # later");
        assert_eq!(b.lane("L.md"), "[a, b]");
        assert_eq!(b.lane("M.md"), "");
        assert_eq!(b.lane("T.md"), "todo");
        // Formatted labels of comments and lists are never destinations.
        assert_eq!(b.targets(), ["don't", "outer", "todo"]);
        for path in ["C.md", "L.md"] {
            let LaneAction::Move { from, .. } = b.app.lane_move(b.id(path), "todo") else {
                unreachable!()
            };
            assert!(from.is_err(), "{path}");
        }

        // A decoded destination is written as that text and the card follows
        // the top-level field after the save and reindex.
        b.move_to("N.md", "don't");
        let reports = b.settle();
        assert_eq!(reports, [("Moved N to don't.".to_owned(), false)]);
        assert_eq!(
            b.disk("N.md"),
            "---\nmeta:\n  status: inner\nstatus: don't\n---\n# N\n"
        );
        b.reindex();
        assert_eq!(b.lane("N.md"), "don't");

        // A nested-only name is never shadowed by a new top-level key.
        b.move_to("M.md", "todo");
        assert_eq!(b.disk("M.md"), "---\nmeta:\n  status: inner\n---\n# M\n");
        assert!(!b.app.author.dirty("M.md"));
        b.reindex();
        assert_eq!(b.lane("M.md"), "");
    }

    #[test]
    fn stale_cards_never_overwrite_newer_values() {
        let todo = "---\nstatus: todo\n---\n# T\n";
        let mut b = Board::new(&[("T.md", todo), ("U.md", todo), ("V.md", todo)]);

        // An unsaved draft already holds a newer value the card doesn't show.
        b.app
            .edit_frontmatter("T.md", false, |s| {
                crate::ui::frontmatter::set_or_insert_scalar(s, "status", "blocked")
            })
            .unwrap();
        b.move_to("T.md", "done");
        assert_eq!(
            b.app.author.draft_text("T.md"),
            Some("---\nstatus: blocked\n---\n# T\n")
        );
        assert_eq!(b.disk("T.md"), todo);

        // Disk changed after indexing and no draft is open.
        let newer = "---\nstatus: blocked\n---\n# U\n";
        std::fs::write(b.root.join("U.md"), newer).unwrap();
        b.move_to("U.md", "done");
        assert_eq!(b.disk("U.md"), newer);
        assert!(!b.app.author.dirty("U.md"));

        // An unrelated unsaved body edit survives a valid move, which then
        // waits with that draft instead of being saved or reported as done.
        b.app
            .edit_frontmatter("V.md", false, |s| Ok(format!("{s}more\n")))
            .unwrap();
        b.move_to("V.md", "done");
        assert_eq!(
            b.app.author.draft_text("V.md"),
            Some("---\nstatus: done\n---\n# T\nmore\n")
        );
        assert_eq!(b.disk("V.md"), todo);
        b.quiet();
        assert!(b.app.author.last_move().is_none());
    }

    #[test]
    fn moves_report_their_save_and_stay_undoable_after_the_draft_closes() {
        let raw = "\u{feff}---\r\nstatus: todo\r\nowner: me\r\n---\r\n# T\r\n";
        let s_raw = raw.replace("# T", "# S");
        let mut b = Board::new(&[("T.md", raw), ("S.md", &s_raw)]);

        // Nothing is claimed before the save completes.
        b.move_to("T.md", "done");
        assert_eq!(b.disk("T.md"), raw);
        let reports = b.settle();
        assert_eq!(reports, [("Moved T to done.".to_owned(), false)]);
        assert_eq!(b.disk("T.md"), raw.replace("todo", "done"));
        // No tab owns the note, so its draft is gone; undo must not need it.
        assert_eq!(b.app.author.draft_text("T.md"), None);
        b.reindex();
        assert_eq!(b.lane("T.md"), "done");
        assert!(b.app.author.last_move().is_some());

        b.act(LaneAction::Undo);
        assert_eq!(b.settle(), [("Moved T back.".to_owned(), false)]);
        assert_eq!(b.disk("T.md"), raw);
        assert!(b.app.author.last_move().is_none(), "undo is not undoable");

        // Undo refuses to revert a newer external edit.
        b.reindex();
        b.move_to("T.md", "done");
        b.settle();
        let external = raw.replace("todo", "shipped");
        std::fs::write(b.root.join("T.md"), &external).unwrap();
        b.act(LaneAction::Undo);
        assert_eq!(b.disk("T.md"), external);
        assert!(!b.app.author.dirty("T.md"));
        b.quiet();
        assert!(b.app.author.last_move().is_none());

        // A save that fails is reported as a failure, never as a move.
        let s = b.id("S.md");
        b.app
            .edit_frontmatter("S.md", false, |src| Ok(src.to_owned()))
            .unwrap();
        let elsewhere = s_raw.replace("# S", "# Changed elsewhere");
        std::fs::write(b.root.join("S.md"), &elsewhere).unwrap();
        let action = b.app.lane_move(s, "done");
        b.act(action);
        let reports = b.settle();
        assert_eq!(reports.len(), 1);
        assert!(reports[0].1, "{reports:?}");
        assert!(
            reports[0].0.starts_with("S wasn't moved to done."),
            "{reports:?}"
        );
        assert_eq!(b.disk("S.md"), elsewhere);
        assert!(b.app.author.last_move().is_none());

        // A known save problem refuses further moves without touching the draft.
        let draft = b.app.author.draft_text("S.md").map(str::to_owned);
        let action = b.app.lane_move(s, "later");
        b.act(action);
        assert_eq!(b.app.author.draft_text("S.md").map(str::to_owned), draft);
        b.quiet();
    }

    impl Board {
        /// One tick, as one frame does.
        fn tick(&mut self) -> Vec<(String, bool)> {
            let app = &mut self.app;
            app.author
                .tick(&self.ctx, &mut app.feed, &app.root, &app.ws.tabs);
            app.author.take_reports()
        }
        /// Ticks until the draft of `path` has nothing left to write, and
        /// returns every report on the way.
        fn drain(&mut self, path: &str) -> Vec<(String, bool)> {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            let mut reports = self.tick();
            while self.app.author.busy(path) {
                assert!(std::time::Instant::now() < deadline, "{path} stays busy");
                std::thread::sleep(std::time::Duration::from_millis(2));
                reports.extend(self.tick());
            }
            reports.extend(self.tick());
            reports
        }
        fn set(&mut self, path: &str, value: &'static str) {
            self.app
                .edit_frontmatter(path, false, |s| {
                    crate::ui::frontmatter::set_or_insert_scalar(s, "status", value)
                })
                .unwrap();
        }
    }

    /// A move that waits in a dirty draft is confirmed by that draft's
    /// autosave, then undone without losing the other change it was saved with.
    #[test]
    fn draft_moves_become_undoable_once_their_save_is_confirmed() {
        let todo = "---\nstatus: todo\n---\n# V\n";
        let mut b = Board::new(&[("V.md", todo)]);
        b.app
            .edit_frontmatter("V.md", false, |s| Ok(format!("{s}more\n")))
            .unwrap();
        b.move_to("V.md", "done");
        b.quiet();
        assert!(b.app.author.last_move().is_none());
        assert_eq!(b.disk("V.md"), todo);

        b.app.author.backdate("V.md");
        assert_eq!(b.settle(), [("Moved V to done.".to_owned(), false)]);
        let both = "---\nstatus: done\n---\n# V\nmore\n";
        assert_eq!(b.disk("V.md"), both);
        // No tab owns the card, so its clean draft is gone; undo remains.
        assert_eq!(b.app.author.draft_text("V.md"), None);
        assert!(b.app.author.last_move().is_some());

        b.act(LaneAction::Undo);
        assert_eq!(b.settle(), [("Moved V back.".to_owned(), false)]);
        assert_eq!(b.disk("V.md"), both.replace("done", "todo"));
        assert!(b.app.author.last_move().is_none());
    }

    #[test]
    fn coalesced_moves_report_and_undo_only_the_last_move_of_a_field() {
        let original = "---\nstatus: todo\n---\n# A\n";
        let mut b = Board::new(&[("A.md", original)]);
        b.app
            .edit_frontmatter("A.md", false, |s| Ok(format!("{s}more\n")))
            .unwrap();
        // All these edits happen before the desk gets its next tick. The
        // board still shows the indexed value each time the move is offered.
        b.move_to("A.md", "done");
        b.set("A.md", "todo");
        b.move_to("A.md", "done");
        b.app.author.backdate("A.md");
        assert_eq!(b.drain("A.md"), [("Moved A to done.".into(), false)]);
        assert_eq!(
            b.disk("A.md"),
            format!("{}more\n", original.replace("todo", "done"))
        );
        b.act(LaneAction::Undo);
        assert_eq!(b.drain("A.md"), [("Moved A back.".into(), false)]);
        assert_eq!(b.disk("A.md"), format!("{original}more\n"));
        assert!(b.app.author.last_move().is_none());

        // Restoring a superseded destination by typing isn't a board move.
        b.move_to("A.md", "done");
        b.set("A.md", "todo");
        b.set("A.md", "done");
        b.app.author.backdate("A.md");
        assert!(b.drain("A.md").is_empty());
        assert_eq!(
            b.disk("A.md"),
            format!("{}more\n", original.replace("todo", "done"))
        );
        assert!(b.app.author.last_move().is_none());
    }

    /// Only a save of the move's own copy and revision that wrote its value
    /// reports it; superseded or cancelled moves never enter Undo.
    #[test]
    fn superseded_or_cancelled_moves_are_never_reported_or_undoable() {
        let note = |name: &str| format!("---\nstatus: todo\n---\n# {name}\n");
        let (t, u, w, a) = (note("T"), note("U"), note("W"), note("A"));
        let mut b = Board::new(&[("T.md", &t), ("U.md", &u), ("W.md", &w), ("A.md", &a)]);

        // Reverted before its save was dispatched: nothing to save or report.
        b.move_to("T.md", "done");
        b.set("T.md", "todo");
        assert_eq!(b.drain("T.md"), []);
        b.quiet();
        assert_eq!(b.disk("T.md"), t);
        assert!(b.app.author.last_move().is_none());

        // Changed again right after its save was dispatched: that save is
        // superseded, so neither it nor the newer autosave reports the move.
        b.move_to("U.md", "done");
        assert_eq!(b.tick(), []);
        b.set("U.md", "blocked");
        b.app.author.backdate("U.md");
        assert_eq!(b.drain("U.md"), []);
        assert_eq!(b.disk("U.md"), u.replace("todo", "blocked"));
        assert!(b.app.author.last_move().is_none());

        // Reloaded before saving: reported as not moved.
        b.move_to("W.md", "done");
        b.app.author.reload_batch(None, &["W.md".to_owned()]);
        let reports = b.settle();
        assert_eq!(reports.len(), 1, "{reports:?}");
        assert!(reports[0].1, "{reports:?}");
        assert!(
            reports[0].0.starts_with("W wasn't moved to done."),
            "{reports:?}"
        );
        assert_eq!(b.disk("W.md"), w);
        assert!(b.app.author.last_move().is_none());

        // Repeated undo walks back through each saved move in turn.
        b.move_to("A.md", "doing");
        assert_eq!(b.settle(), [("Moved A to doing.".to_owned(), false)]);
        b.reindex();
        b.move_to("A.md", "done");
        assert_eq!(b.settle(), [("Moved A to done.".to_owned(), false)]);
        b.act(LaneAction::Undo);
        assert_eq!(b.settle(), [("Moved A back.".to_owned(), false)]);
        assert_eq!(b.disk("A.md"), a.replace("todo", "doing"));
        b.act(LaneAction::Undo);
        assert_eq!(b.settle(), [("Moved A back.".to_owned(), false)]);
        assert_eq!(b.disk("A.md"), a);
        assert!(b.app.author.last_move().is_none());
        b.act(LaneAction::Undo);
        b.quiet();
        assert_eq!(b.disk("A.md"), a);
    }

    #[test]
    fn denied_writes_are_reported_as_failed_moves() {
        let raw = "---\nstatus: todo\n---\n# R\n";
        let mut b = Board::new(&[("R.md", raw)]);
        let path = b.root.join("R.md");
        let mut perms = std::fs::metadata(&path).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&path, perms.clone()).unwrap();
        b.move_to("R.md", "done");
        let reports = b.settle();
        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        std::fs::set_permissions(&path, perms).unwrap();
        assert_eq!(reports.len(), 1);
        assert!(reports[0].1, "{reports:?}");
        assert_eq!(b.disk("R.md"), raw);
        assert!(b.app.author.last_move().is_none());
    }
}
