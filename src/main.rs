// kernkit — visual pair-kerning workbench for the Barian font.
//
// Type text in the top box; the canvas sets it with the real shaping engine
// (rustybuzz, kern feature disabled: this app's table is the single source of
// truth). Left/Right walk the pair boundaries; Alt+Left/Right nudges the
// current pair (Alt+Shift = coarse). Every change is written straight to
// kerning.fea, which the Barian build includes.

use eframe::egui::{self, Color32, Pos2, Rect, RichText, Sense, Stroke};
use std::path::PathBuf;
use std::sync::Arc;

use kernkit::{DEFAULT_FEA, DEFAULT_FONT, KernTable};

const SCALE: f32 = 0.135; // px per font unit
const MARGIN: f32 = 28.0;
const LINE_STEP: f32 = 1220.0; // font units per line
const ASC: f32 = 1000.0; // room above the baseline for marks
const ACCENT: Color32 = Color32::from_rgb(150, 120, 230);

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let font = args.get(1).cloned().unwrap_or_else(|| DEFAULT_FONT.into());
    let fea = args.get(2).cloned().unwrap_or_else(|| DEFAULT_FEA.into());

    let native = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_app_id("kernkit")
            .with_inner_size([1120.0, 760.0])
            .with_min_inner_size([720.0, 480.0]),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "kernkit",
        native,
        Box::new(move |cc| {
            setup_ui_fonts(&cc.egui_ctx);
            Ok(Box::new(KernApp::new(font, fea)))
        }),
    )
    .expect("failed to start kernkit");
}

/// egui's default fonts have no Greek — bring in a system Greek face so the
/// EDITOR text reads (the canvas draws Barian itself from its own outlines).
fn setup_ui_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    if let Ok(out) = std::process::Command::new("fc-match")
        .args(["-f", "%{file}", "sans:lang=el"])
        .output()
    {
        let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if let Ok(bytes) = std::fs::read(&path) {
            fonts.font_data.insert(
                "greek".to_owned(),
                Arc::new(egui::FontData::from_owned(bytes)),
            );
            if let Some(fam) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
                fam.push("greek".to_owned());
            }
        }
    }
    ctx.set_fonts(fonts);
}

struct Shaped {
    name: String,
    gid: u16,
    x_adv: f32,
    x_off: f32,
    y_off: f32,
}

enum BoundaryKey {
    Pair(String, String),
    Ctx(String, String, String), // base, sign, next
}

struct KernApp {
    font_path: PathBuf,
    fea_path: PathBuf,
    font_bytes: Vec<u8>,
    text: String,
    lines: Vec<Vec<Shaped>>,
    pairs: Vec<(usize, usize)>,      // (line, glyph index) for boundary i|i+1
    syll_pairs: Vec<(usize, usize)>, // boundaries between syllables (abugida mode)
    abugida: bool,
    cursor: usize,
    table: KernTable,
    dirty: bool,
    bake_dirty: bool, // pairs changed since the last bake into the font
    status: String,
}

impl KernApp {
    fn new(font: String, fea: String) -> Self {
        let font_path = PathBuf::from(font);
        let fea_path = PathBuf::from(fea);
        let font_bytes = std::fs::read(&font_path).unwrap_or_default();
        let table = KernTable::load(&fea_path).unwrap_or_default();
        let mut app = KernApp {
            font_path,
            fea_path,
            font_bytes,
            text: default_text(),
            lines: Vec::new(),
            pairs: Vec::new(),
            syll_pairs: Vec::new(),
            abugida: true, // Barian is an alphasyllabary: syllables are the kern units
            cursor: 0,
            table,
            dirty: true,
            bake_dirty: false,
            status: String::new(),
        };
        app.reshape();
        app
    }

    fn reload_font(&mut self) {
        match std::fs::read(&self.font_path) {
            Ok(b) => {
                self.font_bytes = b;
                self.dirty = true;
                self.status = format!("font reloaded from {}", self.font_path.display());
            }
            Err(e) => self.status = format!("reload failed: {e}"),
        }
    }

