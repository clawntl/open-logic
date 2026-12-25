//! The graph: signals, the results above them, markers, and the whole capture in a strip below.
//! It is laid out like Saleae Logic 2: names at the left, time at the top, one lane for each channel.

use super::{analysers, App, Panel, RangeMeas};
use crate::capture::{Capture, TriggerKind};
use crate::look;
use crate::session::{Mode, State};
use crate::{format, ink};
use eframe::egui::{self, pos2, vec2, Align2, Color32, CornerRadius, Pos2, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo};
use tidy_ui::theme::{regular, semibold};
use tidy_ui::{size, Theme};

/// Width of the column with the names.
const NAMES: f32 = 150.0;
const RULER: f32 = 34.0;
const OVERVIEW: f32 = 34.0;

impl App {
    pub(super) fn graph(&mut self, ui: &mut Ui) {
        let t = Theme::of(ui.ctx());
        let whole = ui.available_rect_before_wrap();
        ui.allocate_rect(whole, Sense::hover());
        let full = whole.with_max_y(whole.bottom() - OVERVIEW - 8.0);
        let painter = ui.painter_at(whole);
        painter.rect_filled(full, size::GROOVE_RADIUS, t.groove);
        let shared = self.runner.shared.clone();
        let g = shared.lock().unwrap();
        let cap = &g.capture;
        let rate = cap.sample_rate;
        let wave_left = full.left() + NAMES;
        let wave_w = (full.right() - wave_left).max(10.0);
        self.clamp_view(rate, wave_w);
        if self.follow_live && !cap.is_empty() {
            let end = cap.seconds(cap.end as f64);
            self.view_start = end - self.view_span * 0.95;
        }
        let (v0, span) = (self.view_start, self.view_span);
        let to_x = |t: f64| wave_left + ((t - v0) / span * wave_w as f64) as f32;
        let to_t = |x: f32| v0 + (x - wave_left) as f64 / wave_w as f64 * span;
        let reference = cap.seconds(cap.trigger.unwrap_or(cap.start) as f64);

        let visible: Vec<usize> = (0..cap.num_channels()).filter(|&c| !self.hidden.get(c).copied().unwrap_or(false)).collect();
        let lanes = Rect::from_min_max(pos2(full.left(), full.top() + RULER), full.max);
        let row_h = if visible.is_empty() { 0.0 } else { (lanes.height() / visible.len() as f32).clamp(28.0, 100.0) };
        let rows: Vec<(usize, Rect)> = visible
            .iter()
            .enumerate()
            .map(|(i, &ch)| (ch, Rect::from_min_size(lanes.min + vec2(0.0, i as f32 * row_h), vec2(lanes.width(), row_h))))
            .collect();
        let wave_rect = lanes.with_min_x(wave_left);

        // Moving, zooming, measuring.
        let resp = ui.interact(full.with_min_x(wave_left), ui.scope_id().with("wave"), Sense::click_and_drag());
        resp.widget_info(|| WidgetInfo::labeled(Role::Canvas, true, "Signals"));
        let hover = resp.hover_pos();
        if resp.hovered() {
            let (scroll, zoom_delta, shift) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.modifiers.shift));
            if let Some(p) = hover {
                let at = to_t(p.x);
                if scroll.y != 0.0 && !shift {
                    self.zoom_at(at, (-(scroll.y as f64) / 200.0).exp(), rate);
                } else if scroll.x != 0.0 || (shift && scroll.y != 0.0) {
                    let dx = if scroll.x != 0.0 { scroll.x } else { scroll.y };
                    self.view_start -= dx as f64 / wave_w as f64 * self.view_span;
                    self.follow_live = false;
                }
                if zoom_delta != 1.0 {
                    self.zoom_at(at, 1.0 / zoom_delta as f64, rate);
                }
            }
        }
        let shift = ui.input(|i| i.modifiers.shift);
        if resp.drag_started() && shift {
            self.drag_range = resp.interact_pointer_pos().map(|p| to_t(p.x));
        }
        if resp.dragged() && self.drag_range.is_none() {
            self.view_start -= resp.drag_delta().x as f64 / wave_w as f64 * self.view_span;
            self.follow_live = false;
        }
        if resp.drag_stopped() {
            if let (Some(a), Some(p)) = (self.drag_range.take(), resp.interact_pointer_pos()) {
                let b = to_t(p.x);
                if (to_x(b) - to_x(a)).abs() > 3.0 {
                    self.ranges.push(RangeMeas { a, b, colour: self.ranges.len() });
                    self.show_panel(Panel::Measure);
                }
            }
        }
        if resp.clicked() {
            if let (Some(i), Some(p)) = (self.placing_marker, resp.interact_pointer_pos()) {
                self.markers[i] = Some(snap(cap, &rows, p, to_t(p.x), to_x));
                self.placing_marker = if i == 0 { Some(1) } else { None };
                if i == 1 {
                    self.show_panel(Panel::Measure);
                }
            }
        }
        // where the menu was opened, not where its entry is
        let place = ui.scope_id().with("menu-at");
        if let Some(p) = resp.interact_pointer_pos().filter(|_| resp.secondary_clicked()) {
            ui.data_mut(|d| d.insert_temp(place, to_t(p.x)));
        }
        let mut want_fit = false;
        egui::Popup::context_menu(&resp).frame(look::menu_frame(ui.ctx())).width(230.0).show(|ui| {
            ui.set_width(230.0);
            let at: f64 = ui.data(|d| d.get_temp(place)).unwrap_or(v0 + span / 2.0);
            let picked = ["Place A1 here", "Place A2 here", "Show the whole capture", "Remove markers and ranges"].iter().position(|name| look::menu_item(ui, true, name));
            match picked {
                Some(i @ (0 | 1)) => self.markers[i] = Some(at),
                Some(2) => want_fit = true,
                Some(_) => {
                    self.markers = [None, None];
                    self.ranges.clear();
                }
                None => return,
            }
            ui.close();
        });

        // The column with the names, raised out of the graph.
        let corners = CornerRadius { nw: size::GROOVE_RADIUS, sw: size::GROOVE_RADIUS, ne: 0, se: 0 };
        painter.rect_filled(full.with_max_x(wave_left), corners, t.card);
        painter.vline(wave_left, full.y_range(), Stroke::new(1.0, t.border));

        // Time.
        let ruler = Rect::from_min_max(pos2(wave_left, full.top()), pos2(full.right(), lanes.top()));
        painter.hline(full.x_range(), ruler.bottom(), Stroke::new(1.0, t.border));
        let step = format::nice_step(span / (wave_w as f64 / 110.0));
        let first = ((v0 - reference) / step).floor() as i64;
        let wave_painter = ui.painter_at(full.with_min_x(wave_left + 1.0));
        let faint = Stroke::new(1.0, t.rule.gamma_multiply(0.55));
        for k in first..first + (span / step) as i64 + 2 {
            let at = reference + k as f64 * step;
            let x = to_x(at);
            wave_painter.vline(x, ruler.bottom()..=full.bottom(), faint);
            wave_painter.vline(x, (ruler.bottom() - 8.0)..=ruler.bottom(), Stroke::new(1.0, t.dim));
            for m in 1..5 {
                let xm = to_x(at + step * m as f64 / 5.0);
                wave_painter.vline(xm, (ruler.bottom() - 4.0)..=ruler.bottom(), Stroke::new(1.0, t.border));
            }
            wave_painter.text(pos2(x + 4.0, ruler.top() + 6.0), Align2::LEFT_TOP, tick(k, step), regular(size::SMALL), t.dim);
        }
        painter.text(pos2(full.left() + 12.0, ruler.center().y), Align2::LEFT_CENTER, format!("{} per line", format::time(step)), regular(size::SMALL), t.dim);

        // The channels.
        let s0 = (v0 * rate as f64).floor().max(cap.start as f64) as u64;
        let s1 = ((v0 + span) * rate as f64).ceil().min(cap.end as f64).max(s0 as f64) as u64;
        for &(ch, r) in &rows {
            if r.top() > full.bottom() {
                break;
            }
            let r = r.intersect(full);
            painter.hline(full.x_range(), r.bottom(), Stroke::new(1.0, t.rule));
            self.name_plate(ui, &painter, ch, r.with_max_x(wave_left), cap.trigger.is_some());
            let col = ink::channel(&t, ch);
            let mut top = r.top() + 9.0;
            // Results: a strip above the signal for each analyser that has any here.
            for a in &self.analysers {
                let found = a.results();
                if !a.on_graph || top + analysers::STRIP + 10.0 > r.bottom() - 8.0 || ch > 63 || found.channels >> ch & 1 == 0 {
                    continue;
                }
                let strip = Rect::from_min_max(pos2(wave_left, top - 4.0), pos2(full.right(), top - 4.0 + analysers::STRIP));
                analysers::draw_frames(&wave_painter, &t, &found.frames, a.display, ch, cap, (s0, s1), strip, &to_x);
                top += analysers::STRIP;
            }
            let bottom = r.bottom() - 9.0;
            if !cap.is_empty() && s1 > s0 {
                draw_digital(&wave_painter, cap, ch, (s0, s1), (wave_left, wave_w), (v0, span), (top, bottom), col, t.dim);
            }
            if let Some(p) = hover.filter(|p| r.contains(*p) && !cap.is_empty() && self.drag_range.is_none()) {
                let s = (to_t(p.x) * rate as f64).max(0.0) as u64;
                if s >= cap.start && s < cap.end {
                    pulse_readout(&wave_painter, &t, cap, ch, s, top, bottom, &to_x);
                }
            }
        }

        // Ranges.
        let mut all_ranges: Vec<(f64, f64, usize)> = self.ranges.iter().map(|m| (m.a, m.b, m.colour)).collect();
        if let (Some(a), Some(p)) = (self.drag_range, hover) {
            all_ranges.push((a, to_t(p.x), self.ranges.len()));
        }
        for (a, b, c) in all_ranges {
            let (x0, x1) = (to_x(a.min(b)), to_x(a.max(b)));
            let colour = ink::range(c);
            wave_painter.rect_filled(Rect::from_x_y_ranges(x0..=x1, wave_rect.y_range()), 0, colour.gamma_multiply(0.18));
            for x in [x0, x1] {
                wave_painter.vline(x, wave_rect.y_range(), Stroke::new(1.0, colour));
            }
            flag(&wave_painter, &t, pos2((x0 + x1) / 2.0, wave_rect.top() + 13.0), &format::time((b - a).abs()), colour);
        }
        // Markers.
        for (i, at) in self.markers.iter().enumerate() {
            let Some(at) = at else { continue };
            let x = to_x(*at);
            let colour = if i == 0 { t.primary } else { ink::range(0) };
            wave_painter.vline(x, ruler.top()..=full.bottom(), Stroke::new(1.5, colour));
            flag(&wave_painter, &t, pos2(x, ruler.bottom() - 9.0), ["A1", "A2"][i], colour);
        }
        if let [Some(a), Some(b)] = self.markers {
            let (x0, x1) = (to_x(a.min(b)), to_x(a.max(b)));
            let y = ruler.bottom() + 12.0;
            wave_painter.hline(x0..=x1, y, Stroke::new(1.0, t.text));
            flag(&wave_painter, &t, pos2((x0 + x1) / 2.0, y), &format::time((b - a).abs()), t.plate);
        }
        // Where the pointer is.
        if let Some(p) = hover {
            if self.drag_range.is_none() {
                wave_painter.vline(p.x, ruler.bottom()..=full.bottom(), Stroke::new(1.0, t.dim.gamma_multiply(0.5)));
                flag(&wave_painter, &t, pos2(p.x, ruler.bottom() - 9.0), &format::moment(to_t(p.x) - reference), t.plate);
            }
            if self.placing_marker.is_some() {
                ui.set_cursor_icon(egui::CursorIcon::Crosshair);
            }
        }
        let say = |text: &str, ink: Color32| {
            // over the lines between the channels
            let galley = painter.layout_no_wrap(text.into(), regular(size::TITLE), ink);
            let plate = Rect::from_center_size(wave_rect.center(), galley.size() + vec2(24.0, 12.0));
            painter.rect_filled(plate, size::RADIUS, t.groove);
            painter.galley(plate.min + vec2(12.0, 6.0), galley, ink);
        };
        if rows.is_empty() {
            say("All channels are hidden", t.dim);
        } else if cap.is_empty() && !self.runner.is_running() {
            say("Press Start, or Space, to capture", t.dim);
        }
        if let State::Running { waiting_for_trigger: true } = g.state {
            painter.text(wave_rect.center_top() + vec2(0.0, 30.0), Align2::CENTER_CENTER, "Waiting for the trigger", semibold(size::TITLE), t.warning);
        }
        self.overview(ui, whole.with_min_y(whole.bottom() - OVERVIEW), cap, &visible);
        drop(g);
        if want_fit {
            self.zoom_fit();
        }
    }

    /// A channel's number and name. A click opens what can be done with it.
    fn name_plate(&mut self, ui: &mut Ui, painter: &egui::Painter, ch: usize, r: Rect, triggered: bool) {
        let t = Theme::of(ui.ctx());
        let plate = r.shrink2(vec2(5.0, 4.0));
        let resp = ui.interact(plate, ui.scope_id().with(("channel", ch)), Sense::click());
        if resp.hovered() || resp.has_focus() || egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp)) {
            painter.rect_filled(plate, size::RADIUS, t.control.gamma_multiply(0.5));
            ui.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let tag = Rect::from_center_size(pos2(plate.left() + 17.0, plate.center().y), vec2(22.0, 22.0));
        painter.rect_filled(tag, 5.0, ink::tag(ch));
        painter.text(tag.center(), Align2::CENTER_CENTER, (ch + self.first_ch).to_string(), semibold(size::BODY), ink::on_tag());
        let waits = matches!(self.mode(), Mode::Trigger { ch: c, .. } if c == ch);
        let end = if waits { plate.right() - 22.0 } else { plate.right() - 4.0 };
        let mut job = egui::text::LayoutJob::simple_singleline(self.names[ch].clone(), regular(size::BODY), t.text);
        job.wrap = egui::text::TextWrapping::truncate_at_width(end - tag.right() - 9.0);
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        painter.galley(pos2(tag.right() + 9.0, plate.center().y - galley.size().y / 2.0), galley, t.text);
        if waits {
            let colour = if triggered { t.warning } else { t.dim };
            edge(painter, pos2(plate.right() - 13.0, plate.center().y), self.trig_kind, colour);
        }
        let name = self.names[ch].clone();
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
        self.channel_menu(ch, &resp);
    }

    fn channel_menu(&mut self, ch: usize, resp: &Response) {
        let busy = self.runner.is_running() || self.opening.is_some();
        let popup = egui::Popup::menu(resp).frame(look::menu_frame(&resp.ctx)).align(egui::RectAlign::RIGHT_START).gap(6.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).width(230.0);
        popup.show(|ui| {
            ui.set_width(230.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            let field = tidy_ui::text_field(ui, &mut self.names[ch], "Name", 214.0);
            if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                ui.close();
            }
            tidy_ui::group(ui, "Wait for this channel to be");
            ui.add_enabled_ui(!busy, |ui| {
                for kind in TriggerKind::ALL {
                    let on = self.mode_idx == 2 && self.trig_ch == ch && self.trig_kind == kind;
                    if tidy_ui::list_row(ui, tidy_ui::Row { name: kind.label(), selected: on, ..Default::default() }).clicked() {
                        if on {
                            self.mode_idx = 0;
                        } else {
                            (self.mode_idx, self.trig_ch, self.trig_kind) = (2, ch, kind);
                        }
                        ui.close();
                    }
                }
            });
            ui.add_space(4.0);
            tidy_ui::rule(ui);
            if look::menu_item(ui, true, "Hide it") {
                self.hidden[ch] = true;
                ui.close();
            }
            if look::menu_item(ui, self.hidden.iter().any(|h| *h), "Show all channels") {
                self.hidden.iter_mut().for_each(|h| *h = false);
                ui.close();
            }
        });
    }

    /// The whole capture, with the part that the graph shows. A click or a drag moves there.
    fn overview(&mut self, ui: &mut Ui, r: Rect, cap: &Capture, visible: &[usize]) {
        let t = Theme::of(ui.ctx());
        let p = ui.painter_at(r);
        p.rect_filled(r, size::GROOVE_RADIUS, t.groove);
        let resp = ui.interact(r, ui.scope_id().with("overview"), Sense::click_and_drag());
        resp.widget_info(|| WidgetInfo::labeled(Role::ScrollBar, true, "The whole capture"));
        if cap.is_empty() {
            return;
        }
        let inside = r.shrink2(vec2(8.0, 5.0));
        let (start, samples) = (cap.start as f64, (cap.end - cap.start) as f64);
        let rate = cap.sample_rate as f64;
        if let Some(at) = resp.interact_pointer_pos().filter(|_| resp.dragged() || resp.clicked()) {
            let part = f64::from((at.x - inside.left()) / inside.width()).clamp(0.0, 1.0);
            self.view_start = (start + part * samples) / rate - self.view_span / 2.0;
            self.follow_live = false;
        }
        let x = |s: f64| inside.left() + ((s - start) / samples) as f32 * inside.width();
        let (a, b) = (x(self.view_start * rate).max(inside.left()), x((self.view_start + self.view_span) * rate).min(inside.right()));
        if b > a - 3.0 {
            let middle = (a + b) / 2.0;
            let shown = Rect::from_x_y_ranges(a.min(middle - 3.0)..=b.max(middle + 3.0), r.shrink2(vec2(0.0, 3.0)).y_range());
            p.rect_filled(shown, 5.0, t.plate);
            p.rect_stroke(shown, 5.0, Stroke::new(1.0, t.accent.gamma_multiply(0.8)), StrokeKind::Inside);
        }
        // How much happens where: a short line for each channel, brighter with more edges.
        let columns = (inside.width() / 2.0) as usize;
        let high = inside.height() / visible.len().max(1) as f32;
        for (row, &ch) in visible.iter().enumerate() {
            let colour = ink::channel(&t, ch);
            let y = inside.top() + (row as f32 + 0.5) * high;
            let at = |c: usize| cap.start + (c as f64 / columns as f64 * samples) as u64;
            let mut from = None;
            for c in 0..=columns {
                let busy = c < columns && !cap.edges_in(ch, at(c), at(c + 1)).is_empty();
                match (busy, from) {
                    (true, None) => from = Some(c),
                    (false, Some(f)) => {
                        let left = inside.left() + f as f32 * 2.0;
                        let part = Rect::from_x_y_ranges(left..=inside.left() + c as f32 * 2.0, y - high * 0.22..=y + high * 0.22);
                        p.rect_filled(part, 0, colour.gamma_multiply(0.6));
                        from = None;
                    }
                    _ => {}
                }
            }
        }
        if resp.hovered() {
            ui.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
    }
}

