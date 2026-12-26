//! Everything that draws. Functions only read the state and push `Action`s, except for text
//! fields and window-open flags, which egui edits in place.

use std::path::{Path, PathBuf};
use std::sync::PoisonError;
use std::sync::atomic::Ordering;
use std::time::Duration;

use eframe::egui::{
    self, Align, Button, CentralPanel, Color32, ComboBox, CornerRadius, Frame, Key, Label, Layout,
    Margin, Modifiers, Panel, ProgressBar, Rect, RichText, ScrollArea, Sense, Stroke, TextEdit, Ui,
    pos2, vec2,
};
use egui_extras::{Column as Col, TableBuilder};

use super::table::Column;
use super::theme::{self, Palette, bold, glyph, icon, palette};
use super::{Action, App, Level, Scope};
use crate::export::{Conflict, Problem, Target};
use crate::filter::{Field, Kind};
use crate::icons;
use crate::search::{MAX_HITS, Outcome};
use crate::settings::{Lang, ThemeChoice};
use crate::timefmt::{self, group_digits};
use crate::vss::ListError;

type Actions = Vec<Action>;

const ROW_H: f32 = 26.0;
const TREE_ROW_H: f32 = 26.0;

fn icon_button(ui: &mut Ui, g: &str, tip: &str, enabled: bool) -> egui::Response {
    let b = Button::new(icon(g, 14.0)).min_size(vec2(32.0, 30.0)).frame_when_inactive(false);
    let r = ui.add_enabled(enabled, b).on_hover_text(tip).on_disabled_hover_text(tip);
    // Screen readers and tests need words, not a private-use glyph.
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, tip));
    r
}

fn icon_text(ui: &Ui, g: &str, text: &str, color: Color32) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let fmt = |font: egui::FontId| egui::TextFormat {
        font_id: font,
        color,
        valign: Align::Center,
        ..Default::default()
    };
    job.append(g, 0.0, fmt(egui::FontId::new(14.0, theme::icon_font())));
    job.append(text, 7.0, fmt(egui::TextStyle::Button.resolve(ui.style())));
    job
}

fn name_combo(r: &egui::Response, name: &str) {
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, name));
}

fn cell(ui: &mut Ui, text: impl Into<RichText>) {
    ui.add(Label::new(text.into()).truncate().selectable(false));
}

impl App {
    pub(super) fn keyboard(&mut self, ui: &Ui, out: &mut Actions) {
        let ctx = ui.ctx().clone();
        let blocked = self.conflict.is_some()
            || self.report_open.is_some()
            || self.about_open
            || self.confirm_close;
        if blocked {
            return;
        }
        let pressed = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        if pressed(Modifiers::COMMAND, Key::F) {
            self.focus_search = true;
        }
        if pressed(Modifiers::NONE, Key::F5) {
            out.push(Action::Refresh);
        }
        if pressed(Modifiers::ALT, Key::ArrowLeft) {
            out.push(Action::Back);
        }
        if pressed(Modifiers::ALT, Key::ArrowRight) {
            out.push(Action::Forward);
        }
        if pressed(Modifiers::ALT, Key::ArrowUp) {
            out.push(Action::Up);
        }
        if ctx.text_edit_focused() || egui::Popup::is_any_open(&ctx) {
            return;
        }
        if pressed(Modifiers::COMMAND, Key::A) {
            self.table.select_all();
        }
        if pressed(Modifiers::NONE, Key::Backspace) {
            out.push(Action::Up);
        }
        if pressed(Modifiers::NONE, Key::Escape) {
            if !self.filter.is_empty() {
                out.push(Action::ClearFilter);
            } else {
                self.table.clear_selection();
            }
        }
        if pressed(Modifiers::NONE, Key::Enter)
            && let Some(c) = self.table.cursor
            && let Some(pos) = self.table.view.iter().position(|i| *i == c)
        {
            out.push(Action::Open(pos));
        }
        for (key, delta) in [
            (Key::ArrowDown, 1),
            (Key::ArrowUp, -1),
            (Key::PageDown, 20),
            (Key::PageUp, -20),
            (Key::End, isize::MAX),
            (Key::Home, isize::MIN),
        ] {
            for (m, extend) in [(Modifiers::SHIFT, true), (Modifiers::NONE, false)] {
                if pressed(m, key) {
                    self.scroll_to = self.table.move_cursor(delta, extend).or(self.scroll_to);
                }
            }
        }
    }

    pub(super) fn draw(&mut self, ui: &mut Ui, out: &mut Actions) {
        let p = palette(ui);
        let bar = Frame::new().fill(p.bg).inner_margin(Margin::symmetric(12, 6));
        Panel::top("top").frame(bar).show_separator_line(false).show(ui, |ui| {
            ui.add_space(2.0);
            self.snapshot_bar(ui, p, out);
            ui.add_space(2.0);
            self.path_bar(ui, p, out);
            if self.show_filters {
                self.filter_bar(ui, p, out);
            }
        });
        Panel::bottom("status")
            .frame(Frame::new().fill(p.bg).inner_margin(Margin::symmetric(14, 5)))
            .show_separator_line(false)
            .show(ui, |ui| self.status_bar(ui, p, out));
        if !self.jobs.is_empty() {
            Panel::bottom("jobs")
                .frame(Frame::new().fill(p.bg).inner_margin(Margin::symmetric(12, 4)))
                .show_separator_line(false)
                .show(ui, |ui| self.jobs_panel(ui, p, out));
        }
        let has_snapshot = self.snapshot().is_some();
        if has_snapshot {
            Panel::left("tree")
                .frame(card(p).outer_margin(Margin { left: 12, right: 4, top: 2, bottom: 2 }))
                .default_size(250.0)
                .size_range(160.0..=560.0)
                .resizable(true)
                .show_separator_line(false)
                .show(ui, |ui| self.tree_panel(ui, p, out));
        }
        CentralPanel::default()
            .frame(Frame::new().fill(p.bg).inner_margin(Margin {
                left: if has_snapshot { 4 } else { 12 },
                right: 12,
                top: 2,
                bottom: 2,
            }))
            .show(ui, |ui| {
                self.notice_bar(ui, p);
                card(p).show(ui, |ui| {
                    ui.set_min_size(ui.available_size());
                    if has_snapshot {
                        // Narrow windows scroll sideways instead of cutting columns off.
                        ScrollArea::horizontal()
                            .id_salt("sideways")
                            .auto_shrink(false)
                            .show(ui, |ui| self.table_panel(ui, p, out));
                    } else {
                        self.empty_panel(ui, p, out);
                    }
                });
            });
        self.conflict_dialog(ui, p, out);
        self.report_dialog(ui, p, out);
        self.about_dialog(ui, p);
        self.close_dialog(ui, p);
    }

    // ------------------------------------------------------------ top

