#![windows_subsystem = "windows"]

mod desktop;
mod media;
use arboard::{Clipboard, ImageData};
use desktop::Desktop;
use eframe::egui::{self, Color32, Pos2, Rect, Vec2};
use image::{Rgba, RgbaImage};
use std::{
    borrow::Cow, collections::HashSet, path::PathBuf,
    sync::mpsc::{self, Receiver}, time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq)]
enum Shape { Rectangle, Window, Full, Freeform }
impl Shape {
    fn name(self) -> &'static str {
        match self {
            Self::Rectangle => "Hình chữ nhật", Self::Window => "Cửa sổ",
            Self::Full => "Toàn màn hình", Self::Freeform => "Vẽ tự do",
        }
    }
}

struct Selection {
    desktop: Desktop,
    texture: egui::TextureHandle,
    mode: Shape,
    points: Vec<[f32; 2]>,
    placed: bool,
}
enum Outcome { Cancel, Area([i32; 4]), Polygon(Vec<[f32; 2]>) }
enum Job { Text(Result<String, String>), Video(Result<Option<(PathBuf, Option<RgbaImage>)>, String>) }
struct Capture {
    shape: Shape,
    video_mode: bool,
    seconds: u64,
    pending: Option<Instant>,
    selector: Option<Selection>,
    receiver: Option<Receiver<Job>>,
    photo: Option<RgbaImage>,
    preview: Option<egui::TextureHandle>,
    video: Option<PathBuf>,
    ocr: Option<String>,
    status: String,
    edit: bool,
    highlight: bool,
    ink: Color32,
    thickness: f32,
    stroke: Vec<[f32; 2]>,
    undo: Option<RgbaImage>,
    clipboard: Option<Clipboard>,
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions { viewport: egui::ViewportBuilder::default()
        .with_inner_size([650.0, 390.0]).with_min_inner_size([580.0, 280.0]), ..Default::default() };
    eframe::run_native("WinRust Capture", options, Box::new(|cc| {
        let mut style = (*cc.egui_ctx.style()).clone();
        style.visuals = egui::Visuals::dark();
        style.visuals.panel_fill = Color32::from_rgb(19, 32, 35);
        style.visuals.selection.bg_fill = Color32::from_rgb(21, 111, 96);
        cc.egui_ctx.set_style(style);
        if let Some(dir) = std::env::var_os("WINDIR") {
            let font = PathBuf::from(dir).join("Fonts").join("segoeui.ttf");
            if let Ok(bytes) = std::fs::read(font) {
                let mut fonts = egui::FontDefinitions::default();
                let name = "Segoe UI".to_owned();
                fonts.font_data.insert(name.clone(), egui::FontData::from_owned(bytes).into());
                fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0, name);
                cc.egui_ctx.set_fonts(fonts);
            }
        }
        Ok(Box::new(Capture {
            shape: Shape::Rectangle, video_mode: false, seconds: 0, pending: None, selector: None,
            receiver: None, photo: None, preview: None, video: None, ocr: None,
            status: "Bấm Chụp mới rồi kéo chuột để chọn vùng.".into(),
            edit: false, highlight: false, ink: Color32::from_rgb(102, 224, 187), thickness: 5.0,
            stroke: Vec::new(), undo: None, clipboard: Clipboard::new().ok(),
        }))
    }))
}

fn texture(ctx: &egui::Context, name: &str, image: &RgbaImage) -> egui::TextureHandle {
    let limit = ctx.input(|i| i.max_texture_side).max(1) as u32;
    let (w, h) = image.dimensions();
    let long = w.max(h);
    let resized = (long > limit).then(|| image::imageops::resize(image,
        ((w as u64 * limit as u64 / long as u64) as u32).max(1),
        ((h as u64 * limit as u64 / long as u64) as u32).max(1), image::imageops::FilterType::Triangle));
    let image = resized.as_ref().unwrap_or(image);
    ctx.load_texture(name, egui::ColorImage::from_rgba_unmultiplied(
        [image.width() as usize, image.height() as usize], image.as_raw()), egui::TextureOptions::LINEAR)
}

