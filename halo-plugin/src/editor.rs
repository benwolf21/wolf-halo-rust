use crate::{HaloParams, Meters, StyleParam};
use nih_plug::prelude::*;
use nih_plug_egui::egui::{
    self, Align2, Color32, FontData, FontDefinitions, FontFamily, FontId, Pos2, Rect, Sense, Shape,
    Stroke, Vec2,
};
use nih_plug_egui::{create_egui_editor, EguiState};
use std::f32::consts::PI;
use std::sync::atomic::Ordering;
use std::sync::Arc;

const W: u32 = 720;
const H: u32 = 480;
const BG_TOP: Color32 = Color32::from_rgb(7, 14, 26);
const BG_BOTTOM: Color32 = Color32::from_rgb(4, 8, 16);
const ACCENT: Color32 = Color32::from_rgb(0x3a, 0xa6, 0xdd);
const ACCENT_HI: Color32 = Color32::from_rgb(0x62, 0xd2, 0xff);
const TRACK: Color32 = Color32::from_rgb(28, 34, 46);
const DIM: Color32 = Color32::from_rgb(120, 140, 160);
const TEXT: Color32 = Color32::from_rgb(226, 234, 242);

pub fn default_state() -> Arc<EguiState> {
    EguiState::from_size(W, H)
}

fn hud(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("hud".into()))
}

pub fn create(params: Arc<HaloParams>, meters: Arc<Meters>) -> Option<Box<dyn Editor>> {
    let state = params.editor_state.clone();
    create_egui_editor(
        state,
        (),
        |ctx, _| {
            let mut fonts = FontDefinitions::default();
            fonts.font_data.insert(
                "michroma".into(),
                Arc::new(FontData::from_static(include_bytes!(
                    "../assets/Michroma-Regular.ttf"
                ))),
            );
            fonts
                .families
                .insert(FontFamily::Name("hud".into()), vec!["michroma".into()]);
            ctx.set_fonts(fonts);
        },
        move |ctx, setter, _| {
            meters.open.store(true, Ordering::Relaxed);
            ctx.style_mut(|style| {
                let w = &mut style.visuals.widgets;
                for state in [&mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
                    state.weak_bg_fill = Color32::from_rgb(14, 26, 42);
                    state.bg_fill = Color32::from_rgb(14, 26, 42);
                    state.bg_stroke = Stroke::new(1.0_f32, ACCENT.gamma_multiply(0.45));
                    state.fg_stroke = Stroke::new(1.5_f32, ACCENT_HI);
                }
                style.visuals.window_fill = Color32::from_rgb(10, 18, 30);
                style.visuals.selection.bg_fill = ACCENT.gamma_multiply(0.5);
            });
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    let full = ui.max_rect();
                    draw_background(ui, full);
                    draw_header(ui, full, &params, &meters, setter);

                    let big = [
                        (&params.threshold, "THRESHOLD"),
                        (&params.ceiling, "CEILING"),
                        (&params.release, "RELEASE"),
                    ];
                    for (i, (p, label)) in big.iter().enumerate() {
                        let c =
                            Pos2::new(full.left() + 120.0 + i as f32 * 190.0, full.top() + 232.0);
                        knob(ui, setter, p, label, c, 56.0, 13.0, true);
                    }
                    ui.painter().line_segment(
                        [
                            Pos2::new(full.left() + 24.0, full.top() + 338.0),
                            Pos2::new(full.right() - 110.0, full.top() + 338.0),
                        ],
                        Stroke::new(1.0_f32, ACCENT.gamma_multiply(0.25)),
                    );
                    let small = [
                        (&params.lookahead, "LOOK-AHEAD"),
                        (&params.link, "STEREO LINK"),
                        (&params.clip, "CLIP"),
                        (&params.detector_hp, "DET. HPF"),
                        (&params.gain, "IN TRIM"),
                    ];
                    for (i, (p, label)) in small.iter().enumerate() {
                        let c =
                            Pos2::new(full.left() + 70.0 + i as f32 * 118.0, full.top() + 408.0);
                        knob(ui, setter, p, label, c, 26.0, 9.0, false);
                    }
                    gr_meter(ui, full, meters.gr_db.load(Ordering::Relaxed));
                });
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        },
    )
}