    /// Shape the text into positioned-by-glyph lines (font units).
    fn reshape(&mut self) {
        self.lines.clear();
        self.pairs.clear();
        self.syll_pairs.clear();
        if self.font_bytes.is_empty() {
            return;
        }
        let Some(rb) = rustybuzz::Face::from_slice(&self.font_bytes, 0) else {
            return;
        };
        let Ok(ttf) = ttf_parser::Face::parse(&self.font_bytes, 0) else {
            return;
        };
        let kern_off = [rustybuzz::Feature::new(
            rustybuzz::ttf_parser::Tag::from_bytes(b"kern"),
            0,
            ..,
        )];
        for text in self.text.split('\n') {
            let mut buf = rustybuzz::UnicodeBuffer::new();
            buf.push_str(text);
            buf.guess_segment_properties();
            let out = rustybuzz::shape(&rb, &kern_off, buf);
            let infos = out.glyph_infos();
            let poss = out.glyph_positions();
            let mut glyphs = Vec::with_capacity(infos.len());
            for (info, pos) in infos.iter().zip(poss.iter()) {
                let name = ttf
                    .glyph_name(ttf_parser::GlyphId(info.glyph_id as u16))
                    .unwrap_or("?")
                    .to_string();
                glyphs.push(Shaped {
                    name,
                    gid: info.glyph_id as u16,
                    x_adv: pos.x_advance as f32,
                    x_off: pos.x_offset as f32,
                    y_off: pos.y_offset as f32,
                });
            }
            let li = self.lines.len();
            for i in 0..glyphs.len().saturating_sub(1) {
                self.pairs.push((li, i));
                // syllable boundary: the next glyph is not a mark (marks have
                // zero advance and belong to the preceding syllable)
                if glyphs[i + 1].x_adv != 0.0 {
                    self.syll_pairs.push((li, i));
                }
            }
            self.lines.push(glyphs);
        }
        self.clamp_cursor();
        self.dirty = false;
    }

    /// The boundary list the cursor lives in (syllables in alphasyllabary mode).
    fn boundaries(&self) -> &[(usize, usize)] {
        if self.abugida {
            &self.syll_pairs
        } else {
            &self.pairs
        }
    }

    fn clamp_cursor(&mut self) {
        let n = self.boundaries().len();
        if self.cursor >= n {
            self.cursor = n.saturating_sub(1);
        }
    }

    fn current_pair(&self) -> Option<(&str, &str, f64)> {
        let (li, i) = *self.boundaries().get(self.cursor)?;
        let g = &self.lines[li];
        let l = g.get(i)?;
        let r = g.get(i + 1)?;
        Some((l.name.as_str(), r.name.as_str(), self.table.get(&l.name, &r.name)))
    }

    /// x origin of every glyph of a line in font units, with kerning applied:
    /// plain pair values plus contextual syllable values (base, sign, next).
    fn line_origins(&self, li: usize) -> Vec<f32> {
        let glyphs = &self.lines[li];
        let mut xs = Vec::with_capacity(glyphs.len());
        let mut cur = 0.0f32;
        for (i, g) in glyphs.iter().enumerate() {
            xs.push(cur);
            cur += g.x_adv;
            if let Some(next) = glyphs.get(i + 1) {
                cur += self.table.get(&g.name, &next.name) as f32;
                if g.x_adv == 0.0 {
                    let mut st = i;
                    while st > 0 && glyphs[st].x_adv == 0.0 {
                        st -= 1;
                    }
                    if glyphs[st].x_adv != 0.0 {
                        cur += self
                            .table
                            .get_ctx(&glyphs[st].name, &g.name, &next.name)
                            as f32;
                    }
                }
            }
        }
        xs
    }

    /// Key of the current boundary: contextual (base, sign, next) when the
    /// left syllable ends in a mark, otherwise the plain glyph pair.
    fn boundary_key(&self, li: usize, i: usize) -> Option<BoundaryKey> {
        let glyphs = self.lines.get(li)?;
        if i + 1 >= glyphs.len() {
            return None;
        }
        if self.abugida && glyphs[i].x_adv == 0.0 {
            let mut st = i;
            while st > 0 && glyphs[st].x_adv == 0.0 {
                st -= 1;
            }
            if glyphs[st].x_adv != 0.0 {
                return Some(BoundaryKey::Ctx(
                    glyphs[st].name.clone(),
                    glyphs[i].name.clone(),
                    glyphs[i + 1].name.clone(),
                ));
            }
        }
        Some(BoundaryKey::Pair(
            glyphs[i].name.clone(),
            glyphs[i + 1].name.clone(),
        ))
    }