impl Capture {
    fn begin(&mut self, ctx: &egui::Context) {
        self.pending = Some(Instant::now() + Duration::from_millis(220) + Duration::from_secs(self.seconds));
        ctx.request_repaint_after(Duration::from_millis(220) + Duration::from_secs(self.seconds));
    }

    fn restore(ctx: &egui::Context) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    fn replace_photo(&mut self, ctx: &egui::Context, photo: RgbaImage) {
        self.preview = Some(texture(ctx, "capture", &photo));
        self.photo = Some(photo);
        self.video = None;
        self.ocr = None;
        self.undo = None;
        self.stroke.clear();
        self.status.clear();
    }

    fn launch_pending(&mut self, ctx: &egui::Context) {
        let Some(due) = self.pending else { return };
        if let Some(remaining) = due.checked_duration_since(Instant::now()) {
            ctx.request_repaint_after(remaining);
            return;
        }
        self.pending = None;
        if self.video_mode {
            desktop::root_visible(false, false);
            let (tx, rx) = mpsc::channel();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let result = media::record().map(|recording| recording.map(|file| {
                    let image = media::thumbnail(&file).ok();
                    (file, image)
                })).map_err(|e| e.to_string());
                let _ = tx.send(Job::Video(result));
                desktop::root_visible(true, true);
                ctx.request_repaint();
            });
            self.receiver = Some(rx);
        } else {
            // The root remains visible during the timer and while the selector is active,
            // so winit can deliver redraws. Hide only for the snapshot itself.
            desktop::root_visible(false, false);
            std::thread::sleep(Duration::from_millis(80));
            let snapshot = Desktop::grab();
            desktop::root_visible(true, false);
            match snapshot {
                Ok(desktop) if self.shape == Shape::Full => {
                    self.replace_photo(ctx, desktop.image);
                    Self::restore(ctx);
                }
                Ok(desktop) => {
                    let texture = texture(ctx, "desktop snapshot", &desktop.image);
                    self.selector = Some(Selection { desktop, texture, mode: self.shape, points: vec![], placed: false });
                }
                Err(e) => { self.status = e.into(); Self::restore(ctx); }
            }
        }
    }

    fn read_text(&mut self, ctx: &egui::Context) {
        let Some(image) = self.photo.clone() else { return };
        let (tx, rx) = mpsc::channel();
        self.receiver = Some(rx);
        self.status = "Đang đọc văn bản…".into();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Job::Text(media::ocr(&image).map_err(|err| err.to_string())));
            ctx.request_repaint();
        });
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let Some(receiver) = &self.receiver else { return };
        let job = match receiver.try_recv() {
            Ok(job) => Some(job),
            Err(mpsc::TryRecvError::Disconnected) => {
                self.receiver = None;
                self.status = "Tác vụ chụp hoặc OCR đã dừng.".into();
                Self::restore(ctx);
                return;
            }
            Err(mpsc::TryRecvError::Empty) => { ctx.request_repaint_after(Duration::from_millis(250)); return; }
        };
        self.receiver = None;
        match job {
            Some(Job::Text(Ok(text))) => {
                self.status.clear();
                self.ocr = Some(text);
            }
            Some(Job::Text(Err(e))) => self.status = format!("Không đọc được văn bản: {e}"),
            Some(Job::Video(result)) => {
                match result {
                    Ok(Some((file, thumbnail))) => {
                        self.preview = thumbnail.as_ref().map(|img| texture(ctx, "video preview", img));
                        self.photo = None;
                        self.ocr = None;
                        self.undo = None;
                        self.video = Some(file);
                        self.status = "Đã lưu video. Bấm Phát video để xem lại.".into();
                    }
                    Ok(None) => self.status = "Không có bản quay mới.".into(),
                    Err(e) => self.status = format!("Không quay được: {e}"),
                }
                Self::restore(ctx);
            }
            None => {}
        }
    }

    fn copy_image(&mut self) {
        if let (Some(photo), Some(clipboard)) = (&self.photo, &mut self.clipboard) {
            self.status = match clipboard.set_image(ImageData { width: photo.width() as usize,
                height: photo.height() as usize, bytes: Cow::Borrowed(photo.as_raw()) }) {
                Ok(()) => "Đã sao chép ảnh.".into(), Err(e) => e.to_string(),
            };
        }
    }

    fn save_image(&mut self) {
        let Some(photo) = &self.photo else { return };
        if let Some(path) = rfd::FileDialog::new().add_filter("PNG", &["png"]).set_file_name("Screenshot.png").save_file() {
            self.status = match photo.save_with_format(path, image::ImageFormat::Png) {
                Ok(()) => "Đã lưu ảnh.".into(), Err(e) => e.to_string(),
            };
        }
    }
}
impl eframe::App for Capture {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.launch_pending(ctx);
        self.poll(ctx);
        if let Some(selection) = &mut self.selector {
            let base = ctx.pixels_per_point().max(1.0);
            let id = egui::ViewportId::from_hash_of("capture overlay");
            let image = &selection.desktop.image;
            let builder = egui::ViewportBuilder::default().with_title("WinRust Capture — Select")
                .with_decorations(false).with_always_on_top().with_taskbar(false)
                .with_position(Pos2::new(selection.desktop.origin[0] as f32 / base, selection.desktop.origin[1] as f32 / base))
                .with_inner_size(Vec2::new(image.width() as f32 / base, image.height() as f32 / base));
            let result = ctx.show_viewport_immediate(id, builder, |ctx, _| selection.draw(ctx));
            if let Some(result) = result {
                let selection = self.selector.take().unwrap();
                let photo = match result {
                    Outcome::Area(area) => crop(selection.desktop.image, area),
                    Outcome::Polygon(points) => crop_freeform(selection.desktop.image, &points),
                    Outcome::Cancel => None,
                };
                if let Some(photo) = photo { self.replace_photo(ctx, photo); }
                Self::restore(ctx);
            }
        }

