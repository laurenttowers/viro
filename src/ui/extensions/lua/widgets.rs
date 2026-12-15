use super::*;
use mlua::{Error as E, Value};
pub(super) struct Widget {
    kind: String,
    text: String,
    path: String,
    value: Json,
    min: f64,
    max: f64,
    action: Option<Function>,
    children: Vec<Self>,
}
pub(super) enum Click {
    Call(Function, Json),
    Note(String),
}
fn string(t: &Table, k: &str) -> mlua::Result<String> {
    let s = t.raw_get::<Option<String>>(k)?.unwrap_or_default();
    if !clean_display(&s) {
        return Err(E::runtime("unsafe widget string"));
    }
    if s.len() > 2048 {
        return Err(E::runtime("widget string too long"));
    }
    Ok(s)
}
impl Widget {
    pub fn parse(t: Table, depth: usize, left: &mut usize) -> mlua::Result<Self> {
        if depth > 12 || *left == 0 {
            return Err(E::runtime("widget tree limit"));
        }
        *left -= 1;
        let kind = string(&t, "type")?;
        let mut children = vec![];
        match kind.as_str() {
            "row" | "col" | "card" => {
                let list = t.raw_get::<Table>("children")?;
                if list.raw_len() > *left {
                    return Err(E::runtime("too many children"));
                }
                for i in 1..=list.raw_len() {
                    children.push(Self::parse(list.raw_get(i)?, depth + 1, left)?)
                }
            }
            "heading" | "text" | "muted" | "badge" | "button" | "input" | "toggle" | "slider"
            | "progress" | "metric" | "note_link" | "divider" | "spacer" => {}
            _ => return Err(E::runtime("unknown widget type")),
        }
        let value = match t.raw_get::<Value>("value")? {
            Value::Nil => Json::Null,
            Value::Boolean(b) => b.into(),
            Value::Integer(i) => i.into(),
            Value::Number(x) if x.is_finite() => x.into(),
            Value::String(_) => string(&t, "value")?.into(),
            _ => return Err(E::runtime("invalid widget value")),
        };
        let min = t.raw_get::<Option<f64>>("min")?.unwrap_or(0.);
        let max = t.raw_get::<Option<f64>>("max")?.unwrap_or(100.);
        if !(min < max && min >= -1e9 && max <= 1e9) {
            return Err(E::runtime("invalid widget range"));
        }
        Ok(Self {
            kind,
            text: string(&t, "text")?,
            path: string(&t, "path")?,
            value,
            min,
            max,
            action: t.raw_get("action")?,
            children,
        })
    }
    pub fn show(&mut self, ui: &mut Ui, click: &mut Option<Click>) {
        let p = tokens();
        let text = self.text.as_str();
        let mut change = None;
        let content = |ui: &mut Ui| {
            for (i, w) in self.children.iter_mut().enumerate() {
                ui.push_id(i, |ui| w.show(ui, click));
            }
        };
        match self.kind.as_str() {
            "row" => {
                ui.horizontal_wrapped(content);
            }
            "col" => {
                ui.vertical(content);
            }
            "card" => {
                surface(p.panel, 10).show(ui, |ui| ui.vertical(content));
            }
            "heading" => {
                ui.heading(text);
            }
            "muted" => {
                ui.colored_label(p.muted, text);
            }
            "badge" => {
                ui.label(
                    RichText::new(text)
                        .background_color(p.selected)
                        .color(p.accent),
                );
            }
            "button" => {
                if ui.button(text).clicked() {
                    change = Some(Json::Null)
                }
            }
            "input" => {
                let mut s = self.value.as_str().unwrap_or_default().to_owned();
                if ui
                    .add(TextEdit::singleline(&mut s).hint_text(text).char_limit(512))
                    .changed()
                {
                    change = Some(s.into())
                }
            }
            "toggle" => {
                let mut b = self.value.as_bool().unwrap_or_default();
                if ui.checkbox(&mut b, text).changed() {
                    change = Some(b.into())
                }
            }
            "slider" => {
                let mut x = self
                    .value
                    .as_f64()
                    .unwrap_or(self.min)
                    .clamp(self.min, self.max);
                if ui
                    .add(Slider::new(&mut x, self.min..=self.max).text(text))
                    .changed()
                {
                    change = Some(x.into())
                }
            }
            "progress" => {
                ui.add(
                    ProgressBar::new(self.value.as_f64().unwrap_or_default().clamp(0., 1.) as f32)
                        .text(text),
                );
            }
            "metric" => {
                ui.vertical(|ui| {
                    ui.small(text);
                    ui.heading(
                        self.value
                            .as_str()
                            .map_or_else(|| self.value.to_string(), str::to_owned),
                    );
                });
            }
            "note_link" => {
                if ui
                    .link(if text.is_empty() { &self.path } else { text })
                    .clicked()
                {
                    *click = Some(Click::Note(self.path.clone()))
                }
            }
            "divider" => {
                ui.separator();
            }
            "spacer" => ui.add_space(self.value.as_f64().unwrap_or(8.).clamp(0., 64.) as f32),
            _ => {
                ui.colored_label(p.text, text);
            }
        }
        if let Some(v) = change {
            self.value = v.clone();
            if let Some(f) = &self.action {
                *click = Some(Click::Call(f.clone(), v))
            }
        }
    }
}
