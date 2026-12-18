use egui::{
    Align, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame, Layout,
    Pos2, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, Visuals,
};

use crate::model::config::ZoneFlowConfig;

/// Unified Windows 11 Fluent-inspired palette tokens for both Dark and Light themes.
#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub bg_canvas: Color32,
    pub bg_sidebar: Color32,
    pub bg_card: Color32,
    pub bg_subtle: Color32,
    pub border: Color32,
    pub divider: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub accent_text: Color32,
    pub accent_soft: Color32,
    pub success: Color32,
    pub warning: Color32,
}

impl Palette {
    pub fn from_config(cfg: &ZoneFlowConfig, dark: bool) -> Self {
        let (r, g, b) = cfg.appearance.highlight_rgb();
        let accent = Color32::from_rgb(r, g, b);
        let accent_text = if dark {
            Color32::from_rgb(
                r.saturating_add(24),
                g.saturating_add(20),
                b.saturating_add(16),
            )
        } else {
            Color32::from_rgb(
                ((r as f32) * 0.62) as u8,
                ((g as f32) * 0.64) as u8,
                ((b as f32) * 0.72) as u8,
            )
        };

        if dark {
            Self {
                dark: true,
                bg_canvas: Color32::from_rgb(15, 19, 28),
                bg_sidebar: Color32::from_rgb(11, 15, 22),
                bg_card: Color32::from_rgb(22, 27, 39),
                bg_subtle: Color32::from_rgb(30, 37, 52),
                border: Color32::from_rgb(41, 50, 70),
                divider: Color32::from_rgb(34, 42, 59),
                text_primary: Color32::from_rgb(241, 245, 252),
                text_secondary: Color32::from_rgb(168, 180, 202),
                text_muted: Color32::from_rgb(116, 129, 154),
                accent,
                accent_text,
                accent_soft: Color32::from_rgba_unmultiplied(r, g, b, 34),
                success: Color32::from_rgb(52, 211, 153),
                warning: Color32::from_rgb(251, 191, 36),
            }
        } else {
            Self {
                dark: false,
                bg_canvas: Color32::from_rgb(245, 247, 251),
                bg_sidebar: Color32::from_rgb(238, 242, 248),
                bg_card: Color32::from_rgb(255, 255, 255),
                bg_subtle: Color32::from_rgb(236, 240, 247),
                border: Color32::from_rgb(222, 228, 239),
                divider: Color32::from_rgb(233, 238, 246),
                text_primary: Color32::from_rgb(18, 24, 38),
                text_secondary: Color32::from_rgb(82, 95, 118),
                text_muted: Color32::from_rgb(126, 139, 163),
                accent,
                accent_text,
                accent_soft: Color32::from_rgba_unmultiplied(r, g, b, 28),
                success: Color32::from_rgb(16, 185, 129),
                warning: Color32::from_rgb(217, 119, 6),
            }
        }
    }
}

/// Loads native Windows 11 `Segoe UI` into egui's proportional font stack when available
/// (gracefully falls back to built-in default font), giving native Windows typography at 0 binary cost.
pub fn configure_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let candidates = [
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\SegUIVar.ttf",
    ];
    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert("segoe_ui".into(), FontData::from_owned(bytes).into());
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, "segoe_ui".into());
            break;
        }
    }
    ctx.set_fonts(fonts);
}

/// Applies spacious, modern Windows 11 styling across all egui widgets (both Dark & Light themes).
pub fn apply_fluent_style(ctx: &egui::Context, p: Palette) {
    let target_theme = if p.dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    ctx.set_theme(target_theme);

    let mut style = (*ctx.style_of(target_theme)).clone();
    style.spacing.item_spacing = Vec2::new(10.0, 10.0);
    style.spacing.button_padding = Vec2::new(13.0, 6.0);
    style.spacing.interact_size = Vec2::new(40.0, 30.0);
    style.spacing.slider_width = 148.0;
    style.spacing.combo_height = 240.0;
    style.spacing.scroll.bar_width = 6.0;

    let mut visuals = if p.dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    visuals.dark_mode = p.dark;
    visuals.override_text_color = Some(p.text_primary);
    visuals.panel_fill = p.bg_canvas;
    visuals.window_fill = p.bg_card;
    visuals.extreme_bg_color = if p.dark {
        Color32::from_rgb(13, 17, 26)
    } else {
        Color32::from_rgb(248, 250, 253)
    };
    visuals.faint_bg_color = p.bg_subtle;

    visuals.selection.bg_fill = p.accent_soft;
    visuals.selection.stroke = Stroke::new(1.5_f32, p.accent);

    visuals.widgets.noninteractive.bg_fill = p.bg_card;
    visuals.widgets.noninteractive.weak_bg_fill = p.bg_card;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(8);

    visuals.widgets.inactive.bg_fill = p.bg_subtle;
    visuals.widgets.inactive.weak_bg_fill = p.bg_subtle;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);

    visuals.widgets.hovered.bg_fill = if p.dark {
        Color32::from_rgb(40, 49, 68)
    } else {
        Color32::from_rgb(227, 233, 244)
    };
    visuals.widgets.hovered.weak_bg_fill = visuals.widgets.hovered.bg_fill;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.accent.gamma_multiply(0.75));
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);

    visuals.widgets.active.bg_fill = p.accent_soft;
    visuals.widgets.active.weak_bg_fill = p.accent_soft;
    visuals.widgets.active.bg_stroke = Stroke::new(1.5_f32, p.accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.active.corner_radius = CornerRadius::same(8);

    visuals.widgets.open.bg_fill = p.bg_subtle;
    visuals.widgets.open.weak_bg_fill = p.bg_subtle;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, p.accent);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.open.corner_radius = CornerRadius::same(8);

    style.visuals = visuals;
    ctx.set_style_of(target_theme, style);
}