        egui::TopBottomPanel::top("tools").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(self.pending.is_none() && self.selector.is_none() && self.receiver.is_none(),
                    egui::Button::new(if self.video_mode { "＋ Quay mới" } else { "＋ Chụp mới" })
                    .fill(Color32::from_rgb(21, 111, 96))).clicked() { self.begin(ctx); }
                ui.selectable_value(&mut self.video_mode, false, "Ảnh");
                ui.selectable_value(&mut self.video_mode, true, "Video");
                ui.separator();
                if let Some(due) = self.pending {
                    let remaining = due.saturating_duration_since(Instant::now()).as_secs_f32().ceil() as u64;
                    ui.label(format!("Còn {remaining} giây"));
                    ctx.request_repaint_after(Duration::from_millis(100));
                }
                ui.add_enabled_ui(!self.video_mode, |ui| {
                    egui::ComboBox::from_id_salt("shape").selected_text(self.shape.name()).show_ui(ui, |ui| {
                        for mode in [Shape::Rectangle, Shape::Window, Shape::Full, Shape::Freeform] {
                            ui.selectable_value(&mut self.shape, mode, mode.name());
                        }
                    });
                });
                egui::ComboBox::from_id_salt("delay")
                    .selected_text(if self.seconds == 0 { "Không hẹn".into() } else { format!("{} giây", self.seconds) })
                    .show_ui(ui, |ui| {
                        for seconds in [0, 3, 5, 10] {
                            ui.selectable_value(&mut self.seconds, seconds,
                                if seconds == 0 { "Không hẹn".into() } else { format!("{seconds} giây") });
                        }
                    });
            });
        });

        egui::TopBottomPanel::bottom("actions").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                if self.photo.is_some() {
                    if ui.button("Sao chép ảnh").clicked() { self.copy_image(); }
                    if ui.button("Lưu PNG").clicked() { self.save_image(); }
                    if ui.add_enabled(self.receiver.is_none(), egui::Button::new("Lấy văn bản")).clicked() {
                        self.read_text(ctx);
                    }
                    ui.toggle_value(&mut self.edit, "Vẽ");
                }
                if let Some(path) = &self.video {
                    if ui.button("Phát video").clicked() {
                        if let Err(e) = media::play(path) { self.status = e.to_string(); }
                    }
                }
                if !self.status.is_empty() { ui.label(&self.status); }
            });
            if self.edit && self.photo.is_some() {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.highlight, false, "Bút");
                    ui.selectable_value(&mut self.highlight, true, "Tô sáng");
                    ui.color_edit_button_srgba(&mut self.ink);
                    ui.add(egui::Slider::new(&mut self.thickness, 1.0_f32..=35.0).text("Độ dày"));
                    if ui.add_enabled(self.undo.is_some(), egui::Button::new("Hoàn tác")).clicked() {
                        if let Some(img) = self.undo.take() {
                            self.preview = Some(texture(ctx, "capture", &img));
                            self.photo = Some(img);
                        }
                    }
                });
            }
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            let Some(preview) = &self.preview else {
                ui.centered_and_justified(|ui| {
                    ui.label(if self.video.is_some() { "Bản quay đã lưu." } else { "Chọn Ảnh hoặc Video, rồi bấm nút tạo mới." });
                });
                return;
            };
            let source_size = self.photo.as_ref().map(|p| Vec2::new(p.width() as f32, p.height() as f32))
                .unwrap_or_else(|| preview.size_vec2());
            let available = ui.available_size().max(Vec2::splat(1.0));
            let fit = (available.x / source_size.x).min(available.y / source_size.y);
            let rect = Rect::from_center_size(ui.max_rect().center(), source_size * fit);
            let response = ui.interact(rect, ui.id().with("picture"), egui::Sense::drag());
            let painter = ui.painter().with_clip_rect(rect);
            painter.image(preview.id(), rect, full_uv(), Color32::WHITE);
            if self.edit && self.photo.is_some() {
                let into_image = |p: Pos2| [(p.x - rect.min.x) / fit, (p.y - rect.min.y) / fit];
                if response.drag_started() {
                    self.stroke.clear();
                    if let Some(p) = ctx.input(|i| i.pointer.press_origin()) { self.stroke.push(into_image(p)); }
                }
                if response.dragged() {
                    if let Some(p) = response.interact_pointer_pos() {
                        let p = into_image(p);
                        if self.stroke.last().copied() != Some(p) { self.stroke.push(p); }
                    }
                }
                if response.drag_stopped() && !self.stroke.is_empty() {
                    let photo = self.photo.as_mut().unwrap();
                    self.undo = Some(photo.clone());
                    annotate(photo, &self.stroke, self.ink, self.thickness, self.highlight);
                    self.preview = Some(texture(ctx, "capture", photo));
                    self.ocr = None;
                    self.stroke.clear();
                } else if self.stroke.len() > 1 {
                    let points = self.stroke.iter().map(|p| rect.min + Vec2::new(p[0], p[1]) * fit).collect();
                    let (width, color) = if self.highlight {
                        (self.thickness * 3.0, Color32::from_rgba_unmultiplied(self.ink.r(), self.ink.g(), self.ink.b(), 110))
                    } else { (self.thickness, self.ink) };
                    painter.add(egui::Shape::line(points, egui::Stroke::new((width * fit).max(1.0), color)));
                }
            }
        });

        if let Some(text) = &mut self.ocr {
            let mut open = true;
            egui::Window::new("Văn bản từ ảnh").open(&mut open).default_width(450.0).show(ctx, |ui| {
                if text.is_empty() { ui.label("Không tìm thấy văn bản."); }
                egui::ScrollArea::vertical().max_height(290.0).show(ui, |ui| {
                    ui.add(egui::TextEdit::multiline(text).desired_width(425.0).desired_rows(7));
                });
                if ui.add_enabled(!text.is_empty(), egui::Button::new("Sao chép văn bản")).clicked() {
                    ctx.copy_text(text.clone());
                }
            });
            if !open { self.ocr = None; }
        }
    }
}