    fn current_value(&self) -> f64 {
        let Some(&(li, i)) = self.boundaries().get(self.cursor) else {
            return 0.0;
        };
        match self.boundary_key(li, i) {
            Some(BoundaryKey::Ctx(b, s, n)) => self.table.get_ctx(&b, &s, &n),
            Some(BoundaryKey::Pair(l, r)) => self.table.get(&l, &r),
            None => 0.0,
        }
    }

    fn adjust_current(&mut self, delta: f64) {
        let Some(&(li, i)) = self.boundaries().get(self.cursor) else {
            return;
        };
        match self.boundary_key(li, i) {
            Some(BoundaryKey::Ctx(b, s, n)) => self.table.adjust_ctx(&b, &s, &n, delta),
            Some(BoundaryKey::Pair(l, r)) => self.table.adjust(&l, &r, delta),
            None => {}
        }
    }

    /// Rebuild the font from kerning.fea and reinstall it.
    fn bake(&mut self) {
        self.save();
        let root = self
            .fea_path
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_default();
        let build = root.join("scripts/build_font.py");
        let out_ttf = root.join("out/Barian.ttf");
        let run = std::process::Command::new("python3").arg(&build).output();
        match run {
            Ok(o) if o.status.success() => {
                // install: fontkit CLI when present, else plain copy
                let home = std::env::var("HOME").unwrap_or_default();
                let fontkit = format!("{home}/.local/bin/fontkit");
                let installed = if std::path::Path::new(&fontkit).exists() {
                    std::process::Command::new(&fontkit)
                        .args(["install", "--replace"])
                        .arg(&out_ttf)
                        .status()
                        .map(|s| s.success())
                        .unwrap_or(false)
                } else {
                    let dest = format!("{home}/.local/share/fonts/Barian/Barian.ttf");
                    std::fs::create_dir_all(
                        std::path::Path::new(&dest).parent().unwrap_or(std::path::Path::new("/")),
                    )
                    .ok();
                    std::fs::copy(&out_ttf, &dest).is_ok()
                };
                self.bake_dirty = false;
                if installed {
                    if let Ok(b) = std::fs::read(&out_ttf) {
                        self.font_bytes = b;
                        self.dirty = true;
                    }
                    let n = self.table.len() + self.table.ctx_len();
                    self.status = format!("baked {n} rules into the font");
                } else {
                    self.status = "baked, but install failed".into();
                }
            }
            Ok(o) => {
                let err = String::from_utf8_lossy(&o.stderr);
                let tail_line = err.lines().last().unwrap_or("build failed").to_string();
                self.status = format!("bake failed: {tail_line}");
            }
            Err(e) => self.status = format!("bake failed: {e}"),
        }
    }

    fn save(&mut self) {
        match self.table.save(&self.fea_path) {
            Ok(()) => self.status = format!("saved {}", self.fea_path.display()),
            Err(e) => self.status = e,
        }
    }

    fn handle_keys(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.key_pressed(egui::Key::F5)) {
            self.reload_font();
        }
        if ctx.input(|i| i.key_pressed(egui::Key::S) && i.modifiers.ctrl) {
            self.bake();
            return;
        }
        let editing = ctx.memory(|m| m.focused().is_some());
        if editing {
            if ctx.input(|i| i.key_pressed(egui::Key::Tab) || i.key_pressed(egui::Key::Escape)) {
                ctx.memory_mut(|m| {
                    if let Some(id) = m.focused() {
                        m.surrender_focus(id);
                    }
                });
            }
            return; // arrows belong to the text field while typing
        }