/// Elevated rounded card container with generous breathing room.
pub fn card(p: Palette) -> Frame {
    Frame::NONE
        .fill(p.bg_card)
        .stroke(Stroke::new(1.0_f32, p.border))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(egui::Margin::same(18))
}

/// Clean page header with large title + muted subtitle.
pub fn page_header(ui: &mut Ui, title: &str, subtitle: &str, p: Palette) {
    ui.label(
        RichText::new(title)
            .size(22.0)
            .strong()
            .color(p.text_primary),
    );
    ui.add_space(2.0);
    ui.label(RichText::new(subtitle).size(13.0).color(p.text_secondary));
    ui.add_space(14.0);
}

/// Hairline horizontal divider inside grouped settings cards.
pub fn hairline(ui: &mut Ui, p: Palette) {
    ui.add_space(6.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::ZERO, p.divider);
    ui.add_space(6.0);
}

/// Modern Windows 11 / iOS-style pill toggle switch.
pub fn toggle_switch(ui: &mut Ui, on: &mut bool, p: Palette) -> Response {
    let desired = Vec2::new(40.0, 22.0);
    let (rect, mut response) = ui.allocate_exact_size(desired, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }

    let how_on = ui.ctx().animate_bool_responsive(response.id, *on);
    let painter = ui.painter();
    let radius = rect.height() * 0.5;

    let track_fill = if *on {
        p.accent
    } else if p.dark {
        Color32::from_rgb(52, 62, 82)
    } else {
        Color32::from_rgb(198, 206, 220)
    };

    painter.rect_filled(rect, CornerRadius::same(radius as u8), track_fill);
    if response.hovered() {
        painter.rect_stroke(
            rect,
            CornerRadius::same(radius as u8),
            Stroke::new(1.5_f32, p.accent.gamma_multiply(0.8)),
            StrokeKind::Outside,
        );
    }

    let knob_r = radius - 3.0;
    let cx = egui::lerp((rect.left() + radius)..=(rect.right() - radius), how_on);
    painter.circle_filled(Pos2::new(cx, rect.center().y), knob_r, Color32::WHITE);

    response
}

/// Clean grouped setting row: Title + plain-English description on left, pill switch on right.
pub fn toggle_row(
    ui: &mut Ui,
    title: &str,
    description: &str,
    value: &mut bool,
    p: Palette,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_max_width((ui.available_width() - 60.0).max(180.0));
            ui.label(RichText::new(title).size(13.5).strong().color(p.text_primary));
            ui.label(RichText::new(description).size(12.0).color(p.text_secondary));
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if toggle_switch(ui, value, p).changed() {
                changed = true;
            }
        });
    });
    changed
}

/// Clean grouped setting row with arbitrary right-hand control (combo, slider, buttons).
pub fn control_row(
    ui: &mut Ui,
    title: &str,
    description: &str,
    p: Palette,
    add_control: impl FnOnce(&mut Ui),
) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_max_width((ui.available_width() - 250.0).max(180.0));
            ui.label(RichText::new(title).size(13.5).strong().color(p.text_primary));
            ui.label(RichText::new(description).size(12.0).color(p.text_secondary));
        });
        ui.with_layout(Layout::right_to_left(Align::Center), add_control);
    });
}

pub const CONTROL_HEIGHT: f32 = 32.0;