/// How far a line of the ruler is from the start of the capture, or from the trigger.
fn tick(k: i64, step: f64) -> String {
    let at = k as f64 * step;
    if k == 0 {
        return "0 s".into();
    }
    // Zoomed in far from the start, neighbours differ in their last digits.
    let (scale, unit) = match at.abs() {
        a if a >= 1.0 => (1.0, "s"),
        a if a >= 1e-3 => (1e3, "ms"),
        a if a >= 1e-6 => (1e6, "\u{b5}s"),
        _ => (1e9, "ns"),
    };
    let digits = (-(step * scale).log10().floor()).clamp(0.0, 9.0) as usize;
    format!("{:+.digits$} {unit}", at * scale)
}

/// A word on a small plate, in the middle of a line.
fn flag(p: &egui::Painter, t: &Theme, middle: Pos2, text: &str, fill: Color32) {
    let ink = look::readable(t, fill);
    let galley = p.layout_no_wrap(text.into(), semibold(size::SMALL), ink);
    let plate = Rect::from_center_size(middle, galley.size() + vec2(12.0, 4.0));
    p.rect_filled(plate, 5.0, fill);
    p.galley(plate.min + vec2(6.0, 2.0), galley, ink);
}

/// The kind of a trigger as a small picture.
fn edge(p: &egui::Painter, c: Pos2, kind: TriggerKind, ink: Color32) {
    let line = Stroke::new(1.6, ink);
    let at = |x: f32, y: f32| c + vec2(x, y);
    let points = match kind {
        TriggerKind::Rising => vec![at(-6.0, 5.0), at(0.0, 5.0), at(0.0, -5.0), at(6.0, -5.0)],
        TriggerKind::Falling => vec![at(-6.0, -5.0), at(0.0, -5.0), at(0.0, 5.0), at(6.0, 5.0)],
        TriggerKind::High => vec![at(-6.0, -4.0), at(6.0, -4.0)],
        TriggerKind::Low => vec![at(-6.0, 4.0), at(6.0, 4.0)],
    };
    p.line(points, line);
}