fn full_uv() -> Rect { Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)) }

impl Selection {
    fn draw(&mut self, ctx: &egui::Context) -> Option<Outcome> {
        let mut result = None;
        if !self.placed {
            self.placed = desktop::place_overlay(self.desktop.origin, [self.desktop.image.width(), self.desktop.image.height()]);
            if !self.placed { ctx.request_repaint(); }
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape) || i.viewport().close_requested()) {
            return Some(Outcome::Cancel);
        }
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
            let (response, painter) = ui.allocate_painter(ui.available_size(), egui::Sense::click_and_drag());
            let rect = response.rect;
            painter.image(self.texture.id(), rect, full_uv(), Color32::WHITE);
            painter.rect_filled(rect, 0.0, Color32::from_black_alpha(115));
            let dimensions = [self.desktop.image.width() as f32, self.desktop.image.height() as f32];
            let to_image = |p: Pos2| [
                ((p.x - rect.left()) / rect.width()).clamp(0.0_f32, 1.0) * dimensions[0],
                ((p.y - rect.top()) / rect.height()).clamp(0.0_f32, 1.0) * dimensions[1],
            ];
            let to_view = |p: [f32; 2]| Pos2::new(rect.left() + p[0] * rect.width() / dimensions[0],
                rect.top() + p[1] * rect.height() / dimensions[1]);
            let mut region = None;
            if self.mode == Shape::Window {
                if let Some(pointer) = response.hover_pos() {
                    let [x, y] = to_image(pointer);
                    let [ox, oy] = self.desktop.origin;
                    let (x, y) = (x as i32 + ox, y as i32 + oy);
                    region = self.desktop.windows.iter().find(|[l,t,r,b]| x >= *l && x < *r && y >= *t && y < *b)
                        .map(|[l,t,r,b]| [l - ox, t - oy, r - ox, b - oy]);
                }
                if response.clicked() { result = region.map(Outcome::Area); }
            } else {
                if response.drag_started() {
                    self.points.clear();
                    if let Some(p) = ctx.input(|i| i.pointer.press_origin()) { self.points.push(to_image(p)); }
                }
                if response.dragged() || response.drag_stopped() {
                    if let Some(p) = response.interact_pointer_pos() {
                        let p = to_image(p);
                        if self.mode == Shape::Rectangle { self.points.truncate(1); }
                        if self.points.last().copied() != Some(p) { self.points.push(p); }
                    }
                }
                if self.mode == Shape::Freeform {
                    if self.points.len() > 1 {
                        painter.add(egui::Shape::line(self.points.iter().copied().map(to_view).collect(),
                            egui::Stroke::new(2.0, Color32::LIGHT_GREEN)));
                    }
                    if response.drag_stopped() && self.points.len() > 2 {
                        result = Some(Outcome::Polygon(std::mem::take(&mut self.points)));
                    }
                } else if let (Some(a), Some(b)) = (self.points.first(), self.points.last()) {
                    region = Some([a[0].min(b[0]).floor() as i32, a[1].min(b[1]).floor() as i32,
                        a[0].max(b[0]).ceil() as i32, a[1].max(b[1]).ceil() as i32]);
                    if response.drag_stopped() { result = region.map(Outcome::Area); }
                }
            }
            if let Some([l,t,r,b]) = region {
                let uv = Rect::from_min_max(Pos2::new(l as f32 / dimensions[0], t as f32 / dimensions[1]),
                    Pos2::new(r as f32 / dimensions[0], b as f32 / dimensions[1])).intersect(full_uv());
                let selected = Rect::from_min_max(to_view([uv.left() * dimensions[0], uv.top() * dimensions[1]]),
                    to_view([uv.right() * dimensions[0], uv.bottom() * dimensions[1]]));
                if selected.is_positive() {
                    painter.image(self.texture.id(), selected, uv, Color32::WHITE);
                    painter.rect_stroke(selected, 0.0, egui::Stroke::new(2.0, Color32::LIGHT_GREEN), egui::StrokeKind::Inside);
                }
            }
            painter.text(rect.min + Vec2::new(16.0, 16.0), egui::Align2::LEFT_TOP,
                if self.mode == Shape::Window { "Bấm chọn cửa sổ · Esc để hủy" } else { "Kéo để chọn vùng · Esc để hủy" },
                egui::FontId::proportional(16.0), Color32::WHITE);
        });
        result
    }
}