fn draw_background(ui: &egui::Ui, r: Rect) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(r.left_top(), BG_TOP);
    mesh.colored_vertex(r.right_top(), BG_TOP);
    mesh.colored_vertex(r.right_bottom(), BG_BOTTOM);
    mesh.colored_vertex(r.left_bottom(), BG_BOTTOM);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(Shape::mesh(mesh));
    ui.painter().rect_stroke(
        r.shrink(6.0),
        6.0,
        Stroke::new(1.0_f32, ACCENT.gamma_multiply(0.3)),
        egui::StrokeKind::Inside,
    );
}

fn readout(db: f32, floor: f32) -> String {
    if db <= floor {
        "--".into()
    } else {
        format!("{db:.1}")
    }
}

fn draw_header(
    ui: &mut egui::Ui,
    r: Rect,
    params: &HaloParams,
    meters: &Meters,
    setter: &ParamSetter,
) {
    let p = ui.painter();
    let x = r.left() + 26.0;
    p.text(
        Pos2::new(x, r.top() + 20.0),
        Align2::LEFT_TOP,
        "WOLF HALO",
        hud(34.0),
        ACCENT,
    );
    p.text(
        Pos2::new(x + 2.0, r.top() + 64.0),
        Align2::LEFT_TOP,
        "TRUE-PEAK BRICKWALL LIMITER",
        hud(10.5),
        DIM,
    );
    let line = format!(
        "IN {}    OUT {}    LUFS-S {}",
        readout(meters.in_peak_db.load(Ordering::Relaxed), -119.0),
        readout(meters.out_peak_db.load(Ordering::Relaxed), -119.0),
        readout(meters.lufs.load(Ordering::Relaxed), -99.0)
    );
    p.text(
        Pos2::new(x + 2.0, r.top() + 86.0),
        Align2::LEFT_TOP,
        line,
        hud(10.5),
        DIM,
    );

    let style_rect = Rect::from_min_size(
        Pos2::new(r.right() - 330.0, r.top() + 24.0),
        Vec2::new(130.0, 30.0),
    );
    ui.put(style_rect, |ui: &mut egui::Ui| {
        let current = params.style.value();
        egui::ComboBox::from_id_salt("style")
            .width(120.0)
            .selected_text(
                egui::RichText::new(format!("{current:?}"))
                    .font(hud(11.0))
                    .color(TEXT),
            )
            .show_ui(ui, |ui| {
                for s in [
                    StyleParam::Transparent,
                    StyleParam::Punchy,
                    StyleParam::Warm,
                    StyleParam::Aggressive,
                    StyleParam::Smooth,
                    StyleParam::Tight,
                ] {
                    if ui
                        .selectable_label(current == s, format!("{s:?}"))
                        .clicked()
                    {
                        setter.begin_set_parameter(&params.style);
                        setter.set_parameter(&params.style, s);
                        setter.end_set_parameter(&params.style);
                    }
                }
            })
            .response
    });

    let tp_rect = Rect::from_min_size(
        Pos2::new(r.right() - 188.0, r.top() + 24.0),
        Vec2::new(86.0, 30.0),
    );
    toggle(ui, setter, &params.true_peak, "TRUE PEAK", tp_rect);
    let by_rect = Rect::from_min_size(
        Pos2::new(r.right() - 96.0, r.top() + 24.0),
        Vec2::new(74.0, 30.0),
    );
    toggle(ui, setter, &params.bypass, "BYPASS", by_rect);
}

fn toggle(ui: &mut egui::Ui, setter: &ParamSetter, p: &BoolParam, label: &str, rect: Rect) {
    let resp = ui.allocate_rect(rect, Sense::click());
    if resp.clicked() {
        setter.begin_set_parameter(p);
        setter.set_parameter(p, !p.value());
        setter.end_set_parameter(p);
    }
    let on = p.value();
    let painter = ui.painter();
    painter.rect_filled(
        rect,
        7.0,
        if on {
            ACCENT.gamma_multiply(0.28)
        } else {
            Color32::from_rgb(14, 22, 34)
        },
    );
    painter.rect_stroke(
        rect,
        7.0,
        Stroke::new(
            1.0_f32,
            if on {
                ACCENT_HI
            } else {
                ACCENT.gamma_multiply(0.4)
            },
        ),
        egui::StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        hud(9.0),
        if on { TEXT } else { DIM },
    );
}