/// Snap a marker to the nearest edge of the channel under the pointer (within 8 px).
fn snap(cap: &Capture, rows: &[(usize, Rect)], p: Pos2, t: f64, to_x: impl Fn(f64) -> f32) -> f64 {
    let rate = cap.sample_rate as f64;
    if let Some(&(ch, _)) = rows.iter().find(|r| r.1.contains(p)) {
        let s = (t * rate).max(0.0) as u64;
        let cands = [cap.prev_edge(ch, s), cap.next_edge(ch, s)];
        let best = cands.iter().flatten().map(|&e| e as f64 / rate).min_by(|a, b| (to_x(*a) - p.x).abs().total_cmp(&(to_x(*b) - p.x).abs()));
        if let Some(b) = best {
            if (to_x(b) - p.x).abs() <= 8.0 {
                return b;
            }
        }
    }
    t
}

#[allow(clippy::too_many_arguments)]
fn draw_digital(p: &egui::Painter, cap: &Capture, ch: usize, (s0, s1): (u64, u64), (left, w): (f32, f32), (v0, span): (f64, f64), (top, bot): (f32, f32), col: Color32, end: Color32) {
    let rate = cap.sample_rate as f64;
    let to_x = |s: u64| left + ((s as f64 / rate - v0) / span * w as f64) as f32;
    let y = |lvl: bool| if lvl { top } else { bot };
    let edges = cap.edges_in(ch, s0 + 1, s1);
    let stroke = Stroke::new(1.5, col);
    let x_start = to_x(s0).max(left - 2.0);
    let x_end = to_x(s1);
    let mut level = cap.level_at(ch, s0);
    if edges.len() as f32 <= w * 1.5 {
        let mut pts = vec![pos2(x_start, y(level))];
        for &e in edges {
            let x = to_x(e);
            pts.push(pos2(x, y(level)));
            level = !level;
            pts.push(pos2(x, y(level)));
        }
        pts.push(pos2(x_end, y(level)));
        p.add(egui::Shape::line(pts, stroke));
    } else {
        // Many edges per pixel: a band where the signal toggles, paler than the lines.
        let band = |from: f32, to: f32| {
            p.rect_filled(Rect::from_x_y_ranges(from..=to, top..=bot), 0, col.gamma_multiply(0.34));
            p.hline(from..=to, top, stroke);
            p.hline(from..=to, bot, stroke);
        };
        let mut busy = None;
        let mut k = 0usize;
        let mut x = x_start;
        let mut flat_start = x_start;
        while x < x_end {
            let nx = x + 1.0;
            let sb = ((v0 + (nx - left) as f64 / w as f64 * span) * rate) as u64;
            let k0 = k;
            while k < edges.len() && edges[k] < sb {
                k += 1;
            }
            if k > k0 {
                if x > flat_start {
                    p.hline(flat_start..=x, y(level), stroke);
                }
                busy.get_or_insert(x);
                if (k - k0) % 2 == 1 {
                    level = !level;
                }
                flat_start = nx;
            } else if let Some(from) = busy.take() {
                band(from, x);
            }
            x = nx;
        }
        if let Some(from) = busy {
            band(from, x_end);
        }
        if x_end > flat_start {
            p.hline(flat_start..=x_end, y(level), stroke);
        }
    }
    if s1 >= cap.end && x_end < left + w {
        p.vline(x_end, top..=bot, Stroke::new(1.0, end));
    }
}