    fn snapshot_bar(&mut self, ui: &mut Ui, p: &Palette, out: &mut Actions) {
        let lang = self.settings.lang;
        ui.horizontal(|ui| {
            let vol = self.volume().map(|v| v.title()).unwrap_or_else(|| "–".into());
            let job = icon_text(ui, glyph::DRIVE, &vol, p.text);
            let combo = ComboBox::from_id_salt("volume").selected_text(job).width(150.0);
            let r = combo.show_ui(ui, |ui| {
                for v in &self.volumes {
                    let n = v.snapshots.len();
                    let on = Some(&v.id) == self.vol_id.as_ref();
                    let text = format!("{}   ({n} snapshot)", v.title());
                    let color = if n == 0 { p.weak } else { p.text };
                    if ui.selectable_label(on, RichText::new(text).color(color)).clicked() {
                        out.push(Action::Volume(v.id.clone()));
                    }
                }
            });
            name_combo(&r.response, lang.t("Ổ đĩa", "Drive"));

            let (older, newer) = (self.neighbour(-1), self.neighbour(1));
            if icon_button(ui, glyph::LEFT, lang.t("Bản cũ hơn", "Older snapshot"), older.is_some())
                .clicked()
            {
                out.extend(older.map(Action::Snapshot));
            }
            self.snapshot_picker(ui, p, out);
            if icon_button(ui, glyph::RIGHT, lang.t("Bản mới hơn", "Newer snapshot"), newer.is_some())
                .clicked()
            {
                out.extend(newer.map(Action::Snapshot));
            }
            let tip = lang.t("Đọc lại (F5)", "Refresh (F5)");
            if icon_button(ui, glyph::REFRESH, tip, !self.refreshing).clicked() {
                out.push(Action::Refresh);
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self.menu(ui, p);
                let n = self.table.selected.len();
                let ready = n > 0 && !self.picking && self.snapshot().is_some();
                let hint = lang.t(
                    "Chọn tệp hoặc thư mục trong danh sách trước",
                    "Select files or folders in the list first",
                );
                let zip_text = lang.t("Xuất ZIP", "Export ZIP");
                let dir_text = lang.t("Xuất ra thư mục", "Export to folder");
                let (fill, fg) = if ready { (p.accent, p.on_accent) } else { (p.field, p.weak) };
                let zip = Button::new(icon_text(ui, glyph::ZIP, zip_text, fg))
                    .fill(fill)
                    .min_size(vec2(0.0, 30.0));
                let zip = ui.add_enabled(ready, zip).on_disabled_hover_text(hint);
                let fg = if ready { p.text } else { p.weak };
                let dir = Button::new(icon_text(ui, glyph::SAVE_TO, dir_text, fg))
                    .min_size(vec2(0.0, 30.0));
                let dir = ui.add_enabled(ready, dir).on_disabled_hover_text(hint);
                for (r, zip) in [(zip, true), (dir, false)] {
                    if r.clicked() {
                        out.push(self.export_selection(zip));
                    }
                }
            });
        });
    }

    pub(super) fn export_selection(&self, zip: bool) -> Action {
        Action::Export {
            zip,
            items: self.table.selection().map(|r| r.rel()).collect(),
            // Search results come from many folders: keep the paths so names cannot clash.
            keep_paths: self.in_results,
        }
    }

    fn snapshot_picker(&mut self, ui: &mut Ui, p: &Palette, out: &mut Actions) {
        let lang = self.settings.lang;
        let now = timefmt::now();
        let text = match self.snapshot() {
            Some(s) => format!(
                "{}   ({})",
                timefmt::format(s.created, lang),
                timefmt::relative(s.created, now, lang)
            ),
            None => lang.t("Chọn thời điểm", "Pick a date").to_owned(),
        };
        let job = icon_text(ui, glyph::CALENDAR, &text, p.text);
        let combo = ComboBox::from_id_salt("snapshot").selected_text(job).width(290.0);
        let r = combo.show_ui(ui, |ui| {
            let Some(v) = self.volume() else { return };
            let mut day = String::new();
            for s in &v.snapshots {
                let d = timefmt::format_day(s.created, lang);
                if d != day {
                    ui.add_space(4.0);
                    ui.label(RichText::new(&d).family(bold()).size(12.5).color(p.weak));
                    day = d;
                }
                let time = timefmt::to_local(s.created)
                    .map_or_else(|| "?".into(), |t| t.format("%H:%M").to_string());
                let line = format!("{time}     {}", timefmt::relative(s.created, now, lang));
                let on = Some(&s.id) == self.snap_id.as_ref();
                if ui.selectable_label(on, line).clicked() {
                    out.push(Action::Snapshot(s.id.clone()));
                }
            }
        });
        name_combo(&r.response, lang.t("Thời điểm", "Date"));
    }

    fn menu(&mut self, ui: &mut Ui, p: &Palette) {
        let before = self.settings.clone();
        let lang = before.lang;
        let more = Button::new(icon(glyph::MORE, 14.0))
            .min_size(vec2(32.0, 30.0))
            .frame_when_inactive(false);
        let (r, _) = egui::containers::menu::MenuButton::from_button(more).ui(ui, |ui| {
            ui.set_min_width(230.0);
            let head = |ui: &mut Ui, t: &str| {
                ui.label(RichText::new(t).size(12.0).color(p.weak));
            };
            head(ui, "Ngôn ngữ / Language");
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.settings.lang, Lang::Vi, "Tiếng Việt");
                ui.selectable_value(&mut self.settings.lang, Lang::En, "English");
            });
            head(ui, lang.t("Giao diện", "Appearance"));
            ui.horizontal(|ui| {
                for (t, vi, en) in [
                    (ThemeChoice::System, "Theo Windows", "Windows"),
                    (ThemeChoice::Light, "Sáng", "Light"),
                    (ThemeChoice::Dark, "Tối", "Dark"),
                ] {
                    ui.selectable_value(&mut self.settings.theme, t, lang.t(vi, en));
                }
            });
            ui.separator();
            ui.checkbox(
                &mut self.settings.show_hidden,
                lang.t("Hiện tệp ẩn và tệp hệ thống", "Show hidden and system files"),
            );
            ui.separator();
            if ui
                .button(lang.t("Cài đặt System Protection…", "System Protection settings…"))
                .clicked()
            {
                self.open_system_protection();
            }
            if ui.button(lang.t("Giới thiệu và phím tắt", "About and shortcuts")).clicked() {
                self.about_open = true;
            }
        });
        let name = lang.t("Tuỳ chọn", "Options");
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
        if self.settings != before {
            self.settings_changed();
            if self.settings.show_hidden != before.show_hidden {
                self.refresh_view();
            }
        }
    }

    fn open_system_protection(&mut self) {
        let exe = crate::vss::windows_dir().join(r"System32\SystemPropertiesProtection.exe");
        if std::process::Command::new(exe).spawn().is_err() {
            let t = self.t(
                "Windows trên máy này không có trang System Protection.",
                "This edition of Windows has no System Protection page.",
            );
            self.say(Level::Warn, t);
        }
    }

    fn path_bar(&mut self, ui: &mut Ui, p: &Palette, out: &mut Actions) {
        let lang = self.settings.lang;
        ui.horizontal(|ui| {
            let ready = self.snapshot().is_some();
            for (g, tip, on, a) in [
                (
                    glyph::BACK,
                    lang.t("Lùi (Alt+←)", "Back (Alt+←)"),
                    !self.back.is_empty(),
                    Action::Back,
                ),
                (
                    glyph::FORWARD,
                    lang.t("Tiến (Alt+→)", "Forward (Alt+→)"),
                    !self.forward.is_empty(),
                    Action::Forward,
                ),
                (
                    glyph::UP,
                    lang.t("Thư mục cha (Backspace)", "Parent folder (Backspace)"),
                    self.in_results || !self.cwd.as_os_str().is_empty(),
                    Action::Up,
                ),
            ] {
                if icon_button(ui, g, tip, on && ready).clicked() {
                    out.push(a);
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self.search_box(ui, p, out);
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    self.breadcrumbs(ui, p, out);
                });
            });
        });
    }

    fn breadcrumbs(&self, ui: &mut Ui, p: &Palette, out: &mut Actions) {
        let Some(v) = self.volume() else { return };
        if self.snapshot().is_none() {
            return;
        }
        let mut parts: Vec<(String, PathBuf)> = vec![(v.title(), PathBuf::new())];
        let mut acc = PathBuf::new();
        for c in self.cwd.components() {
            acc.push(c);
            parts.push((c.as_os_str().to_string_lossy().into_owned(), acc.clone()));
        }
        // Drop folders from the left until the rest fits.
        let font = egui::TextStyle::Button.resolve(ui.style());
        let width = |s: &str| {
            ui.painter().layout_no_wrap(s.to_owned(), font.clone(), p.text).size().x + 42.0
        };
        let mut room = ui.available_width() - 40.0;
        let mut first = parts.len();
        while first > 0 {
            room -= width(&parts[first - 1].0);
            if room < 0.0 && first < parts.len() {
                break;
            }
            first -= 1;
        }
        ui.spacing_mut().item_spacing.x = 2.0;
        if first > 0 {
            ui.menu_button("…", |ui| {
                for (name, rel) in &parts[..first] {
                    if ui.button(name).clicked() {
                        out.push(Action::Navigate(rel.clone()));
                    }
                }
            });
        }
        let last = parts.len() - 1;
        for (i, (name, rel)) in parts.iter().enumerate().skip(first) {
            if i > 0 {
                ui.label(icon(glyph::RIGHT, 9.0).color(p.weak));
            }
            let text = if i == last {
                RichText::new(name).family(bold())
            } else {
                RichText::new(name).color(p.weak)
            };
            if ui.add(Button::new(text).frame_when_inactive(false).truncate()).clicked() {
                out.push(Action::Navigate(rel.clone()));
            }
        }
    }

    /// Laid out right to left.
    fn search_box(&mut self, ui: &mut Ui, p: &Palette, out: &mut Actions) {
        let lang = self.settings.lang;
        let n = self.filter.extra_count();
        let color = if n > 0 || self.show_filters { p.accent } else { p.text };
        let label = if n > 0 {
            format!("{} ({n})", lang.t("Bộ lọc", "Filters"))
        } else {
            lang.t("Bộ lọc", "Filters").to_owned()
        };
        let b = Button::new(icon_text(ui, glyph::FILTER, &label, color))
            .selected(self.show_filters)
            .min_size(vec2(0.0, 30.0));
        if ui.add(b).clicked() {
            self.show_filters = !self.show_filters;
        }

        let scope_name = |s| match s {
            Scope::Folder => lang.t("Thư mục này", "This folder"),
            Scope::Below => lang.t("Cả thư mục con", "With subfolders"),
            Scope::Snapshot => lang.t("Toàn bộ snapshot", "Whole snapshot"),
        };
        let before = self.scope;
        let combo =
            ComboBox::from_id_salt("scope").selected_text(scope_name(self.scope)).width(150.0);
        let r = combo.show_ui(ui, |ui| {
            for s in [Scope::Folder, Scope::Below, Scope::Snapshot] {
                ui.selectable_value(&mut self.scope, s, scope_name(s));
            }
        });
        name_combo(&r.response, lang.t("Phạm vi tìm", "Search scope"));
        if self.scope != before {
            out.push(Action::FilterChanged);
        }

        let bad = self.filter_error.as_ref().filter(|e| e.field == Field::Text).cloned();
        let hint = match (self.filter.regex, self.scope) {
            (true, _) => lang.t("Biểu thức regex", "Regular expression"),
            (_, Scope::Folder) => lang.t("Lọc: báo cáo, *.xlsx", "Filter: report, *.xlsx"),
            _ => lang.t("Tìm: báo cáo, *.xlsx", "Search: report, *.xlsx"),
        };
        let border = if bad.is_some() { p.error } else { p.border };
        let r = Frame::new()
            .fill(p.field)
            .stroke(Stroke::new(1.0, border))
            .corner_radius(6)
            .inner_margin(Margin { left: 8, right: 4, top: 0, bottom: 0 })
            .show(ui, |ui| {
                ui.set_height(28.0);
                if self.filter.text.is_empty() {
                    ui.add_space(24.0);
                } else {
                    let x = Button::new(icon(glyph::CLOSE, 10.0)).frame(false);
                    let tip = lang.t("Xoá ô tìm (Esc)", "Clear (Esc)");
                    if ui.add(x).on_hover_text(tip).clicked() {
                        out.push(Action::ClearFilter);
                    }
                }
                let edit = TextEdit::singleline(&mut self.filter.text)
                    .id_salt("search")
                    .hint_text(hint)
                    .frame(Frame::NONE)
                    .align(egui::Align2::LEFT_CENTER)
                    .min_size(vec2(0.0, 28.0))
                    .desired_width(210.0);
                let r = ui.add(edit);
                ui.label(icon(glyph::SEARCH, 13.0).color(p.weak));
                r
            })
            .inner;
        if std::mem::take(&mut self.focus_search) {
            r.request_focus();
        }
        if r.changed() {
            out.push(Action::FilterChanged);
        }
        if r.has_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
            out.push(Action::ClearFilter);
        }
        if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            out.push(Action::SearchNow);
        }
        if let Some(e) = bad {
            r.on_hover_text(e.detail);
        }
    }

    fn filter_bar(&mut self, ui: &mut Ui, p: &Palette, out: &mut Actions) {
        let lang = self.settings.lang;
        let before = self.filter.clone();
        let bad = self.filter_error.as_ref().map(|e| e.field);
        ui.add_space(4.0);
        card(p).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                let f = &mut self.filter;
                for (k, vi, en) in [
                    (Kind::Any, "Tất cả", "Everything"),
                    (Kind::Files, "Chỉ tệp", "Files"),
                    (Kind::Folders, "Chỉ thư mục", "Folders"),
                ] {
                    ui.selectable_value(&mut f.kind, k, lang.t(vi, en));
                }
                ui.add_space(8.0);
                let field = |ui: &mut Ui, name: &str, v: &mut String, hint, w, which| {
                    ui.label(RichText::new(name).color(p.weak));
                    let is_bad = bad.is_some() && bad == which;
                    let e = TextEdit::singleline(v)
                        .id_salt(name)
                        .hint_text(hint)
                        .desired_width(w)
                        .text_color_opt(is_bad.then_some(p.error))
                        .margin(Margin::symmetric(8, 5));
                    let r = ui.add(e);
                    if is_bad {
                        r.on_hover_text(lang.t("Chưa hiểu giá trị này", "This value is not valid"));
                    }
                };
                field(ui, lang.t("Đuôi tệp", "Extensions"), &mut f.exts, "docx; xlsx", 100.0, None);
                field(
                    ui,
                    lang.t("Cỡ từ", "Size from"),
                    &mut f.min_size,
                    "10 MB",
                    64.0,
                    Some(Field::MinSize),
                );
                field(ui, lang.t("đến", "to"), &mut f.max_size, "2 GB", 64.0, Some(Field::MaxSize));
                let day = lang.t("nn/tt/nnnn", "dd/mm/yyyy");
                field(
                    ui,
                    lang.t("Sửa từ ngày", "Modified from"),
                    &mut f.from_day,
                    day,
                    100.0,
                    Some(Field::FromDay),
                );
                field(ui, lang.t("đến ngày", "until"), &mut f.to_day, day, 100.0, Some(Field::ToDay));
                ui.checkbox(&mut f.regex, "Regex");
                if ui.button(lang.t("Xoá bộ lọc", "Clear filters")).clicked() {
                    out.push(Action::ClearFilter);
                }
            });
        });
        if self.filter != before {
            out.push(Action::FilterChanged);
        }
    }

    // ------------------------------------------------------------ middle

    fn notice_bar(&mut self, ui: &mut Ui, p: &Palette) {
        let Some(n) = &self.notice else { return };
        let (g, fg, bg) = match n.level {
            Level::Info => (glyph::INFO, p.accent, p.info_bg),
            Level::Warn => (glyph::WARNING, p.warn, p.warn_bg),
            Level::Error => (glyph::WARNING, p.error, p.error_bg),
        };
        let mut close = false;
        Frame::new().fill(bg).corner_radius(8).inner_margin(Margin::symmetric(12, 6)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(icon(g, 14.0).color(fg));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close = icon_button(ui, glyph::CLOSE, self.t("Đóng", "Close"), true).clicked();
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(Label::new(&n.text).wrap());
                    });
                });
            });
        });
        ui.add_space(4.0);
        if close {
            self.notice = None;
        }
    }

    fn tree_panel(&mut self, ui: &mut Ui, p: &Palette, out: &mut Actions) {
        let lang = self.settings.lang;
        let total = self.tree.rows().len();
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical().auto_shrink(false).show_rows(ui, TREE_ROW_H, total, |ui, range| {
            for r in &self.tree.rows()[range] {
                let w = ui.available_width();
                let (rect, resp) = ui.allocate_exact_size(vec2(w, TREE_ROW_H), Sense::click());
                let on = r.rel == self.cwd && !self.in_results;
                let bg = if on {
                    Some(p.selected)
                } else if resp.hovered() {
                    Some(p.hover)
                } else {
                    None
                };
                if let Some(bg) = bg {
                    ui.painter().rect_filled(rect.shrink2(vec2(4.0, 1.0)), 5, bg);
                }
                let x = rect.left() + 8.0 + r.depth as f32 * 14.0;
                let arrow = Rect::from_min_size(pos2(x, rect.top()), vec2(18.0, TREE_ROW_H));
                if r.can_expand {
                    let g = if r.expanded { glyph::DOWN } else { glyph::RIGHT };
                    ui.painter().text(
                        arrow.center(),
                        egui::Align2::CENTER_CENTER,
                        g,
                        egui::FontId::new(9.0, theme::icon_font()),
                        p.weak,
                    );
                }
                let at = pos2(x + 20.0, rect.center().y - 8.0);
                let icon_rect = Rect::from_min_size(at, vec2(16.0, 16.0));
                if r.depth == 0 {
                    ui.painter().text(
                        icon_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        glyph::DRIVE,
                        egui::FontId::new(15.0, theme::icon_font()),
                        p.accent,
                    );
                } else {
                    paint_icon(ui, icon_rect, self.icons.get(icons::FOLDER), glyph::FOLDER, p);
                }
                let text_rect =
                    Rect::from_min_max(pos2(x + 42.0, rect.top()), rect.max - vec2(6.0, 0.0));
                let mut child = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(text_rect)
                        .layout(Layout::left_to_right(Align::Center)),
                );
                cell(&mut child, &*r.label);

                let on_arrow =
                    resp.interact_pointer_pos().is_some_and(|q| r.can_expand && q.x < arrow.right());
                if resp.clicked() && on_arrow || resp.double_clicked() && !on_arrow {
                    out.push(Action::ToggleTree(r.rel.clone()));
                } else if resp.clicked() && !on {
                    out.push(Action::Navigate(r.rel.clone()));
                }
                resp.context_menu(|ui| {
                    export_menu(ui, lang, || vec![r.rel.clone()], false, out);
                    copy_path_button(ui, lang, &r.rel, self.volume());
                });
            }
        });
    }

    fn table_panel(&mut self, ui: &mut Ui, p: &Palette, out: &mut Actions) {
        let lang = self.settings.lang;
        if let Some(e) = &self.browse_error {
            message(ui, p, glyph::WARNING, e, "");
            return;
        }
        if self.table.view.is_empty() {
            let waiting = self.view_busy || self.search.is_some() || self.search_due.is_some();
            // Quick loads should not flash a spinner.
            let loading = self.loading_since.map(|t| t.elapsed());
            if waiting || loading.is_some() {
                if waiting || loading.is_some_and(|d| d > Duration::from_millis(200)) {
                    ui.centered_and_justified(|ui| ui.spinner());
                }
                ui.ctx().request_repaint_after(Duration::from_millis(100));
                return;
            }
            let (a, b) = if self.filter_error.is_some() {
                (
                    lang.t("Bộ lọc chưa hợp lệ", "The filter is not valid yet"),
                    lang.t("Sửa ô có chữ màu đỏ hoặc bấm Esc để xoá.", "Fix the red field, or press Esc to clear it."),
                )
            } else if self.in_results || !self.filter.is_empty() {
                (
                    lang.t("Không có kết quả", "Nothing found"),
                    lang.t("Thử từ khoá khác hoặc bỏ bớt bộ lọc.", "Try other words or fewer filters."),
                )
            } else if !self.table.rows.is_empty() {
                (
                    lang.t("Chỉ có tệp ẩn", "Only hidden files"),
                    lang.t(
                        "Bật \"Hiện tệp ẩn và tệp hệ thống\" trong Tuỳ chọn để xem.",
                        "Turn on \"Show hidden and system files\" in Options to see them.",
                    ),
                )
            } else {
                (lang.t("Thư mục trống", "Empty folder"), "")
            };
            message(ui, p, glyph::FOLDER, a, b);
            return;
        }

        let results = self.in_results;
        let mut columns = vec![Column::Name];
        if results {
            columns.push(Column::Location);
        }
        columns.extend([Column::Modified, Column::Type, Column::Size, Column::Created]);
        let title = |c| match c {
            Column::Name => lang.t("Tên", "Name"),
            Column::Location => lang.t("Vị trí", "Location"),
            Column::Modified => lang.t("Ngày sửa", "Modified"),
            Column::Type => lang.t("Loại", "Type"),
            Column::Size => lang.t("Kích thước", "Size"),
            Column::Created => lang.t("Ngày tạo", "Created"),
        };

        let mut b = TableBuilder::new(ui)
            // Search results have one more column, so they need their own widths.
            .id_salt(("files", results))
            .sense(Sense::click())
            .resizable(true)
            .auto_shrink(false)
            .cell_layout(Layout::left_to_right(Align::Center));
        for c in &columns {
            b = b.column(
                match c {
                    Column::Name => Col::remainder().at_least(180.0),
                    Column::Location => Col::initial(180.0).at_least(80.0),
                    Column::Modified | Column::Created => Col::initial(130.0).at_least(60.0),
                    Column::Type => Col::initial(if results { 110.0 } else { 140.0 }).at_least(50.0),
                    Column::Size => Col::initial(84.0).at_least(60.0),
                }
                .clip(true),
            );
        }
        if let Some(row) = self.scroll_to.take() {
            b = b.scroll_to_row(row, None);
        }
        let sort = self.table.sort;
        let table = b.header(28.0, |mut h| {
            for c in &columns {
                let (_, r) = h.col(|ui| {
                    ui.add_space(6.0);
                    cell(ui, RichText::new(title(*c)).family(bold()).size(12.5).color(p.weak));
                    if sort.column == *c {
                        let g = if sort.ascending { glyph::CHEVRON_UP } else { glyph::DOWN };
                        ui.label(icon(g, 8.0).color(p.accent));
                    }
                });
                if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    out.push(Action::Sort(*c));
                }
            }
        });

        let volume = self.volume().cloned();
        // Split borrows: rows are read while icons and the selection change.
        let Self { table: t, icons, .. } = self;
        let mut clicked = None;
        let mut right_clicked = None;
        let mut menu: Option<(egui::Response, usize)> = None;
        table.body(|body| {
            body.rows(ROW_H, t.view.len(), |mut line| {
                let pos = line.index();
                let Some((idx, row)) = t.row(pos) else { return };
                let e = &*row.entry;
                line.set_selected(t.selected.contains(&idx));
                let dim = e.is_hidden();
                let fg = if dim { p.weak } else { p.text };
                for c in &columns {
                    line.col(|ui| {
                        ui.add_space(6.0);
                        match c {
                            Column::Name => {
                                let (r, _) =
                                    ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                                let key = if e.is_dir { icons::FOLDER } else { &*e.ext };
                                let g = if e.is_dir { glyph::FOLDER } else { glyph::FILE };
                                paint_icon(ui, r, icons.get(key), g, p);
                                if e.is_link {
                                    ui.label(icon(glyph::LINK, 11.0).color(p.accent));
                                }
                                cell(ui, RichText::new(&*e.label).color(fg));
                            }
                            Column::Location => {
                                let s = row.dir.display().to_string();
                                cell(ui, RichText::new(format!("\\{s}")).color(p.weak));
                            }
                            Column::Modified => {
                                cell(ui, RichText::new(timefmt::format(e.modified, lang)).color(fg));
                            }
                            Column::Created => {
                                cell(ui, RichText::new(timefmt::format(e.created, lang)).color(fg));
                            }
                            Column::Type => {
                                let s = if e.is_link {
                                    lang.t("Liên kết", "Link").to_owned()
                                } else if e.is_dir {
                                    lang.t("Thư mục", "Folder").to_owned()
                                } else {
                                    icons
                                        .get(&e.ext)
                                        .map(|i| i.type_name.clone())
                                        .filter(|s| !s.is_empty())
                                        .unwrap_or_else(|| e.ext.to_uppercase())
                                };
                                cell(ui, RichText::new(s).color(p.weak));
                            }
                            Column::Size => {
                                if !e.is_dir {
                                    let s = timefmt::format_size(e.size);
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.add_space(10.0);
                                        cell(ui, RichText::new(s).color(fg));
                                    });
                                }
                            }
                        }
                    });
                }
                let r = line.response();
                if r.double_clicked() {
                    out.push(Action::Open(pos));
                } else if r.clicked() {
                    clicked = Some(pos);
                }
                if r.secondary_clicked() {
                    right_clicked = Some(pos);
                }
                if r.context_menu_opened() || r.secondary_clicked() {
                    menu = Some((r, pos));
                }
            });
        });
        if let Some(pos) = clicked {
            let m = self.ctx.input(|i| i.modifiers);
            self.table.click(pos, m.command, m.shift);
        }
        if let Some(pos) = right_clicked {
            self.table.right_click(pos);
        }
        if let Some((r, pos)) = menu {
            r.context_menu(|ui| self.row_menu(ui, pos, volume.as_ref(), out));
        }
    }

    fn row_menu(
        &self,
        ui: &mut Ui,
        pos: usize,
        volume: Option<&crate::vss::Volume>,
        out: &mut Actions,
    ) {
        let lang = self.settings.lang;
        let Some((_, row)) = self.table.row(pos) else { return };
        if row.entry.is_dir && ui.button(lang.t("Mở", "Open")).clicked() {
            out.push(Action::Open(pos));
        }
        if self.in_results && ui.button(lang.t("Mở thư mục chứa", "Open containing folder")).clicked()
        {
            out.push(Action::Navigate(row.dir.to_path_buf()));
        }
        // Collected on click only: with 100,000 rows selected it takes several frames' time.
        let items = || self.table.selection().map(|r| r.rel()).collect();
        export_menu(ui, lang, items, self.in_results, out);
        copy_path_button(ui, lang, &row.rel(), volume);
    }

    fn empty_panel(&mut self, ui: &mut Ui, p: &Palette, out: &mut Actions) {
        let lang = self.settings.lang;
        if !self.listed_once {
            ui.vertical_centered(|ui| {
                ui.add_space(ui.available_height() * 0.38);
                ui.spinner();
                ui.label(lang.t("Đang tìm các snapshot…", "Looking for snapshots…"));
            });
            return;
        }
        let (g, title, body) = match &self.list_error {
            Some(ListError::NeedsAdmin) => (
                glyph::SHIELD,
                lang.t("Cần quyền quản trị", "Administrator rights needed"),
                lang.t(
                    "Windows chỉ cho quản trị viên xem snapshot. Hãy đóng rồi mở lại bằng \"Run as administrator\".",
                    "Windows only lets administrators see snapshots. Close this window and use \"Run as administrator\".",
                )
                .to_owned(),
            ),
            Some(ListError::Other(e)) => (
                glyph::WARNING,
                lang.t("Không đọc được danh sách snapshot", "Could not read the snapshot list"),
                e.clone(),
            ),
            None if self.volume().is_some_and(|v| !v.snapshots.is_empty()) => (
                glyph::CALENDAR,
                lang.t("Chọn một thời điểm", "Pick a date"),
                lang.t(
                    "Chọn ngày giờ ở thanh phía trên để xem tệp tại thời điểm đó.",
                    "Use the date list above to see the files as they were then.",
                )
                .to_owned(),
            ),
            None => (
                glyph::CALENDAR,
                lang.t("Ổ này chưa có snapshot", "No snapshots on this drive"),
                lang.t(
                    "Bật System Protection hoặc lịch Shadow Copies để Windows bắt đầu lưu bản cũ.",
                    "Turn on System Protection or a Shadow Copies schedule so Windows starts keeping old versions.",
                )
                .to_owned(),
            ),
        };
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.3);
            ui.label(icon(g, 40.0).color(p.weak));
            ui.add_space(6.0);
            ui.heading(title);
            ui.set_max_width(520.0);
            ui.add(Label::new(RichText::new(body).color(p.weak)).wrap());
            ui.add_space(8.0);
            if ui.button(lang.t("Đọc lại", "Try again")).clicked() {
                out.push(Action::Refresh);
            }
            if self.list_error.is_none()
                && ui.button(lang.t("Mở System Protection", "Open System Protection")).clicked()
            {
                self.open_system_protection();
            }
        });
    }

    // ------------------------------------------------------------ bottom

    fn status_bar(&mut self, ui: &mut Ui, p: &Palette, out: &mut Actions) {
        let lang = self.settings.lang;
        ui.horizontal(|ui| {
            ui.style_mut().override_text_style = Some(egui::TextStyle::Small);
            ui.set_min_height(20.0);
            if let Some(s) = &self.search {
                ui.add(egui::Spinner::new().size(14.0));
                let g = |a: &std::sync::atomic::AtomicUsize| {
                    group_digits(a.load(Ordering::Relaxed) as u64)
                };
                ui.label(match lang {
                    Lang::Vi => format!(
                        "Đang tìm… {} kết quả, đã xem {} mục trong {} thư mục",
                        g(&s.stats.hits),
                        g(&s.stats.scanned),
                        g(&s.stats.dirs)
                    ),
                    Lang::En => format!(
                        "Searching… {} found, {} items in {} folders checked",
                        g(&s.stats.hits),
                        g(&s.stats.scanned),
                        g(&s.stats.dirs)
                    ),
                });
                if ui.small_button(lang.t("Dừng", "Stop")).clicked() {
                    out.push(Action::CancelSearch);
                }
                return;
            }
            if self.snapshot().is_none() {
                return;
            }
            let (n, all) = (self.table.view.len(), self.table.rows.len());
            let mut s = match lang {
                Lang::Vi => format!("{} mục", group_digits(n as u64)),
                Lang::En => format!("{} items", group_digits(n as u64)),
            };
            if n != all {
                s += &match lang {
                    Lang::Vi => format!(" (trong {})", group_digits(all as u64)),
                    Lang::En => format!(" (of {})", group_digits(all as u64)),
                };
            }
            ui.label(s);
            let sel = self.table.selected.len();
            if sel > 0 {
                let size = timefmt::format_size(self.table.selected_bytes());
                ui.separator();
                ui.label(match lang {
                    Lang::Vi => format!("Đã chọn {} · {size}", group_digits(sel as u64)),
                    Lang::En => format!("{} selected · {size}", group_digits(sel as u64)),
                });
            }
            match self.search_outcome {
                Some(Outcome::Truncated) => {
                    ui.separator();
                    let max = group_digits(MAX_HITS as u64);
                    ui.colored_label(p.warn, match lang {
                        Lang::Vi => format!("Chỉ hiện {max} kết quả đầu. Hãy thu hẹp điều kiện."),
                        Lang::En => format!("Showing the first {max} only. Narrow the search."),
                    });
                }
                Some(Outcome::Cancelled) => {
                    ui.separator();
                    ui.colored_label(p.warn, lang.t("Đã dừng giữa chừng", "Stopped early"));
                }
                _ => {}
            }
            if self.incomplete {
                ui.separator();
                let t = lang.t(
                    "Windows ngắt giữa chừng, danh sách có thể thiếu nhiều mục",
                    "Windows stopped early, many items may be missing",
                );
                ui.colored_label(p.error, t);
            }
            if self.unreadable > 0 {
                ui.separator();
                ui.colored_label(p.warn, match lang {
                    Lang::Vi => format!("{} mục không đọc được", self.unreadable),
                    Lang::En => format!("{} items could not be read", self.unreadable),
                });
            }
        });
    }

    fn jobs_panel(&self, ui: &mut Ui, p: &Palette, out: &mut Actions) {
        ScrollArea::vertical().max_height(170.0).auto_shrink([false, true]).show(ui, |ui| {
            for j in &self.jobs {
                card(p).inner_margin(Margin::symmetric(12, 6)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| self.job_row(ui, p, j, out));
                });
            }
        });
    }

    fn job_row(&self, ui: &mut Ui, p: &Palette, j: &super::Job, out: &mut Actions) {
        let lang = self.settings.lang;
        let (path, g) = match &j.target {
            Target::Folder(f) => (f, glyph::FOLDER),
            Target::Zip(f) => (f, glyph::ZIP),
        };
        let path = j.report.as_ref().filter(|r| r.saved).map_or(path, |r| &r.output);
        let name = path.file_name().map_or_else(
            || path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let pr = &j.progress;
        let Some(r) = &j.report else {
            ui.label(icon(g, 16.0).color(p.accent));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let stopping = pr.cancel.load(Ordering::Relaxed);
                let text = if stopping {
                    lang.t("Đang dừng…", "Stopping…")
                } else {
                    lang.t("Huỷ", "Cancel")
                };
                if ui.add_enabled(!stopping, Button::new(text)).clicked() {
                    out.push(Action::CancelJob(j.id));
                }
                let (f, ft) =
                    (pr.files_done.load(Ordering::Relaxed), pr.files_total.load(Ordering::Relaxed));
                let planning = pr.planning.load(Ordering::Relaxed);
                let detail = if planning {
                    match lang {
                        Lang::Vi => format!("Đang đếm… {} tệp", group_digits(ft)),
                        Lang::En => format!("Counting… {} files", group_digits(ft)),
                    }
                } else {
                    format!(
                        "{}/{} {} · {} / {}",
                        group_digits(f),
                        group_digits(ft),
                        lang.t("tệp", "files"),
                        timefmt::format_size(pr.bytes_done.load(Ordering::Relaxed)),
                        timefmt::format_size(pr.bytes_total.load(Ordering::Relaxed)),
                    )
                };
                ui.label(RichText::new(detail).size(12.5).color(p.weak));
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.horizontal(|ui| {
                        cell(ui, RichText::new(&name).family(bold()));
                        if j.same_volume {
                            ui.label(icon(glyph::WARNING, 12.0).color(p.warn)).on_hover_text(lang.t(
                                "Đích nằm trên chính ổ có snapshot. Ghi nhiều dữ liệu vào đây có thể khiến Windows xoá các snapshot cũ.",
                                "The destination is on the snapshotted drive itself. Writing a lot there can make Windows delete old snapshots.",
                            ));
                        }
                        let cur =
                            pr.current.lock().unwrap_or_else(PoisonError::into_inner).clone();
                        cell(ui, RichText::new(cur).size(12.0).color(p.weak));
                    });
                    ui.add(
                        ProgressBar::new(if planning { 0.0 } else { pr.fraction() })
                            .desired_height(5.0)
                            .corner_radius(CornerRadius::same(3))
                            .fill(p.accent),
                    );
                });
            });
            return;
        };

        let failed = r.count(Problem::Failed);
        let (g, color) = if r.fatal.is_some() {
            (glyph::WARNING, p.error)
        } else if r.cancelled || !r.problems.is_empty() {
            (glyph::WARNING, p.warn)
        } else {
            (glyph::OK, p.ok)
        };
        ui.label(icon(g, 16.0).color(color));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if icon_button(ui, glyph::CLOSE, lang.t("Đóng", "Close"), true).clicked() {
                out.push(Action::DismissJob(j.id));
            }
            if !r.problems.is_empty() {
                let text = match lang {
                    Lang::Vi => format!("Xem {} mục cần chú ý", r.problems.len()),
                    Lang::En => format!("Review {} items", r.problems.len()),
                };
                if ui.button(text).clicked() {
                    out.push(Action::ShowReport(j.id));
                }
            }
            if r.saved && ui.button(lang.t("Mở vị trí", "Show in Explorer")).clicked() {
                out.push(Action::ShowInExplorer(path.clone()));
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add(Label::new(RichText::new(&name).family(bold())).truncate());
                let done = match lang {
                    Lang::Vi => format!(
                        "{} tệp, {}",
                        group_digits(r.files),
                        timefmt::format_size(r.bytes)
                    ),
                    Lang::En => format!(
                        "{} files, {}",
                        group_digits(r.files),
                        timefmt::format_size(r.bytes)
                    ),
                };
                let text = if let Some(f) = &r.fatal {
                    format!("{}: {f}", lang.t("Không xuất được", "Export failed"))
                } else if r.cancelled {
                    match &j.target {
                        Target::Zip(_) => {
                            lang.t("Đã huỷ, không tạo tệp ZIP", "Cancelled, no ZIP was made")
                                .to_owned()
                        }
                        Target::Folder(_) => {
                            format!("{} {done}", lang.t("Đã huỷ sau khi xuất", "Cancelled after"))
                        }
                    }
                } else if failed > 0 {
                    match lang {
                        Lang::Vi => format!("Xong {done}. {failed} tệp bị lỗi"),
                        Lang::En => format!("Done {done}. {failed} files failed"),
                    }
                } else {
                    format!("{} {done}", lang.t("Xong", "Done"))
                };
                let color = if r.fatal.is_some() || failed > 0 { p.error } else { p.weak };
                cell(ui, RichText::new(text).color(color));
            });
        });
    }

    // ------------------------------------------------------------ dialogs

    fn conflict_dialog(&mut self, ui: &Ui, p: &Palette, out: &mut Actions) {
        let Some((req, n)) = &self.conflict else { return };
        let lang = self.settings.lang;
        let mut answer = None;
        let m = dialog(ui, "conflict").show(ui.ctx(), |ui| {
            ui.set_width(460.0);
            ui.heading(lang.t("Thư mục đích đã có tệp trùng tên", "Some names already exist"));
            ui.add_space(4.0);
            let text = match lang {
                Lang::Vi => format!("Có {n} mục trùng tên. Bạn muốn làm gì với các tệp trùng?"),
                Lang::En => format!("{n} items have the same name. What should happen to them?"),
            };
            ui.add(Label::new(RichText::new(text).color(p.weak)).wrap());
            ui.add_space(8.0);
            for (c, title, hint) in [
                (
                    Conflict::KeepBoth,
                    lang.t("Giữ cả hai", "Keep both"),
                    lang.t("Bản cũ được thêm số vào tên", "The old version gets a number"),
                ),
                (
                    Conflict::Skip,
                    lang.t("Bỏ qua tệp đã có", "Skip existing files"),
                    lang.t("Chỉ xuất tệp còn thiếu", "Export only what is missing"),
                ),
                (
                    Conflict::Overwrite,
                    lang.t("Ghi đè", "Overwrite"),
                    lang.t(
                        "Thay tệp hiện tại bằng bản trong snapshot",
                        "Replace current files with the snapshot version",
                    ),
                ),
            ] {
                ui.horizontal(|ui| {
                    if ui.add(Button::new(title).min_size(vec2(150.0, 32.0))).clicked() {
                        answer = Some(c);
                    }
                    ui.label(RichText::new(hint).color(p.weak));
                });
            }
            ui.add_space(6.0);
            ui.separator();
            ui.button(lang.t("Huỷ", "Cancel")).clicked()
        });
        if let Some(c) = answer {
            let mut req = req.clone();
            req.conflict = c;
            out.push(Action::StartJob(req));
            self.conflict = None;
        } else if m.inner || m.should_close() {
            self.conflict = None;
        }
    }

    fn report_dialog(&mut self, ui: &Ui, p: &Palette, out: &mut Actions) {
        let Some(id) = self.report_open else { return };
        let lang = self.settings.lang;
        let Some(r) = self.jobs.iter().find(|j| j.id == id).and_then(|j| j.report.as_ref()) else {
            self.report_open = None;
            return;
        };
        let m = dialog(ui, "report").show(ui.ctx(), |ui| {
            ui.set_width(720.0);
            ui.heading(lang.t("Các mục cần chú ý", "Items to review"));
            ui.add_space(4.0);
            ScrollArea::vertical().max_height(360.0).auto_shrink([false, true]).show_rows(
                ui,
                24.0,
                r.problems.len(),
                |ui, range| {
                    for (kind, path, detail) in &r.problems[range] {
                        ui.horizontal(|ui| {
                            ui.set_height(24.0);
                            let (text, color) = match kind {
                                Problem::Failed => (lang.t("Lỗi", "Failed"), p.error),
                                Problem::Link => (lang.t("Liên kết, bỏ qua", "Link, skipped"), p.warn),
                                Problem::Exists => (lang.t("Đã có, bỏ qua", "Exists, skipped"), p.weak),
                            };
                            ui.add_sized(
                                vec2(110.0, 20.0),
                                Label::new(RichText::new(text).size(12.5).color(color)),
                            );
                            let line = if detail.is_empty() {
                                path.display().to_string()
                            } else {
                                format!("{}  ({detail})", path.display())
                            };
                            cell(ui, line);
                        });
                    }
                },
            );
            ui.separator();
            if r.count(Problem::Link) > 0 {
                ui.add(
                    Label::new(
                        RichText::new(lang.t(
                            "Liên kết (junction, symlink) trỏ ra ổ đang chạy, không phải dữ liệu cũ, nên không được xuất.",
                            "Links (junctions, symlinks) point to the live drive, not to old data, so they are not exported.",
                        ))
                        .size(12.5)
                        .color(p.weak),
                    )
                    .wrap(),
                );
            }
            ui.horizontal(|ui| {
                if ui.button(lang.t("Lưu báo cáo…", "Save report…")).clicked() {
                    out.push(Action::SaveReport(id));
                }
                ui.button(lang.t("Đóng", "Close")).clicked()
            })
            .inner
        });
        if m.inner || m.should_close() {
            self.report_open = None;
        }
    }

    fn close_dialog(&mut self, ui: &Ui, p: &Palette) {
        if !self.confirm_close {
            return;
        }
        let lang = self.settings.lang;
        let mut stop = false;
        let m = dialog(ui, "closing").show(ui.ctx(), |ui| {
            ui.set_width(430.0);
            ui.heading(lang.t("Đang xuất dở", "An export is still running"));
            ui.add(
                Label::new(
                    RichText::new(lang.t(
                        "Đóng bây giờ sẽ huỷ việc xuất. Tệp ZIP chưa xong sẽ không được tạo; tệp đã xuất ra thư mục thì vẫn còn.",
                        "Closing now cancels it. An unfinished ZIP will not be created; files already exported to a folder stay.",
                    ))
                    .color(p.weak),
                )
                .wrap(),
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let go_on = ui.button(lang.t("Tiếp tục xuất", "Keep exporting")).clicked();
                stop = ui.button(lang.t("Huỷ và đóng", "Cancel and close")).clicked();
                go_on
            })
            .inner
        });
        if stop {
            self.cancel_and_close();
        } else if m.inner || m.should_close() {
            self.confirm_close = false;
        }
    }

    fn about_dialog(&mut self, ui: &Ui, p: &Palette) {
        if !self.about_open {
            return;
        }
        let lang = self.settings.lang;
        let m = dialog(ui, "about").show(ui.ctx(), |ui| {
            ui.set_width(430.0);
            ui.heading(format!("ShadowBrowser {}", env!("CARGO_PKG_VERSION")));
            ui.add(
                Label::new(
                    RichText::new(lang.t(
                        "Xem, tìm và lấy lại tệp từ snapshot (Volume Shadow Copy) của Windows. Chương trình chỉ đọc snapshot, không sửa và không xoá.",
                        "Browse, search and recover files from Windows snapshots (Volume Shadow Copy). It only reads snapshots; it never changes or deletes them.",
                    ))
                    .color(p.weak),
                )
                .wrap(),
            );
            ui.add_space(6.0);
            egui::Grid::new("keys").num_columns(2).spacing(vec2(18.0, 5.0)).show(ui, |ui| {
                for (k, vi, en) in [
                    ("Ctrl+F", "Tới ô tìm", "Go to search"),
                    ("Ctrl+A", "Chọn hết", "Select all"),
                    ("Enter", "Mở thư mục", "Open folder"),
                    ("Backspace", "Thư mục cha", "Parent folder"),
                    ("Alt+← / Alt+→", "Lùi / tiến", "Back / forward"),
                    ("F5", "Đọc lại", "Refresh"),
                    ("Esc", "Xoá bộ lọc", "Clear the filter"),
                ] {
                    ui.label(RichText::new(k).family(bold()));
                    ui.label(lang.t(vi, en));
                    ui.end_row();
                }
            });
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!("Log: {}", crate::logging::path().display()))
                    .size(12.0)
                    .color(p.weak),
            );
            ui.button(lang.t("Đóng", "Close")).clicked()
        });
        if m.inner || m.should_close() {
            self.about_open = false;
        }
    }
}

