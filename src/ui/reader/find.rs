use super::*;
use regex::{Regex, RegexBuilder};

const PAGE: usize = 4096;
#[derive(Default)]
pub(super) struct Find {
    query: String,
    case: bool,
    word: bool,
    regex: bool,
    pub pattern: Option<Regex>,
    matches: Vec<Range<usize>>,
    checkpoints: Vec<usize>,
    page: usize,
    total: usize,
    current: usize,
    focused: bool,
    error: String,
    source: Option<Arc<str>>,
}
impl Find {
    pub(super) fn reset_focus(&mut self) {
        self.focused = false;
    }
    pub(super) fn draft(
        &mut self,
        ui: &mut Ui,
        open: &mut bool,
        text: &str,
    ) -> Option<Range<usize>> {
        let source = self
            .source
            .as_ref()
            .filter(|s| s.as_ref() == text)
            .cloned()
            .unwrap_or_else(|| Arc::from(text));
        let at = self.ui(ui, open, &source)?;
        self.pattern.as_ref()?.find_at(text, at).map(|m| m.range())
    }
    fn update(&mut self, source: &Arc<str>) {
        self.current = 0;
        self.source = Some(source.clone());
        self.matches.clear();
        self.page = 0;
        self.total = 0;
        self.checkpoints.clear();
        self.error.clear();
        self.pattern = None;
        if self.query.is_empty() {
            return;
        }
        let mut pattern = if self.regex {
            self.query.clone()
        } else {
            regex::escape(&self.query)
        };
        if self.word {
            pattern = format!(r"\b(?:{pattern})\b")
        }
        match RegexBuilder::new(&pattern)
            .case_insensitive(!self.case)
            .size_limit(1024 * 1024)
            .build()
        {
            Ok(re) => {
                for m in re.find_iter(source).filter(|m| !m.is_empty()) {
                    if self.total.is_multiple_of(PAGE) {
                        self.checkpoints.push(m.start());
                    }
                    if self.total < PAGE {
                        self.matches.push(m.range());
                    }
                    self.total += 1;
                }
                self.pattern = Some(re);
            }
            Err(e) => self.error = e.to_string(),
        }
    }