        let (l, r, alt, shift) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::ArrowLeft),
                i.key_pressed(egui::Key::ArrowRight),
                i.modifiers.alt,
                i.modifiers.shift,
            )
        });
        if !l && !r {
            return;
        }
        if alt {
            if self.boundaries().get(self.cursor).is_none() {
                return;
            }
            let step = if shift { 20.0 } else { 5.0 };
            let delta = if l { -step } else { step };
            self.adjust_current(delta);
            self.save();
            self.bake_dirty = true;
        } else if l {
            self.cursor = self.cursor.saturating_sub(1);
        } else {
            let max = self.boundaries().len().saturating_sub(1);
            self.cursor = (self.cursor + 1).min(max);
        }
    }

    /// Click on the canvas: place the pair cursor at the nearest boundary.
    fn set_cursor_from_point(
        &mut self,
        pos: Pos2,
        origin: Pos2,
        baseline0: f32,
        line_h: f32,
        origins: &[Vec<f32>],
    ) {
        if self.lines.is_empty() {
            return;
        }
        let li = (((pos.y - origin.y - MARGIN) / line_h).floor() as i32)
            .clamp(0, self.lines.len() as i32 - 1) as usize;
        let glyphs = &self.lines[li];
        if glyphs.len() < 2 {
            return;
        }
        let ox = origin.x + MARGIN;
        let bds: Vec<(usize, usize)> = self.boundaries().to_vec();
        let mut best: Option<(f32, usize)> = None;
        for (pi, &(l, i)) in bds.iter().enumerate() {
            if l != li {
                continue;
            }
            let glyphs = &self.lines[l];
            if i + 1 >= glyphs.len() {
                continue;
            }
            let delta = self.table.get(&glyphs[i].name, &glyphs[i + 1].name) as f32;
            let bx = ox + (origins[l][i] + glyphs[i].x_adv + delta * 0.5) * SCALE;
            let d = (pos.x - bx).abs();
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, pi));
            }
        }
        if let Some((_, pi)) = best {
            self.cursor = pi;
        }
    }

    /// Display label for the current boundary: in alphasyllabary mode the two
    /// syllables ("ρι | μ"), otherwise the two adjacent glyphs.
    fn boundary_label(&self) -> String {
        let Some((l, r, _)) = self.current_pair() else {
            return String::new();
        };
        if !self.abugida {
            return format!("{} | {}", pretty(l), pretty(r));
        }
        let Some(&(li, i)) = self.boundaries().get(self.cursor) else {
            return String::new();
        };
        let glyphs = &self.lines[li];
        if i + 1 >= glyphs.len() {
            return String::new();
        }
        // left syllable: base at `start`, marks through i
        let mut start = i;
        while start > 0 && glyphs[start].x_adv == 0.0 {
            start -= 1;
        }
        let mut left = pretty(&glyphs[start].name).to_string();
        for g in &glyphs[start + 1..=i] {
            left.push_str(sign_char(&g.name));
        }
        // right syllable: base at i+1 plus its marks
        let mut right = pretty(&glyphs[i + 1].name).to_string();
        let mut j = i + 2;
        while j < glyphs.len() && glyphs[j].x_adv == 0.0 {
            right.push_str(sign_char(&glyphs[j].name));
            j += 1;
        }
        format!("{left} | {right}")
    }

    /// Draw the typeset canvas.
    fn canvas(&mut self, ui: &mut egui::Ui) {
        let bytes = self.font_bytes.clone();
        let Ok(face) = ttf_parser::Face::parse(&bytes, 0) else {
            ui.centered_and_justified(|ui| ui.label("no font loaded"));
            return;
        };
        let color = ui.visuals().text_color();
        let line_h = LINE_STEP * SCALE;
        let baseline0 = MARGIN + ASC * SCALE;

        // content size
        let mut max_w = 0.0f32;
        let mut origins: Vec<Vec<f32>> = Vec::with_capacity(self.lines.len());
        for li in 0..self.lines.len() {
            let xs = self.line_origins(li);
            if let (Some(&last), Some(g)) = (xs.last(), self.lines[li].last()) {
                max_w = max_w.max(last + g.x_adv);
            }
            origins.push(xs);
        }
        let content = egui::vec2(
            MARGIN * 2.0 + max_w * SCALE,
            MARGIN * 2.0 + line_h * self.lines.len() as f32,
        );

        egui::ScrollArea::both().show(ui, |ui| {
            let (resp, painter) =
                ui.allocate_painter(content.max(ui.available_size()), Sense::click());
            let origin = resp.rect.min;
            if resp.clicked() {
                if let Some(pos) = resp.interact_pointer_pos() {
                    self.set_cursor_from_point(pos, origin, baseline0, line_h, &origins);
                }
            }

            // glyph outlines -> one mesh
            let mut buffers: lyon::tessellation::VertexBuffers<Pos2, u32> =
                lyon::tessellation::VertexBuffers::new();
            let mut tess = lyon::tessellation::FillTessellator::new();
            for (li, glyphs) in self.lines.iter().enumerate() {
                let base_y = origin.y + baseline0 + li as f32 * line_h;
                for (gi, g) in glyphs.iter().enumerate() {
                    let Some(path) = glyph_path(&face, g.gid) else {
                        continue;
                    };
                    let gx = origin.x + MARGIN + (origins[li][gi] + g.x_off) * SCALE;
                    let gy = base_y - g.y_off * SCALE;
                    let mut builder = lyon::tessellation::BuffersBuilder::new(
                        &mut buffers,
                        |v: lyon::tessellation::FillVertex| {
                            let p = v.position();
                            Pos2::new(gx + p.x * SCALE, gy - p.y * SCALE)
                        },
                    );
                    let opts = lyon::tessellation::FillOptions::default()
                        .with_fill_rule(lyon::tessellation::FillRule::NonZero);
                    let _ = tess.tessellate_path(&path, &opts, &mut builder);
                }
            }
            if !buffers.vertices.is_empty() {
                let mut mesh = egui::Mesh::default();
                mesh.vertices = buffers
                    .vertices
                    .iter()
                    .map(|p| egui::epaint::Vertex {
                        pos: *p,
                        uv: egui::epaint::WHITE_UV,
                        color,
                    })
                    .collect();
                mesh.indices = buffers.indices.clone();
                painter.add(egui::Shape::mesh(mesh));
            }

            // boundary cursor for the current pair
            if let Some(&(li, i)) = self.boundaries().get(self.cursor) {
                if let Some(glyphs) = self.lines.get(li) {
                    if i + 1 < glyphs.len() {
                        let delta = self.table.get(&glyphs[i].name, &glyphs[i + 1].name) as f32;
                        let bx = origin.x
                            + MARGIN
                            + (origins[li][i] + glyphs[i].x_adv + delta * 0.5) * SCALE;
                        let base_y = origin.y + baseline0 + li as f32 * line_h;
                        let top = base_y - (ASC + 120.0) * SCALE;
                        let bot = base_y + 90.0 * SCALE;
                        painter.line_segment(
                            [Pos2::new(bx, top), Pos2::new(bx, bot)],
                            Stroke::new(2.0, ACCENT),
                        );
                        let tri = egui::vec2(7.0, 7.0);
                        painter.rect_filled(
                            Rect::from_center_size(Pos2::new(bx, top - 4.0), tri),
                            1.0,
                            ACCENT,
                        );
                        painter.rect_filled(
                            Rect::from_center_size(Pos2::new(bx, bot + 4.0), tri),
                            1.0,
                            ACCENT,
                        );
                    }
                }
            }
        });
    }
}