/// Primary accent CTA button with exact `CONTROL_HEIGHT` and dead-centered text.
pub fn primary_button(ui: &mut Ui, label: &str, p: Palette) -> Response {
    primary_button_enabled(ui, true, label, p)
}

/// Primary accent CTA button supporting disabled state.
pub fn primary_button_enabled(ui: &mut Ui, enabled: bool, label: &str, p: Palette) -> Response {
    let font = FontId::proportional(13.0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), Color32::WHITE);
    let desired = Vec2::new((galley.size().x + 28.0).max(76.0), CONTROL_HEIGHT);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(desired, sense);
    let resp = if enabled && resp.hovered() {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    };

    let fill = if !enabled {
        p.bg_subtle
    } else if resp.is_pointer_button_down_on() {
        p.accent.gamma_multiply(0.84)
    } else if resp.hovered() {
        p.accent.gamma_multiply(1.08)
    } else {
        p.accent
    };
    let fg = if enabled {
        Color32::WHITE
    } else {
        p.text_muted
    };

    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(8), fill);
    if !enabled {
        painter.rect_stroke(
            rect,
            CornerRadius::same(8),
            Stroke::new(1.0_f32, p.border),
            StrokeKind::Inside,
        );
    }
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        font,
        fg,
    );
    resp
}

/// Secondary neutral button with exact `CONTROL_HEIGHT` and dead-centered text.
pub fn secondary_button(ui: &mut Ui, label: &str, p: Palette) -> Response {
    secondary_button_ex(ui, true, label, None, p)
}

/// Secondary neutral button supporting disabled state.
pub fn secondary_button_enabled(ui: &mut Ui, enabled: bool, label: &str, p: Palette) -> Response {
    secondary_button_ex(ui, enabled, label, None, p)
}

/// Full-width secondary button (e.g. sidebar footer) with dead-centered text.
pub fn secondary_button_full_width(ui: &mut Ui, label: &str, p: Palette) -> Response {
    secondary_button_ex(ui, true, label, Some(ui.available_width()), p)
}

fn secondary_button_ex(
    ui: &mut Ui,
    enabled: bool,
    label: &str,
    fixed_width: Option<f32>,
    p: Palette,
) -> Response {
    let font = FontId::proportional(12.5);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), p.text_primary);
    let w = fixed_width.unwrap_or_else(|| (galley.size().x + 26.0).max(60.0));
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, CONTROL_HEIGHT), sense);
    let resp = if enabled && resp.hovered() {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    };

    let fill = if !enabled {
        p.bg_subtle.gamma_multiply(0.6)
    } else if resp.is_pointer_button_down_on() {
        p.accent_soft
    } else if resp.hovered() {
        if p.dark {
            Color32::from_rgb(40, 49, 68)
        } else {
            Color32::from_rgb(227, 233, 244)
        }
    } else {
        p.bg_subtle
    };
    let border = if enabled && (resp.hovered() || resp.is_pointer_button_down_on()) {
        p.accent.gamma_multiply(0.75)
    } else {
        p.border
    };
    let fg = if enabled {
        p.text_primary
    } else {
        p.text_muted
    };

    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(8), fill);
    painter.rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        font,
        fg,
    );
    resp
}

/// Compact pill badge that never stretches vertically and always dead-centers its label.
pub fn pill_badge(ui: &mut Ui, text: &str, fg: Color32, bg: Color32) {
    let font = FontId::proportional(11.5);
    let galley = ui.painter().layout_no_wrap(text.to_string(), font.clone(), fg);
    let desired = Vec2::new(galley.size().x + 22.0, 24.0);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(12), bg);
    painter.text(rect.center(), egui::Align2::CENTER_CENTER, text, font, fg);
}

/// Single-line text input locked to `CONTROL_HEIGHT` with vertically centered text.
pub fn styled_text_edit<'a>(
    text: &'a mut String,
    hint: &'a str,
    width: f32,
) -> egui::TextEdit<'a> {
    egui::TextEdit::singleline(text)
        .hint_text(hint)
        .desired_width(width)
        .min_size(Vec2::new(width, CONTROL_HEIGHT))
        .vertical_align(Align::Center)
        .margin(egui::Margin::symmetric(10, 6))
}