fn arc(center: Pos2, radius: f32, from: f32, to: f32) -> Vec<Pos2> {
    let steps = ((to - from).abs() / 0.04).ceil().max(2.0) as usize;
    (0..=steps)
        .map(|i| {
            let a = from + (to - from) * i as f32 / steps as f32;
            center + Vec2::new(a.cos(), a.sin()) * radius
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn knob(
    ui: &mut egui::Ui,
    setter: &ParamSetter,
    p: &FloatParam,
    label: &str,
    c: Pos2,
    radius: f32,
    width: f32,
    hero: bool,
) {
    let rect = Rect::from_center_size(c, Vec2::splat(radius * 2.0 + width + 8.0));
    let resp = ui.allocate_rect(rect, Sense::click_and_drag());
    if resp.drag_started() {
        setter.begin_set_parameter(p);
    }
    if resp.dragged() {
        let fine = if ui.input(|i| i.modifiers.shift) {
            0.0008
        } else {
            0.005
        };
        let v = (p.unmodulated_normalized_value() - resp.drag_delta().y * fine).clamp(0.0, 1.0);
        setter.set_parameter_normalized(p, v);
    }
    if resp.drag_stopped() {
        setter.end_set_parameter(p);
    }
    if resp.double_clicked() {
        setter.begin_set_parameter(p);
        setter.set_parameter(p, p.default_plain_value());
        setter.end_set_parameter(p);
    }

    let start = 0.75 * PI;
    let sweep = 1.5 * PI;
    let t = p.unmodulated_normalized_value();
    let painter = ui.painter();
    painter.add(Shape::line(
        arc(c, radius, start, start + sweep),
        Stroke::new(width, TRACK),
    ));
    if t > 0.002 {
        let fill = if hero {
            ACCENT
        } else {
            ACCENT.gamma_multiply(0.75)
        };
        painter.add(Shape::line(
            arc(c, radius, start, start + sweep * t),
            Stroke::new(width, fill),
        ));
    }
    let a = start + sweep * t;
    painter.circle_filled(
        c + Vec2::new(a.cos(), a.sin()) * radius,
        width * 0.85,
        ACCENT_HI,
    );

    let label_y = c.y - radius - width - if hero { 30.0 } else { 22.0 };
    painter.text(
        Pos2::new(c.x, label_y),
        Align2::CENTER_TOP,
        label,
        hud(if hero { 15.0 } else { 9.0 }),
        DIM,
    );
    let value_y = c.y + radius + if hero { 18.0 } else { 12.0 };
    painter.text(
        Pos2::new(c.x, value_y),
        Align2::CENTER_TOP,
        p.to_string(),
        FontId::proportional(if hero { 17.0 } else { 13.0 }),
        TEXT,
    );
}

fn gr_meter(ui: &egui::Ui, r: Rect, gr_db: f32) {
    let painter = ui.painter();
    let x = r.right() - 52.0;
    let top = r.top() + 104.0;
    let bottom = r.bottom() - 46.0;
    let bar = Rect::from_min_max(Pos2::new(x, top), Pos2::new(x + 22.0, bottom));
    painter.rect_filled(bar, 4.0, Color32::from_rgb(14, 22, 34));
    let depth = (-gr_db).clamp(0.0, 18.0) / 18.0;
    if depth > 0.0 {
        let fill = Rect::from_min_max(
            Pos2::new(x, top),
            Pos2::new(x + 22.0, top + (bottom - top) * depth),
        );
        painter.rect_filled(fill, 4.0, ACCENT);
    }
    for k in 0..=6 {
        let y = top + (bottom - top) * k as f32 / 6.0;
        painter.text(
            Pos2::new(x - 8.0, y),
            Align2::RIGHT_CENTER,
            if k == 0 {
                "0".to_string()
            } else {
                format!("-{}", k * 3)
            },
            hud(8.0),
            DIM,
        );
    }
    painter.text(
        Pos2::new(x + 11.0, top - 16.0),
        Align2::CENTER_CENTER,
        format!("{:.1}", gr_db.min(0.0)),
        hud(11.0),
        TEXT,
    );
    painter.text(
        Pos2::new(x + 11.0, bottom + 14.0),
        Align2::CENTER_CENTER,
        "GR",
        hud(9.0),
        DIM,
    );
}