/// Width / period / frequency / duty of the pulse under the pointer.
#[allow(clippy::too_many_arguments)]
fn pulse_readout(p: &egui::Painter, t: &Theme, cap: &Capture, ch: usize, s: u64, top: f32, bot: f32, to_x: &impl Fn(f64) -> f32) {
    let rate = cap.sample_rate as f64;
    let (Some(a), Some(b)) = (cap.prev_edge(ch, s), cap.next_edge(ch, s)) else { return };
    if b >= cap.end {
        return;
    }
    let width = (b - a) as f64 / rate;
    let level = cap.level_at(ch, s);
    let mut text = format::time(width);
    if let Some(c) = cap.next_edge(ch, b) {
        if c < cap.end {
            let period = (c - a) as f64 / rate;
            let high = if level { width } else { period - width };
            text += &format!("    period {}    {}    {:.1} % high", format::time(period), format::freq(1.0 / period), high / period * 100.0);
        }
    }
    let (xa, xb) = (to_x(a as f64 / rate), to_x(b as f64 / rate));
    let yy = (top + bot) / 2.0;
    let stroke = Stroke::new(1.0, t.text);
    if xb - xa > 8.0 {
        p.line_segment([pos2(xa, yy), pos2(xb, yy)], stroke);
        p.line_segment([pos2(xa, yy), pos2(xa + 4.0, yy - 3.0)], stroke);
        p.line_segment([pos2(xa, yy), pos2(xa + 4.0, yy + 3.0)], stroke);
        p.line_segment([pos2(xb, yy), pos2(xb - 4.0, yy - 3.0)], stroke);
        p.line_segment([pos2(xb, yy), pos2(xb - 4.0, yy + 3.0)], stroke);
    }
    let galley = p.layout_no_wrap(text, regular(size::SMALL + 0.5), t.text);
    let wide = galley.size() + vec2(16.0, 8.0);
    let clip = p.clip_rect().shrink(4.0);
    let left = ((xa + xb) / 2.0 - wide.x / 2.0).min(clip.right() - wide.x).max(clip.left());
    let plate = Rect::from_min_size(pos2(left, yy - wide.y - 5.0), wide);
    p.add(t.plate_shadow().as_shape(plate, 6.0));
    p.rect_filled(plate, 6.0, t.plate);
    p.galley(plate.min + vec2(8.0, 4.0), galley, t.text);
}

#[cfg(test)]
mod tests {
    use super::tick;

    #[test]
    fn neighbours_differ() {
        assert_eq!((tick(0, 1e-4), tick(1, 1e-4), tick(-2, 1e-4)), ("0 s".into(), "+100 \u{b5}s".into(), "-200 \u{b5}s".into()));
        // 1.02 s into it, in steps of 100 us
        assert_eq!((tick(10_200, 1e-4), tick(10_201, 1e-4)), ("+1.0200 s".into(), "+1.0201 s".into()));
        assert_eq!(tick(15, 0.1), "+1.5 s");
    }
}