/// Sleek segmented pill control with exact `CONTROL_HEIGHT`, guaranteed left-to-right order
/// (even inside right-aligned toolbars), and mathematically centered labels.
pub fn segmented_control<T: Copy + PartialEq>(
    ui: &mut Ui,
    current: &mut T,
    options: &[(T, &str)],
    p: Palette,
) -> bool {
    if options.is_empty() {
        return false;
    }
    let mut changed = false;
    let font = FontId::proportional(12.5);
    let pad = 3.0_f32;
    let gap = 3.0_f32;
    let seg_h = CONTROL_HEIGHT - pad * 2.0;

    let widths: Vec<f32> = options
        .iter()
        .map(|(_, label)| {
            let g = ui
                .painter()
                .layout_no_wrap((*label).to_string(), font.clone(), p.text_primary);
            (g.size().x + 22.0).max(58.0)
        })
        .collect();

    let total_w: f32 =
        pad * 2.0 + widths.iter().sum::<f32>() + gap * (options.len().saturating_sub(1) as f32);

    let (outer_rect, _) = ui.allocate_exact_size(Vec2::new(total_w, CONTROL_HEIGHT), Sense::hover());
    let base_id = ui.make_persistent_id(outer_rect.min.x.to_bits() ^ outer_rect.min.y.to_bits());

    // First run hit-testing for each segment left-to-right, then paint cleanly
    let mut seg_rects = Vec::with_capacity(options.len());
    let mut hovered_idx = None;
    let mut cursor_x = outer_rect.left() + pad;

    for (idx, ((val, _), seg_w)) in options.iter().zip(&widths).enumerate() {
        let seg_rect = Rect::from_min_size(
            Pos2::new(cursor_x, outer_rect.top() + pad),
            Vec2::new(*seg_w, seg_h),
        );
        let resp = ui.interact(seg_rect, base_id.with(idx), Sense::click());
        if resp.hovered() {
            hovered_idx = Some(idx);
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if resp.clicked() && *current != *val {
            *current = *val;
            changed = true;
        }
        seg_rects.push(seg_rect);
        cursor_x += seg_w + gap;
    }

    let painter = ui.painter();
    painter.rect_filled(outer_rect, CornerRadius::same(9), p.bg_subtle);
    painter.rect_stroke(
        outer_rect,
        CornerRadius::same(9),
        Stroke::new(1.0_f32, p.border),
        StrokeKind::Inside,
    );

    for (idx, ((val, label), seg_rect)) in options.iter().zip(&seg_rects).enumerate() {
        let active = *current == *val;
        let hovered = hovered_idx == Some(idx);
        if active {
            painter.rect_filled(*seg_rect, CornerRadius::same(6), p.bg_card);
            painter.rect_stroke(
                *seg_rect,
                CornerRadius::same(6),
                Stroke::new(1.0_f32, p.border),
                StrokeKind::Inside,
            );
        } else if hovered {
            let hover_fill = if p.dark {
                Color32::from_rgba_unmultiplied(255, 255, 255, 14)
            } else {
                Color32::from_rgba_unmultiplied(15, 23, 42, 10)
            };
            painter.rect_filled(*seg_rect, CornerRadius::same(6), hover_fill);
        }
        let txt_col = if active || hovered {
            p.text_primary
        } else {
            p.text_secondary
        };
        painter.text(
            seg_rect.center(),
            egui::Align2::CENTER_CENTER,
            *label,
            font.clone(),
            txt_col,
        );
    }

    changed
}

/// Crisp circular accent color swatch with selection ring.
pub fn color_swatch(ui: &mut Ui, col: Color32, name: &str, selected: bool, p: Palette) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
    let painter = ui.painter();
    let center = rect.center();
    if selected {
        painter.circle_stroke(center, 13.0, Stroke::new(2.0_f32, p.text_primary));
    } else if resp.hovered() {
        painter.circle_stroke(center, 13.0, Stroke::new(1.5_f32, p.text_muted));
    }
    painter.circle_filled(center, 9.5, col);
    resp.on_hover_text(name).clicked()
}

/// Draws styled miniature keyboard keycaps (e.g. `Win` `+` `Shift` `+` `~`)
/// with uniform 24px height and centered glyphs.
pub fn keycaps(ui: &mut Ui, keys: &[&str], p: Palette) {
    let font = FontId::proportional(11.5);
    let plus_font = FontId::proportional(11.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (i, key) in keys.iter().enumerate() {
            if i > 0 {
                let (pr, _) = ui.allocate_exact_size(Vec2::new(10.0, 24.0), Sense::hover());
                ui.painter().text(
                    pr.center(),
                    egui::Align2::CENTER_CENTER,
                    "+",
                    plus_font.clone(),
                    p.text_muted,
                );
            }
            let g = ui
                .painter()
                .layout_no_wrap((*key).to_string(), font.clone(), p.text_primary);
            let (kr, _) = ui.allocate_exact_size(
                Vec2::new((g.size().x + 14.0).max(24.0), 24.0),
                Sense::hover(),
            );
            let painter = ui.painter();
            painter.rect_filled(kr, CornerRadius::same(5), p.bg_subtle);
            painter.rect_stroke(
                kr,
                CornerRadius::same(5),
                Stroke::new(1.0_f32, p.border),
                StrokeKind::Inside,
            );
            painter.text(
                kr.center(),
                egui::Align2::CENTER_CENTER,
                *key,
                font.clone(),
                p.text_primary,
            );
        }
    });
}