fn crop(mut image: RgbaImage, [l,t,r,b]: [i32; 4]) -> Option<RgbaImage> {
    let (w,h) = (image.width() as i32, image.height() as i32);
    let (l,t,r,b) = (l.clamp(0,w), t.clamp(0,h), r.clamp(0,w), b.clamp(0,h));
    (r - l > 1 && b - t > 1).then(|| image::imageops::crop(&mut image, l as u32, t as u32,
        (r-l) as u32, (b-t) as u32).to_image())
}

fn crop_freeform(image: RgbaImage, points: &[[f32; 2]]) -> Option<RgbaImage> {
    let l = points.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min).floor() as i32;
    let t = points.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min).floor() as i32;
    let r = points.iter().map(|p| p[0]).fold(0.0_f32, f32::max).ceil() as i32;
    let b = points.iter().map(|p| p[1]).fold(0.0_f32, f32::max).ceil() as i32;
    let mut image = crop(image, [l,t,r,b])?;
    let mut xs = Vec::with_capacity(points.len());
    for (y, row) in image.rows_mut().enumerate() {
        let y = y as f32 + t as f32 + 0.5;
        xs.clear();
        for ([ax, ay], [bx, by]) in points.iter().copied().zip(points.iter().copied().cycle().skip(1)) {
            if (ay > y) != (by > y) { xs.push(ax + (y - ay) * (bx - ax) / (by - ay)); }
        }
        xs.sort_by(f32::total_cmp);
        let mut edges = xs.iter().peekable();
        let mut inside = false;
        for (x, pixel) in row.enumerate() {
            let x = x as f32 + l as f32 + 0.5;
            while edges.peek().is_some_and(|edge| **edge <= x) {
                edges.next();
                inside = !inside;
            }
            if !inside { *pixel = Rgba([0,0,0,0]); }
        }
    }
    Some(image)
}

