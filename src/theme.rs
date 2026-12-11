use eframe::egui::*;
pub const BG: Color32 = Color32::from_rgb(15, 21, 20);
pub const NAV: Color32 = Color32::from_rgb(20, 30, 27);
pub const CARD: Color32 = Color32::from_rgb(26, 36, 33);
pub const EDGE: Color32 = Color32::from_rgb(49, 65, 57);
pub const COPPER: Color32 = Color32::from_rgb(230, 167, 106);
pub const MINT: Color32 = Color32::from_rgb(141, 221, 174);
pub const LIGHT: Color32 = Color32::from_rgb(242, 242, 227);
pub const SOFT: Color32 = Color32::from_rgb(166, 183, 173);
pub const GREEN: Color32 = Color32::from_rgb(37, 109, 77);
pub const PAGES: [&str; 9] = [
    "Início",
    "Explorar Modpacks",
    "Minha Biblioteca",
    "Explorar Mods",
    "Meus Mods",
    "Downloads",
    "Atualizações",
    "Backups",
    "Configurações",
];
pub fn init(ctx: &Context) {
    let mut v = Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = NAV;
    v.extreme_bg_color = BG;
    v.override_text_color = Some(LIGHT);
    v.selection.bg_fill = GREEN;
    v.widgets.inactive.weak_bg_fill = EDGE;
    v.widgets.hovered.weak_bg_fill = GREEN;
    v.widgets.hovered.bg_stroke = Stroke::new(1_f32, MINT);
    v.hyperlink_color = MINT;
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = vec2(10., 9.);
        s.spacing.button_padding = vec2(12., 8.);
        s.spacing.interact_size.y = 30.;
        s.text_styles
            .insert(TextStyle::Body, FontId::proportional(15.));
        s.text_styles
            .insert(TextStyle::Button, FontId::proportional(14.));
        s.animation_time = 0.14;
    });
}
pub fn panel() -> Frame {
    Frame::new()
        .fill(CARD)
        .inner_margin(16)
        .stroke(Stroke::new(1_f32, EDGE))
        .corner_radius(12)
}
pub fn title(ui: &mut Ui, t: &str) {
    ui.label(RichText::new(t).size(20.).strong().color(LIGHT));
}
pub fn sub(ui: &mut Ui, t: impl Into<String>) {
    ui.label(RichText::new(t).color(SOFT).size(14.));
}
pub fn cap(ui: &mut Ui, t: impl Into<String>) {
    ui.label(RichText::new(t).strong().size(12.).color(COPPER));
}
pub fn primary(ui: &mut Ui, t: &str) -> bool {
    ui.add(
        Button::new(RichText::new(t).color(Color32::WHITE).strong())
            .fill(GREEN)
            .corner_radius(7)
            .min_size(vec2(90., 34.)),
    )
    .clicked()
}
pub fn banner(ui: &mut Ui, tex: &TextureHandle, index: usize, size: Vec2) -> Rect {
    let (r, _) = ui.allocate_exact_size(size, Sense::hover());
    let center = pos2(
        (index % 2) as f32 * 0.5 + 0.25,
        (index / 2) as f32 * 0.25 + 0.125,
    );
    let ratio = (size.x / size.y).max(0.01);
    let uv = Rect::from_center_size(
        center,
        vec2(0.496_f32.min(0.246 * ratio), 0.246_f32.min(0.496 / ratio)),
    );
    Image::new(tex).uv(uv).corner_radius(9).paint_at(ui, r);
    r
}
pub fn atlas(ctx: &Context) -> TextureHandle {
    let img = image::load_from_memory(include_bytes!("../assets/capas.png"))
        .unwrap()
        .to_rgba8();
    ctx.load_texture(
        "Paisagens",
        ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], &img),
        TextureOptions::LINEAR,
    )
}
pub fn cover(ui: &mut Ui, art: &TextureHandle, p: &crate::Pack, size: Vec2) -> Rect {
    if let Some(rect) = saved_cover(ui, &p.cover_image, size) {
        return rect;
    }
    banner(ui, art, p.cover, size)
}
pub fn saved_cover(ui: &mut Ui, image: &str, size: Vec2) -> Option<Rect> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    if !image.is_empty() && image.len() <= 1_000_000 {
        let id = Id::new(image);
        let texture = ui
            .ctx()
            .data(|d| d.get_temp::<TextureHandle>(id))
            .or_else(|| {
                let image = crate::decode(&STANDARD.decode(image).ok()?).ok()?;
                let tex = ui.ctx().load_texture("Capa", image, TextureOptions::LINEAR);
                ui.ctx().data_mut(|d| d.insert_temp(id, tex.clone()));
                Some(tex)
            });
        if let Some(tex) = texture {
            let (r, _) = ui.allocate_exact_size(size, Sense::hover());
            let ratio = size.x / size.y / tex.aspect_ratio();
            let uv =
                Rect::from_center_size(pos2(0.5, 0.5), vec2(ratio.min(1.), (1. / ratio).min(1.)));
            Image::new(&tex).uv(uv).corner_radius(9).paint_at(ui, r);
            return Some(r);
        }
    }
    None
}
pub const ICON: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/icone.png"));
pub fn brand(ui: &mut Ui, emblem: &TextureHandle) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 66.), Sense::hover());
    let p = ui.painter();
    Image::new(emblem).paint_at(
        ui,
        Rect::from_center_size(r.left_center() + vec2(32., 0.), vec2(64., 64.)),
    );
    let at = |x: f32, y: f32| r.left_center() + vec2(x, y);
    p.text(
        at(71., -11.),
        Align2::LEFT_CENTER,
        "VINTAGE",
        FontId::proportional(15.),
        LIGHT,
    );
    p.text(
        at(70., 10.),
        Align2::LEFT_CENTER,
        "FORGE",
        FontId::proportional(22.),
        COPPER,
    );
}
pub fn nav(ui: &mut Ui, i: usize, active: bool) -> bool {
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 39.), Sense::click());
    let p = ui.painter();
    let t = ui.ctx().animate_bool(response.id, response.hovered());
    if active || t > 0. {
        p.rect_filled(
            r,
            7,
            if active {
                Color32::from_rgb(39, 72, 55)
            } else {
                EDGE.gamma_multiply(t)
            },
        );
    }
    let c = if active {
        MINT
    } else if response.hovered() {
        LIGHT
    } else {
        SOFT
    };
    let a = r.left_center() + vec2(14., -8.);
    let st = Stroke::new(1.6_f32, c);
    let path = |pts: &[(i32, i32)]| {
        p.add(Shape::line(
            pts.iter()
                .map(|&(x, y)| a + vec2(x as f32, y as f32))
                .collect(),
            st,
        ));
    };
    match i {
        0 => {
            path(&[
                (0, 7),
                (8, 0),
                (16, 7),
                (16, 16),
                (10, 16),
                (10, 10),
                (6, 10),
                (6, 16),
                (0, 16),
                (0, 7),
            ]);
        }
        1 => {
            path(&[
                (0, 4),
                (8, 0),
                (16, 4),
                (16, 12),
                (8, 16),
                (0, 12),
                (0, 4),
                (8, 8),
                (16, 4),
            ]);
            path(&[(8, 8), (8, 16)]);
        }
        2 => {
            for x in [1, 5, 9] {
                path(&[(x, 1), (x, 16)])
            }
            path(&[(12, 2), (16, 16)]);
        }
        3 => {
            p.circle_stroke(a + vec2(6., 6.), 6., st);
            path(&[(11, 11), (16, 16)]);
        }
        4 => {
            for x in [0, 10] {
                for y in [0, 10] {
                    p.rect_stroke(
                        Rect::from_min_size(a + vec2(x as f32, y as f32), Vec2::splat(6.)),
                        1,
                        st,
                        StrokeKind::Middle,
                    );
                }
            }
        }
        5 => {
            path(&[(8, 0), (8, 11)]);
            path(&[(3, 6), (8, 11), (13, 6)]);
            path(&[(0, 12), (0, 16), (16, 16), (16, 12)]);
        }
        6 => {
            path(&[(1, 7), (4, 2), (10, 1), (15, 5), (15, 0)]);
            path(&[(15, 5), (10, 5)]);
            path(&[(15, 9), (12, 14), (6, 15), (1, 11), (1, 16)]);
            path(&[(1, 11), (6, 11)]);
        }
        7 => {
            path(&[(1, 6), (1, 15), (15, 15), (15, 6)]);
            path(&[(0, 1), (16, 1), (16, 5), (0, 5), (0, 1)]);
            path(&[(6, 9), (10, 9)]);
        }
        _ => {
            for (y, x) in [(2, 5), (8, 12), (14, 6)] {
                path(&[(0, y), (x - 2, y)]);
                path(&[(x + 2, y), (16, y)]);
                p.circle_stroke(a + vec2(x as f32, y as f32), 2., st);
            }
        }
    }
    p.text(
        r.left_center() + vec2(44., 0.),
        Align2::LEFT_CENTER,
        PAGES[i],
        FontId::proportional(15.),
        c,
    );
    response.on_hover_cursor(CursorIcon::PointingHand).clicked()
}