/// Crisp vector-drawn icons for the 4 clean sidebar tabs (zero missing font glyphs).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum NavIcon {
    Layouts,
    AutoSnap,
    Shortcuts,
    Appearance,
}

pub fn sidebar_nav_item(
    ui: &mut Ui,
    icon: NavIcon,
    label: &str,
    active: bool,
    p: Palette,
) -> Response {
    let desired = Vec2::new(ui.available_width(), 38.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    let painter = ui.painter();

    let bg = if active {
        p.accent_soft
    } else if resp.hovered() {
        if p.dark {
            Color32::from_rgba_unmultiplied(255, 255, 255, 10)
        } else {
            Color32::from_rgba_unmultiplied(15, 23, 42, 10)
        }
    } else {
        Color32::TRANSPARENT
    };

    painter.rect_filled(rect, CornerRadius::same(9), bg);

    // Subtle Windows 11 left accent pill indicator when active
    if active {
        let bar = Rect::from_min_max(
            Pos2::new(rect.left() + 2.0, rect.top() + 9.0),
            Pos2::new(rect.left() + 5.0, rect.bottom() - 9.0),
        );
        painter.rect_filled(bar, CornerRadius::same(2), p.accent);
    }

    let fg = if active {
        p.accent_text
    } else if resp.hovered() {
        p.text_primary
    } else {
        p.text_secondary
    };

    let icon_rect = Rect::from_center_size(Pos2::new(rect.left() + 22.0, rect.center().y), Vec2::splat(14.0));
    draw_nav_icon(painter, icon_rect, icon, fg);

    painter.text(
        Pos2::new(rect.left() + 38.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        FontId::proportional(13.5),
        fg,
    );

    resp
}

fn draw_nav_icon(painter: &egui::Painter, r: Rect, icon: NavIcon, c: Color32) {
    let s = Stroke::new(1.5_f32, c);
    match icon {
        NavIcon::Layouts => {
            // Bento 3-pane icon
            let l = Rect::from_min_max(r.min, Pos2::new(r.center().x - 1.0, r.max.y));
            let tr = Rect::from_min_max(Pos2::new(r.center().x + 1.5, r.min.y), Pos2::new(r.max.x, r.center().y - 1.0));
            let br = Rect::from_min_max(Pos2::new(r.center().x + 1.5, r.center().y + 1.5), r.max);
            painter.rect_stroke(l, CornerRadius::same(2), s, StrokeKind::Inside);
            painter.rect_stroke(tr, CornerRadius::same(2), s, StrokeKind::Inside);
            painter.rect_stroke(br, CornerRadius::same(2), s, StrokeKind::Inside);
        }
        NavIcon::AutoSnap => {
            // Two overlapping app cards / automation layers
            let back = Rect::from_min_max(r.min + Vec2::new(3.0, 0.0), r.max - Vec2::new(0.0, 3.0));
            let front = Rect::from_min_max(r.min + Vec2::new(0.0, 4.0), r.max - Vec2::new(4.0, 0.0));
            painter.rect_stroke(back, CornerRadius::same(2), s, StrokeKind::Inside);
            painter.rect_stroke(front, CornerRadius::same(2), s, StrokeKind::Inside);
        }
        NavIcon::Shortcuts => {
            // Keyboard / command outline
            let kb = Rect::from_min_max(r.min + Vec2::new(0.0, 2.0), r.max - Vec2::new(0.0, 2.0));
            painter.rect_stroke(kb, CornerRadius::same(3), s, StrokeKind::Inside);
            painter.line_segment(
                [Pos2::new(kb.left() + 3.0, kb.bottom() - 3.5), Pos2::new(kb.right() - 3.0, kb.bottom() - 3.5)],
                s,
            );
        }
        NavIcon::Appearance => {
            // Sliders / palette tuning icon
            let y1 = r.top() + 3.5;
            let y2 = r.bottom() - 3.5;
            painter.line_segment([Pos2::new(r.left(), y1), Pos2::new(r.right(), y1)], s);
            painter.line_segment([Pos2::new(r.left(), y2), Pos2::new(r.right(), y2)], s);
            painter.circle_filled(Pos2::new(r.left() + 4.5, y1), 2.5, c);
            painter.circle_filled(Pos2::new(r.right() - 4.5, y2), 2.5, c);
        }
    }
}