fn annotate(image: &mut RgbaImage, points: &[[f32; 2]], color: Color32, thickness: f32, highlight: bool) {
    let radius = thickness * if highlight { 1.5 } else { 0.5 };
    let mut covered = HashSet::new();
    let mut stamp = |[x,y]: [f32;2]| {
        let x = x.clamp(0.0, image.width() as f32 - 1.0);
        let y = y.clamp(0.0, image.height() as f32 - 1.0);
        for py in ((y - radius).floor() as i32).max(0)..=((y + radius).ceil() as i32).min(image.height() as i32 - 1) {
            for px in ((x - radius).floor() as i32).max(0)..=((x + radius).ceil() as i32).min(image.width() as i32 - 1) {
                if (px as f32 - x).hypot(py as f32 - y) <= radius { covered.insert((px as u32, py as u32)); }
            }
        }
    };
    if let Some(&first) = points.first() { stamp(first); }
    for segment in points.windows(2) {
        let [a,b] = [segment[0], segment[1]];
        let count = ((b[0]-a[0]).hypot(b[1]-a[1]) / (radius * 0.5).max(0.5)).ceil() as usize;
        for i in 1..=count {
            let t = i as f32 / count as f32;
            stamp([a[0] + (b[0]-a[0])*t, a[1] + (b[1]-a[1])*t]);
        }
    }
    let alpha = if highlight { 110u16 } else { 255u16 };
    for (x,y) in covered {
        let old = image.get_pixel_mut(x,y);
        for (channel, ink) in [color.r(), color.g(), color.b()].into_iter().enumerate() {
            old[channel] = ((old[channel] as u16 * (255-alpha) + ink as u16 * alpha) / 255) as u8;
        }
        old[3] = old[3].max(alpha as u8);
    }
}