fn glyph_path(face: &ttf_parser::Face, gid: u16) -> Option<lyon::path::Path> {
    struct B {
        b: lyon::path::path::Builder,
    }
    impl ttf_parser::OutlineBuilder for B {
        fn move_to(&mut self, x: f32, y: f32) {
            self.b.begin(lyon::math::point(x, y));
        }
        fn line_to(&mut self, x: f32, y: f32) {
            self.b.line_to(lyon::math::point(x, y));
        }
        fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
            self.b.quadratic_bezier_to(
                lyon::math::point(x1, y1),
                lyon::math::point(x, y),
            );
        }
        fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
            self.b.cubic_bezier_to(
                lyon::math::point(x1, y1),
                lyon::math::point(x2, y2),
                lyon::math::point(x, y),
            );
        }
        fn close(&mut self) {
            self.b.end(true);
        }
    }
    let mut b = B {
        b: lyon::path::Path::builder(),
    };
    face.outline_glyph(ttf_parser::GlyphId(gid), &mut b)?;
    Some(b.b.build())
}

fn default_text() -> String {
    "καλημέρα φίλε μου τι κάνεις\n\
     ρι γρι ψι και είναι αυτό ευχαριστώ\n\
     βλγδζθκμνξπρστφχψ λλ κκ\n\
     α ε ι ο ου"
        .to_string()
}