    fn current_offset(&mut self) -> Option<usize> {
        let page = self.current / PAGE;
        if page != self.page {
            let start = *self.checkpoints.get(page)?;
            let source = self.source.as_ref()?;
            let regex = self.pattern.as_ref()?;
            // Keeping the full haystack preserves word boundaries and line anchors.
            let mut cursor = start;
            self.matches.clear();
            while self.matches.len() < PAGE && cursor < source.len() {
                let Some(m) = regex.find_at(source, cursor) else {
                    break;
                };
                if m.is_empty() {
                    let Some(ch) = source[m.end()..].chars().next() else {
                        break;
                    };
                    cursor = m.end() + ch.len_utf8();
                } else {
                    self.matches.push(m.range());
                    cursor = m.end();
                }
            }
            self.page = page;
        }
        self.matches.get(self.current % PAGE).map(|m| m.start)
    }
    pub fn ui(&mut self, ui: &mut Ui, open: &mut bool, source: &Arc<str>) -> Option<usize> {
        if !*open {
            self.focused = false;
            return None;
        }
        let mut jump = None;
        squircle_panel(
            ui,
            tokens().panel,
            Stroke::new(1_f32, tokens().border),
            radius_md(),
            Margin::symmetric(12, 4),
            |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    let r = ui
                        .allocate_ui_with_layout(
                            vec2((ui.available_width() - 340.).clamp(110., 254.), CONTROL_MD),
                            Layout::top_down(Align::Min),
                            |ui| filter_field(ui, &mut self.query, "Find in Markdown"),
                        )
                        .inner;
                    let mut changed = r.changed()
                        || !self.focused
                        || self.source.as_ref().is_none_or(|s| !Arc::ptr_eq(s, source));
                    if !self.focused {
                        r.request_focus();
                        self.focused = true
                    }
                    for (flag, label, tip) in [
                        (&mut self.case, "Aa", "Case sensitive"),
                        (&mut self.word, "W", "Whole words"),
                        (&mut self.regex, ".*", "Regular expression"),
                    ] {
                        if ui_chip_button(ui, label, *flag)
                            .on_hover_text(tip)
                            .clicked()
                        {
                            *flag = !*flag;
                            changed = true;
                        }
                    }
                    if changed {
                        self.update(source)
                    }
                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    if enter {
                        r.request_focus()
                    }
                    let shift = ui.input(|i| i.modifiers.shift);
                    let n = self.total;
                    let prev = ui
                        .add_enabled_ui(n > 0, |ui| {
                            icon_button(ui, Icon::ChevronUp, "Previous match   Shift+Enter")
                                .clicked()
                        })
                        .inner
                        || (enter && shift);
                    let next = ui
                        .add_enabled_ui(n > 0, |ui| {
                            icon_button(ui, Icon::ChevronDown, "Next match   Enter").clicked()
                        })
                        .inner
                        || (enter && !shift);
                    if n > 0 && (changed || prev || next) {
                        if prev {
                            self.current = (self.current + n - 1) % n
                        }
                        if next {
                            self.current = (self.current + 1) % n
                        }
                        jump = self.current_offset()
                    }
                    if ui.available_size_before_wrap().x < 132. {
                        ui.end_row();
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_button(ui, Icon::Close, "Close find   Esc").clicked()
                            || ui.input(|i| i.key_pressed(Key::Escape))
                        {
                            *open = false;
                            self.focused = false;
                            r.surrender_focus();
                        }
                        if !self.error.is_empty() {
                            ui.colored_label(tokens().warning, "Invalid pattern")
                                .on_hover_text(&self.error);
                        } else {
                            ui.weak(format!(
                                "{} / {n}",
                                if n > 0 { self.current + 1 } else { 0 }
                            ));
                        }
                    });
                });
            },
        );
        jump
    }
}
pub(super) fn highlight(job: &mut LayoutJob, pattern: &Regex) {
    let mut matches = pattern
        .find_iter(&job.text)
        .filter(|m| !m.is_empty())
        .peekable();
    if matches.peek().is_none() {
        return;
    }
    for section in std::mem::take(&mut job.sections) {
        let mut start = section.byte_range.start;
        let end = section.byte_range.end;
        while let Some(m) = matches.peek() {
            if m.start() >= end {
                break;
            }
            if m.end() <= start {
                matches.next();
                continue;
            }
            if start < m.start() {
                let mut s = section.clone();
                s.byte_range = start..m.start();
                job.sections.push(s);
                start = m.start()
            }
            let mut s = section.clone();
            s.byte_range = start..m.end().min(end);
            s.format.background = tokens().panel.lerp_to_gamma(tokens().warning, 0.35);
            start = s.byte_range.end;
            job.sections.push(s);
            if start == end {
                break;
            }
            matches.next();
        }
        if start < end {
            let mut s = section;
            s.byte_range = start..end;
            job.sections.push(s)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paged_unicode_find_preserves_exact_counts_and_wraparound() {
        let source: Arc<str> = "é".repeat(PAGE * 3 + 4).into();
        let mut f = Find {
            query: ".".into(),
            regex: true,
            ..Default::default()
        };
        f.update(&source);
        assert_eq!(f.total, PAGE * 3 + 4);
        assert_eq!(f.checkpoints.len(), 4);
        for step in [PAGE + 1, PAGE * 3 + 3, 0, PAGE - 1] {
            f.current = step;
            assert_eq!(f.current_offset(), Some(step * 2));
            assert!(f.matches.len() <= PAGE);
        }
    }
    #[test]
    fn unicode_find_preserves_byte_offsets_and_formats() {
        let source: Arc<str> = "Été étés été".into();
        let mut f = Find {
            query: "été".into(),
            word: true,
            ..Default::default()
        };
        f.update(&source);
        assert_eq!(f.matches.len(), 2);
        assert_eq!(&source[f.matches[1].clone()], "été");
        let mut job = LayoutJob::default();
        job.append("É", 0., TextFormat::default());
        job.append("té été", 0., TextFormat::default());
        highlight(&mut job, f.pattern.as_ref().unwrap());
        assert_eq!(job.sections.len(), 4);
        f.regex = true;
        f.query = "[".into();
        f.update(&source);
        assert!(!f.error.is_empty());
    }
}