fn dialog(ui: &Ui, id: &str) -> egui::Modal {
    egui::Modal::new(egui::Id::unique(id)).frame(Frame::window(ui.style()).inner_margin(18))
}

fn card(p: &Palette) -> Frame {
    Frame::new()
        .fill(p.surface)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(8)
        .inner_margin(Margin::same(4))
}

fn message(ui: &mut Ui, p: &Palette, g: &str, title: &str, body: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space(ui.available_height() * 0.32);
        ui.label(icon(g, 34.0).color(p.weak));
        ui.add_space(4.0);
        ui.label(RichText::new(title).family(bold()).size(15.0));
        if !body.is_empty() {
            ui.label(RichText::new(body).color(p.weak));
        }
    });
}

fn paint_icon(ui: &Ui, r: Rect, i: Option<&icons::Icon>, fallback: &str, p: &Palette) {
    match i.and_then(|i| i.texture.as_ref()) {
        Some(t) => {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            ui.painter().image(t.id(), r, uv, Color32::WHITE);
        }
        None => {
            ui.painter().text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                fallback,
                egui::FontId::new(14.0, theme::icon_font()),
                p.weak,
            );
        }
    }
}

fn export_menu(
    ui: &mut Ui,
    lang: Lang,
    items: impl Fn() -> Vec<PathBuf>,
    keep: bool,
    out: &mut Actions,
) {
    for (zip, text) in [
        (true, lang.t("Xuất ZIP…", "Export ZIP…")),
        (false, lang.t("Xuất ra thư mục…", "Export to folder…")),
    ] {
        if ui.button(text).clicked() {
            out.push(Action::Export { zip, items: items(), keep_paths: keep });
        }
    }
}

/// Copies the path of the live file, which is what people paste elsewhere.
fn copy_path_button(ui: &mut Ui, lang: Lang, rel: &Path, volume: Option<&crate::vss::Volume>) {
    if ui.button(lang.t("Chép đường dẫn gốc", "Copy original path")).clicked() {
        let mount = volume.and_then(|v| v.mounts.first().cloned()).unwrap_or_default();
        ui.ctx().copy_text(mount.join(rel).display().to_string());
    }
}