impl eframe::App for KernApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_keys(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if self.dirty {
            self.reshape();
        }
        let editing = ui.ctx().memory(|m| m.focused().is_some());

        egui::Panel::top("editor").show(ui, |ui| {
            ui.add_space(6.0);
            ui.label(
                RichText::new("TEXT  (type here — Tab/Esc returns to kerning)")
                    .small()
                    .weak(),
            );
            let r = ui.add(
                egui::TextEdit::multiline(&mut self.text)
                    .desired_rows(4)
                    .desired_width(f32::INFINITY)
                    .font(egui::FontId::proportional(20.0)),
            );
            if r.changed() {
                self.dirty = true;
            }
            ui.add_space(6.0);
        });

        egui::Panel::bottom("hud").show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let mut mode = self.abugida;
                if ui
                    .checkbox(&mut mode, RichText::new("alphasyllabary").small())
                    .on_hover_text("kern syllables (consonant+sign) as units; off = plain glyph pairs")
                    .changed()
                {
                    self.abugida = mode;
                    self.clamp_cursor();
                }
                ui.separator();
                if self.current_pair().is_some() {
                    let label = self.boundary_label();
                    let v = self.current_value();
                    ui.label(
                        RichText::new(format!("{}   → {:+}", label, v as i64))
                            .monospace()
                            .size(16.0)
                            .color(ACCENT),
                    );
                    ui.separator();
                }
                if editing {
                    ui.label(RichText::new("typing — Tab/Esc to kern").weak());
                } else {
                    ui.label(
                        RichText::new("←→ walk pairs · Alt+←→ nudge ±5 · Alt+Shift ±20 · click to place · Ctrl+S bake · F5 reload")
                            .weak(),
                    );
                }
                if ui
                    .button("Bake to font")
                    .on_hover_text("rebuild the TTF with these pairs and reinstall it (Ctrl+S; also automatic on quit)")
                    .clicked()
                {
                    self.bake();
                }
                if !self.status.is_empty() {
                    ui.separator();
                    ui.label(RichText::new(&self.status).weak().small());
                }
            });
            ui.add_space(4.0);
        });

        egui::CentralPanel::default().show(ui, |ui| {
            self.canvas(ui);
        });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.bake_dirty {
            self.bake();
        }
    }
}

/// Vowel-sign characters for the syllable labels.
fn sign_char(name: &str) -> &'static str {
    match name {
        "sg_a" | "sg_a_tonos" => "α",
        "sg_e" | "sg_e_tonos" => "ε",
        "sg_i" | "sg_i_u" | "sg_i_u_dial" | "sg_i_eta" | "sg_i_tonos" | "sg_i_dial" => "ι",
        "sg_o" | "sg_o_omega" | "sg_o_tonos" | "sg_o_wtonos" => "ο",
        "sg_ou" => "ου",
        _ => "",
    }
}

/// Friendly labels for the internal glyph names in the HUD.
fn pretty(name: &str) -> &str {
    match name {
        "b" => "β",
        "l" => "λ",
        "g" => "γ",
        "d" => "δ",
        "x" => "ξ",
        "th" => "θ",
        "k" => "κ",
        "m" => "μ",
        "n" => "ν",
        "z" => "ζ",
        "p" => "π",
        "r" => "ρ",
        "s" => "σ",
        "t" => "τ",
        "ph" => "φ",
        "kh" => "χ",
        "ps" => "ψ",
        "carrier" => "carrier",
        "sg_a" | "sg_a_tonos" => "sign α",
        "sg_e" | "sg_e_tonos" => "sign ε",
        "sg_i" | "sg_i_u" | "sg_i_u_dial" | "sg_i_eta" | "sg_i_tonos" | "sg_i_dial" => {
            "sign ι"
        }
        "sg_o" | "sg_o_omega" | "sg_o_tonos" | "sg_o_wtonos" => "sign ο",
        "sg_ou" => "sign ου",
        "cp_a" => "α",
        "cp_e" => "ε",
        "cp_i" => "ι",
        "cp_o" => "ο",
        "cp_ou" => "ου",
        "gem" => "gemination dots",
        "space" => "space",
        other => other,
    }
}
