//! Windows dashboard, conversion worker and loopback session.
use crate::{archive_server::Session, manager::{self, Config, Generated}, files::output_path};
use eframe::egui;
use crate::update_check::{Check, RELEASES};
use std::{collections::BTreeSet, path::{Path, PathBuf}, sync::mpsc::{self, Receiver, TryRecvError}, time::{Duration, Instant}};

struct Preview {
    report: manager::Report,
    approve: mpsc::Sender<manager::Report>,
}
enum JobResult {
    Review(Preview),
    Finished(Result<Generated, String>),
}

pub fn run(initial: Option<PathBuf>) -> eframe::Result {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/app-icon.png"))
        .expect("valid embedded app icon");
    let loaded = manager::load_config().map_err(|e| e.to_string());
    let initial_size = loaded.as_ref().map(Config::initial_window_size).unwrap_or([900.0, 740.0]);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size(initial_size).with_min_inner_size([680.0, 540.0]).with_icon(icon),
        ..Default::default()
    };
    eframe::run_native("Record archive tool", options, Box::new(move |cc| {
        install_fonts(&cc.egui_ctx);
        Ok(Box::new(ManagerApp::new(&cc.egui_ctx, initial, loaded)))
    }))
}

fn install_fonts(ctx: &egui::Context) {
    let windows = std::env::var_os("WINDIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    ctx.set_fonts(system_font_definitions(&windows.join("Fonts")));
}

fn bundled_font_definitions() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::empty();
    // Select only the three retained fonts, preserving egui 0.31.1's order and emoji scale.
    for (name, bytes, scale) in [
        ("Hack", epaint_default_fonts::HACK_REGULAR, 1.0),
        ("Ubuntu-Light", epaint_default_fonts::UBUNTU_LIGHT, 1.0),
        ("NotoEmoji-Regular", epaint_default_fonts::NOTO_EMOJI_REGULAR, 0.81),
    ] {
        let data = egui::FontData::from_static(bytes).tweak(egui::FontTweak {
            scale,
            ..Default::default()
        });
        fonts.font_data.insert(name.to_owned(), data.into());
    }
    fonts.families.insert(
        egui::FontFamily::Proportional,
        ["Ubuntu-Light", "NotoEmoji-Regular"].map(str::to_owned).to_vec(),
    );
    fonts.families.insert(
        egui::FontFamily::Monospace,
        ["Hack", "Ubuntu-Light", "NotoEmoji-Regular"].map(str::to_owned).to_vec(),
    );
    fonts
}

fn system_font_definitions(font_dir: &Path) -> egui::FontDefinitions {
    let mut fonts = bundled_font_definitions();
    // egui only searches registered fonts; retain the UI font and add system fallbacks.
    let groups: &[(&str, &[(&str, u32)])] = &[
        ("windows-korean", &[("malgun.ttf", 0), ("malgunbd.ttf", 0)]),
        ("windows-japanese", &[("YuGothM.ttc", 0), ("meiryo.ttc", 0), ("msgothic.ttc", 0)]),
        ("windows-symbols", &[("seguisym.ttf", 0)]),
        ("windows-emoji", &[("seguiemj.ttf", 0)]),
        ("windows-math", &[("cambria.ttc", 1)]),
    ];
    for &(key, candidates) in groups {
        for &(filename, index) in candidates {
            let Ok(bytes) = std::fs::read(font_dir.join(filename)) else { continue };
            let mut data = egui::FontData::from_owned(bytes);
            data.index = index;
            fonts.font_data.insert(key.to_owned(), data.into());
            for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                let names = fonts.families.entry(family.clone()).or_default();
                if key == "windows-korean" && family == egui::FontFamily::Proportional {
                    names.insert(0, key.to_owned());
                } else {
                    names.push(key.to_owned());
                }
            }
            break;
        }
    }
    fonts
}

#[cfg(test)]
mod font_tests {
    use super::*;

    #[test]
    fn available_fallbacks_keep_bundled_fonts_and_korean_priority() {
        let dir = tempfile::tempdir().unwrap();
        let defaults = bundled_font_definitions();
        // Registration test only; actual font parsing is exercised on Windows below.
        for filename in ["malgun.ttf", "meiryo.ttc", "seguisym.ttf", "seguiemj.ttf", "cambria.ttc"] {
            std::fs::write(dir.path().join(filename), b"test").unwrap();
        }
        let fonts = system_font_definitions(dir.path());
        let proportional = &fonts.families[&egui::FontFamily::Proportional];
        assert_eq!(proportional[0], "windows-korean");
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            let names = &fonts.families[&family];
            assert!(defaults.families[&family].iter().all(|name| names.contains(name)));
            for key in ["windows-korean", "windows-japanese", "windows-symbols", "windows-emoji", "windows-math"] {
                assert!(names.iter().any(|name| name == key));
            }
        }
        assert_eq!(fonts.font_data["windows-math"].index, 1);
    }

    #[test]
    fn missing_system_fonts_keep_three_bundled_fonts() {
        let dir = tempfile::tempdir().unwrap();
        let fonts = system_font_definitions(dir.path());
        assert!(egui::FontDefinitions::default().font_data.is_empty(), "default_fonts must be disabled");
        assert_eq!(fonts.font_data.len(), 3);
        assert_eq!(fonts.families[&egui::FontFamily::Proportional], ["Ubuntu-Light", "NotoEmoji-Regular"]);
        assert_eq!(fonts.families[&egui::FontFamily::Monospace], ["Hack", "Ubuntu-Light", "NotoEmoji-Regular"]);
        assert!(!fonts.font_data.contains_key("emoji-icon-font"));
        let ctx = egui::Context::default();
        ctx.set_fonts(fonts);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                assert!(ui.fonts(|fonts| fonts.has_glyph(&egui::FontId::proportional(12.0), '×')));
                ui.label("×");
            });
        });
    }

    #[test]
    fn path_editor_fits_normal_and_narrow_widths() {
        for width in [240.0, 420.0, 700.0] {
            let ctx = egui::Context::default();
            ctx.set_fonts(bundled_font_definitions());
            apply_theme(&ctx, false);
            let _ = ctx.run(egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 400.0))), ..Default::default() }, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let available = ui.available_width();
                    let path = Path::new(r"C:\Archive\A very long folder name\Record Tree_result.html");
                    let mut draft = path_text(Some(path));
                    let response = ui.scope(|ui| {
                        assert!(path_field(ui, "HTML 파일 경로", &mut draft, Some(path), PathKind::Html, true).is_none());
                    }).response;
                    assert!(response.rect.width() <= available + 2.0, "path row overflow: {} > {available}", response.rect.width());
                });
            });
        }
    }

    #[test]
    fn percentage_fits_progress_bar() {
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        for dark in [false, true] {
            apply_theme(&ctx, dark);
            for scale in [1.0, 1.25, 1.5] {
                ctx.set_pixels_per_point(scale);
                let output = ctx.run(egui::RawInput::default(), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| { conversion_progress(ui, 0.5625); });
                });
                assert!(output.shapes.iter().any(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text() == "56%" => {
                        let text = egui::Rect::from_min_size(t.pos, t.galley.size());
                        s.clip_rect.contains_rect(text.expand(2.0))
                    }
                    _ => false,
                }));
            }
        }
    }

    #[test]
    fn installed_system_fonts_can_render_a_frame() {
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.label("한글 日本語 ♡ ✧ 𝓐 𝟙 😀 × → ← ★");
            });
        });
    }
}

fn apply_theme(ctx: &egui::Context, dark: bool) {
    ctx.set_theme(if dark { egui::Theme::Dark } else { egui::Theme::Light });
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(10.0, 10.0);
    style.spacing.button_padding = egui::vec2(12.0, 8.0);
    style.spacing.interact_size = egui::vec2(44.0, 34.0);
    style.spacing.indent = 16.0;
    style.visuals = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };

    style.text_styles.insert(egui::TextStyle::Heading, egui::FontId::proportional(24.0));
    style.text_styles.insert(egui::TextStyle::Name("section".into()), egui::FontId::proportional(17.0));
    style.text_styles.insert(egui::TextStyle::Body, egui::FontId::proportional(14.0));
    style.text_styles.insert(egui::TextStyle::Button, egui::FontId::proportional(14.0));
    style.text_styles.insert(egui::TextStyle::Small, egui::FontId::proportional(12.0));

    let (panel, content, faint, border, text, muted, selected_bg, selected_stroke, active_bg, hover_bg, primary_fill, primary_stroke, danger, nav_selected) = if dark {
        (
            rgb(26, 28, 31), rgb(32, 35, 39), rgb(38, 41, 46), rgb(65, 72, 82), rgb(236, 239, 244), rgb(166, 172, 181),
            rgb(44, 94, 160), egui::Color32::WHITE, rgb(42, 46, 52), rgb(48, 52, 58), rgb(74, 137, 220), rgb(99, 158, 235),
            rgb(255, 153, 164), rgb(39, 60, 87)
        )
    } else {
        (
            rgb(243,243,243), egui::Color32::WHITE, rgb(248,248,248), rgb(213,213,213), rgb(32,32,32), rgb(96,96,96),
            rgb(230, 236, 243), rgb(88, 121, 155), rgb(235,235,235), rgb(241,241,241), rgb(225,237,248), rgb(116,155,188),
            rgb(164,38,44), rgb(232,237,244)
        )
    };

    style.visuals.override_text_color = Some(text);
    style.visuals.panel_fill = panel;
    style.visuals.window_fill = content;
    style.visuals.extreme_bg_color = content;
    style.visuals.faint_bg_color = faint;
    style.visuals.selection.bg_fill = selected_bg;
    style.visuals.selection.stroke = egui::Stroke::new(1.0_f32, selected_stroke);
    style.visuals.widgets.noninteractive.weak_bg_fill = content;
    style.visuals.widgets.noninteractive.bg_fill = content;
    style.visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, border);
    style.visuals.widgets.noninteractive.fg_stroke.color = text;

    for (widget, fill) in [
        (&mut style.visuals.widgets.inactive, faint),
        (&mut style.visuals.widgets.hovered, hover_bg),
        (&mut style.visuals.widgets.active, active_bg),
        (&mut style.visuals.widgets.open, faint),
    ] {
        widget.corner_radius = egui::CornerRadius::same(6);
        widget.weak_bg_fill = fill;
        widget.bg_fill = fill;
        widget.bg_stroke = egui::Stroke::new(1.0_f32, border);
        widget.fg_stroke.color = text;
    }
    style.visuals.widgets.hovered.bg_stroke.color = if dark { rgb(118, 131, 146) } else { rgb(117,138,157) };
    style.visuals.widgets.active.bg_stroke.color = if dark { rgb(140, 158, 177) } else { rgb(75,107,135) };

    ctx.set_style(style);

    // Store a few colors through memory-less closures by using style-sensitive widgets at call sites.
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::new("gui-muted-color"), muted);
        d.insert_temp(egui::Id::new("gui-primary-fill"), primary_fill);
        d.insert_temp(egui::Id::new("gui-primary-stroke"), primary_stroke);
        d.insert_temp(egui::Id::new("gui-danger-color"), danger);
        d.insert_temp(egui::Id::new("gui-success-color"), if dark { rgb(108,203,95) } else { rgb(16,124,16) });
        d.insert_temp(egui::Id::new("gui-warning-color"), if dark { rgb(240,198,116) } else { rgb(138,83,0) });
        d.insert_temp(egui::Id::new("gui-nav-selected"), nav_selected);
    });
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page { Archive, History, Favorites, Settings }
impl Page {
    fn label(self) -> &'static str {
        match self { Self::Archive => "아카이브", Self::History => "열람 기록", Self::Favorites => "즐겨찾기", Self::Settings => "설정" }
    }
}

#[derive(Default)]
struct FavoritePage {
    actors: Vec<String>,
    registered: Vec<String>,
    left: BTreeSet<String>,
    right: BTreeSet<String>,
    left_search: String,
    right_search: String,
    source: Option<(PathBuf, crate::files::Stamp)>,
    loading: Option<Receiver<Result<Vec<String>, String>>>,
    source_error: Option<String>,
    db_error: Option<String>,
    refresh: Option<Instant>,
}
impl FavoritePage {
    fn reload(&mut self, input: Option<&Path>, ctx: &egui::Context) {
        self.refresh = Some(Instant::now());
        match ManagerApp::user_db().and_then(|db| Ok(crate::favorites::registered(&db)?)) {
            Ok(names) => {
                self.registered = names;
                self.db_error = None;
                self.left.retain(|name| !self.registered.contains(name));
                self.right.retain(|name| self.registered.contains(name));
            }
            Err(e) => self.db_error = Some(format!("즐겨찾기 조회 실패: {e}")),
        }
        let source = input.and_then(|path| crate::files::stamp(path).ok().map(|stamp| (path.to_owned(), stamp)));
        if source == self.source { return; }
        self.source = source;
        self.loading = None;
        self.actors.clear();
        self.left.clear();
        self.source_error = None;
        if let Some((path, stamp)) = self.source.clone() {
            let (tx, rx) = mpsc::channel();
            self.loading = Some(rx);
            let repaint = ctx.clone();
            std::thread::spawn(move || {
                let result = crate::archive_server::actor_names(&path).map_err(|e| e.to_string()).and_then(|names| {
                    if crate::files::stamp(&path).ok().as_ref() == Some(&stamp) { Ok(names) }
                    else { Err("HTML이 변경되었습니다. 다시 불러오세요.".into()) }
                });
                let _ = tx.send(result);
                repaint.request_repaint();
            });
        }
    }
    fn change(&mut self, add: bool) {
        let names: Vec<String> = if add {
            self.actors.iter().filter(|name| self.left.contains(*name)).cloned().collect()
        } else {
            self.registered.iter().filter(|name| self.right.contains(*name)).cloned().collect()
        };
        if names.is_empty() || self.db_error.is_some() { return; }
        match ManagerApp::user_db().and_then(|mut db| crate::favorites::set_batch(&mut db, &names, add)) {
            Ok(updated) => {
                self.registered = updated;
                self.left.retain(|name| !self.registered.contains(name));
                self.right.retain(|name| self.registered.contains(name));
                if add { self.left.clear(); } else { self.right.clear(); }
            }
            Err(e) => self.db_error = Some(format!("즐겨찾기 저장 실패: {e}")),
        }
    }
    fn show(&mut self, ui: &mut egui::Ui, input: Option<&Path>, content_height: f32) {
        if self.refresh.is_none_or(|t| t.elapsed() >= Duration::from_secs(2)) { self.reload(input, ui.ctx()); }
        match self.loading.as_ref().map(|rx| rx.try_recv()) {
            Some(Ok(result)) => {
                self.loading = None;
                match result { Ok(names) => self.actors = names, Err(e) => self.source_error = Some(e) }
            }
            Some(Err(TryRecvError::Disconnected)) => { self.loading = None; self.source_error = Some("스트리머 목록 읽기 작업이 종료되었습니다.".into()); }
            _ => ()
        }
        muted(ui, "스트리머 즐겨찾기 관리 · 변경 내용 자동 저장");
        if self.source.is_none() { muted(ui, "HTML 생성 후 전체 스트리머 목록을 불러올 수 있습니다."); }
        if self.loading.is_some() { ui.horizontal(|ui| { ui.spinner(); muted(ui, "스트리머 목록 불러오는 중..."); }); }
        if let Some(e) = &self.source_error {
            ui.colored_label(danger(ui.ctx()), format!("스트리머 목록 읽기 실패: {e}"));
            if ui.button("다시 불러오기").clicked() { self.source = None; self.refresh = None; }
        }
        if let Some(e) = &self.db_error { ui.colored_label(danger(ui.ctx()), e); }
        // Reserve the search, list footer and help text after measuring the actual heading/status area.
        let list_height = (content_height - ui.min_rect().height() - 190.0).max(64.0);
        let enabled = self.db_error.is_none();
        let registered: BTreeSet<&str> = self.registered.iter().map(String::as_str).collect();
        let width = ((ui.available_width() - 40.0 - 2.0 * ui.spacing().item_spacing.x) / 2.0).max(120.0);
        let mut add = false;
        let mut remove = false;
        ui.horizontal_top(|ui| {
            let left_rect = ui.allocate_ui_with_layout(egui::vec2(width, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_width(width);
                favorite_list(ui, "전체 스트리머", &self.actors, &mut self.left_search, &mut self.left, Some(&registered), enabled && self.loading.is_none() && self.source_error.is_none(), list_height)
            }).inner;
            ui.allocate_ui_with_layout(egui::vec2(40.0, 0.0), egui::Layout::top_down(egui::Align::Center), |ui| {
                let buttons_height = 68.0 + ui.spacing().item_spacing.y;
                ui.add_space((left_rect.center().y - ui.min_rect().top() - buttons_height / 2.0).max(0.0));
                add = ui.add_enabled(enabled && !self.left.is_empty() && self.loading.is_none() && self.source_error.is_none(), egui::Button::new("→").min_size(egui::vec2(36.0, 34.0))).on_hover_text("선택한 스트리머 추가").clicked();
                remove = ui.add_enabled(enabled && !self.right.is_empty(), egui::Button::new("←").min_size(egui::vec2(36.0, 34.0))).on_hover_text("선택한 스트리머 제거").clicked();
            });
            ui.allocate_ui_with_layout(egui::vec2(width, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_width(width);
                favorite_list(ui, "등록된 스트리머", &self.registered, &mut self.right_search, &mut self.right, None, enabled, list_height);
            });
        });
        if add { self.change(true); }
        if remove { self.change(false); }
        muted(ui, "여러 이름을 클릭하여 선택하고 가운데 화살표로 추가하거나 제거하세요.");
    }
}

fn favorite_list(ui: &mut egui::Ui, title: &str, names: &[String], search: &mut String, selected: &mut BTreeSet<String>, registered: Option<&BTreeSet<&str>>, enabled: bool, height: f32) -> egui::Rect {
    ui.push_id(title, |ui| {
        ui.horizontal_wrapped(|ui| { ui.label(egui::RichText::new(title).strong()); muted(ui, format!("{}명", names.len())); });
        if ui.add_sized([ui.available_width(), 34.0], search_edit(search, "스트리머 이름 검색")).changed() {
            // Hidden selections must not be moved accidentally after searching.
            let query = search.to_lowercase();
            selected.retain(|name| name.to_lowercase().contains(&query));
        }
        let query = search.to_lowercase();
        let visible: Vec<_> = names.iter().filter(|name| query.is_empty() || name.to_lowercase().contains(&query)).collect();
        egui::Frame::default().fill(ui.visuals().extreme_bg_color)
            .stroke(egui::Stroke::new(1.0_f32, ui.visuals().widgets.noninteractive.bg_stroke.color))
            .corner_radius(egui::CornerRadius::same(6)).inner_margin(egui::Margin::same(4))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.spacing_mut().interact_size.y = 30.0;
                    ui.spacing_mut().button_padding = egui::vec2(10.0, 3.0);
                    let fill = nav_selected(ui.ctx());
                    let stroke = primary_stroke(ui.ctx());
                    ui.visuals_mut().selection.bg_fill = fill;
                    ui.visuals_mut().selection.stroke = egui::Stroke::new(1.0_f32, stroke);
                    ui.visuals_mut().widgets.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
                    ui.visuals_mut().widgets.inactive.bg_stroke = egui::Stroke::NONE;
                    egui::ScrollArea::vertical().id_salt("names").auto_shrink([false, false]).max_height(height).min_scrolled_height(height)
                        .show_rows(ui, 30.0, visible.len(), |ui, range| {
                        if visible.is_empty() { muted(ui, "표시할 스트리머가 없습니다."); }
                        for index in range {
                            let name = visible[index];
                            let already = registered.is_some_and(|set| set.contains(name.as_str()));
                            let active = selected.contains(name);
                            let display = name.replace(['\r', '\n'], " ");
                            let text = egui::RichText::new(display)
                                .color(if already { muted_color(ui.ctx()) } else { ui.visuals().text_color() });
                            let button = egui::Button::new(text).selected(active).truncate()
                                .corner_radius(egui::CornerRadius::same(4)).min_size(egui::vec2(ui.available_width(), 30.0));
                            let response = ui.push_id(name, |ui| ui.add_enabled(enabled && !already, button)).inner.on_hover_text(name.as_str());
                            if active {
                                let marker = egui::Rect::from_min_size(response.rect.min + egui::vec2(2.0, 5.0), egui::vec2(3.0, 20.0));
                                ui.painter().rect_filled(marker, egui::CornerRadius::same(2), primary_stroke(ui.ctx()));
                            }
                            if response.clicked() && enabled && !already {
                                if !selected.remove(name) { selected.insert(name.clone()); }
                            }
                        }
                    });
                });
                ui.separator();
                muted(ui, format!("{}명 선택{}", selected.len(), if registered.is_none() { " · 등록 오래된 순" } else { "" }));
            }).response.rect
    }).inner
}

struct ManagerApp {
    config: Config,
    xlsx_edit: String,
    html_edit: String,
    data_edit: String,
    startup_failed: bool,
    update_check: Check,
    job: Option<Receiver<JobResult>>,
    note: String,
    error: Option<String>,
    config_error: Option<String>,
    preview: Option<Preview>,
    session: Option<Session>,
    retired_sessions: Vec<Session>,
    log_rx: Option<Receiver<String>>,
    lines: Vec<String>,
    stage: u8,
    log_path: Option<PathBuf>,
    log_error: Option<String>,
    page: Page,
    favorites: FavoritePage,
    history_search: String,
    history_service: String,
    history_rows: Vec<crate::history::Event>,
    history_totals: (i64,i64,i64),
    history_page: i64,
    history_refresh: Option<Instant>,
    history_error: Option<String>,
    history_delete_all: bool,
    history_delete_error: Option<String>,
    settings_error: Option<String>,
    html_theme: Option<bool>,
    last_normal_size: Option<[f32; 2]>,
}

impl ManagerApp {
    fn new(ctx: &egui::Context, initial: Option<PathBuf>, loaded: Result<Config, String>) -> Self {
        let (config, config_error) = match loaded {
            Ok(c) => (c, None),
            Err(e) => (Config::default(), Some(format!("설정을 읽지 못했습니다: {e}"))),
        };
        apply_theme(ctx, config.dark_mode);
        let last_normal_size = config.window_size;
        let mut app = Self {
            xlsx_edit: path_text(config.input.as_deref()),
            html_edit: path_text(config.output.as_deref()),
            data_edit: path_text(manager::data_dir().ok().as_deref()),
            startup_failed: config_error.is_some(),
            update_check: Check::NotStarted,
            config,
            job: None,
            note: String::new(),
            error: None,
            config_error,
            preview: None,
            session: None,
            retired_sessions: Vec::new(),
            log_rx: None,
            lines: Vec::new(),
            stage: 0,
            log_path: None,
            log_error: None,
            page: Page::Archive,
            favorites: FavoritePage::default(),
            history_search: String::new(),
            history_service: String::new(),
            history_rows: Vec::new(),
            history_totals: (0,0,0),
            history_page: 0,
            history_refresh: None,
            history_error: None,
            history_delete_all: false,
            history_delete_error: None,
            settings_error: None,
            html_theme: None,
            last_normal_size,
        };
        if !app.startup_failed {
            app.update_check.start(app.config.check_updates, ctx);
            if let Some(path) = initial { app.select(path, ctx); }
            else { app.prepare(ctx); }
        }
        if app.job.is_none() && app.error.is_none() && app.config_error.is_none() {
            app.sync_startup_favorites();
        }
        app
    }

    fn user_db() -> Result<rusqlite::Connection, Box<dyn std::error::Error>> {
        let dir = manager::data_dir()?;
        std::fs::create_dir_all(&dir)?;
        Ok(crate::favorites::connect(&dir.join("user_data.db"))?)
    }

    fn refresh_history(&mut self) {
        self.history_refresh = Some(Instant::now());
        let result = (|| -> Result<_, Box<dyn std::error::Error>> {
            let db = Self::user_db()?;
            let rows = crate::history::events(&db, &self.history_service, self.history_search.trim(), self.history_page * 100)?;
            let totals = crate::history::totals(&db)?;
            Ok((rows, totals))
        })();
        match result {
            Ok((rows, totals)) => { self.history_rows = rows; self.history_totals = totals; self.history_error = None; }
            Err(e) => { self.history_error = Some(format!("기록 조회 실패: {e}")); }
        }
    }

    fn set_theme(&mut self, ctx: &egui::Context, dark: bool) {
        if self.config.dark_mode == dark { return; }
        self.config.dark_mode = dark;
        apply_theme(ctx, dark);
        self.save();
    }

    fn refresh_html_theme(&mut self) {
        match Self::user_db().and_then(|db| Ok(crate::archive_server::read_theme(&db)?)) {
            Ok(dark) => { self.html_theme = Some(dark); self.settings_error = None; }
            Err(e) => { self.html_theme = None; self.settings_error = Some(format!("HTML 테마 조회 실패: {e}")); }
        }
    }

    fn show_gui_theme(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.label("GUI 테마");
        ui.horizontal_wrapped(|ui| {
            if ui.selectable_label(!self.config.dark_mode, "라이트").clicked() { self.set_theme(ctx, false); }
            if ui.selectable_label(self.config.dark_mode, "다크").clicked() { self.set_theme(ctx, true); }
        });
    }

    fn show_html_theme(&mut self, ui: &mut egui::Ui) {
        ui.label("HTML 테마");
        ui.horizontal_wrapped(|ui| {
            for (dark, label) in [(false, "라이트"), (true, "다크")] {
                if ui.selectable_label(self.html_theme == Some(dark), label).clicked() {
                    match Self::user_db().and_then(|db| Ok(crate::archive_server::write_theme(&db, dark)?)) {
                        Ok(()) => { self.html_theme = Some(dark); self.settings_error = None; }
                        Err(e) => self.settings_error = Some(format!("HTML 테마 저장 실패: {e}")),
                    }
                }
            }
            if ui.button("새로고침").on_hover_text("DB에 저장된 HTML 테마 다시 읽기").clicked() { self.refresh_html_theme(); }
        });
        muted(ui, "GUI 연동 HTML에 적용 · 열린 페이지는 새로고침");
    }

    fn show_settings(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        section(ui, |ui| {
            section_title(ui, "개인 설정");
            if ui.available_width() >= 460.0 {
                let rect = ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.x = 24.0;
                    ui.columns(2, |columns| {
                        for column in columns.iter_mut() { column.spacing_mut().item_spacing.x = 8.0; }
                        self.show_gui_theme(&mut columns[0], &ctx);
                        self.show_html_theme(&mut columns[1]);
                    });
                }).response.rect;
                ui.painter().line_segment(
                    [egui::pos2(rect.center().x, rect.top()), egui::pos2(rect.center().x, rect.bottom())],
                    ui.visuals().widgets.noninteractive.bg_stroke,
                );
            } else {
                self.show_gui_theme(ui, &ctx);
                ui.separator();
                self.show_html_theme(ui);
            }
            ui.separator();
            if ui.checkbox(&mut self.config.remember_window_size, "마지막 창 크기 기억").changed() {
                self.config.window_size = if self.config.remember_window_size { self.last_normal_size } else { None };
                self.save();
            }
        });
        section(ui, |ui| {
            section_title(ui, "데이터 관리");
            let dir = manager::data_dir();
            if let Some(value) = path_field(ui, "개인 데이터 저장 위치", &mut self.data_edit, dir.as_ref().ok().map(PathBuf::as_path), PathKind::Folder, self.job.is_none()) {
                self.change_data_path(&value, &ctx);
            }
            ui.horizontal_wrapped(|ui| {
                if ui.button("데이터 폴더 열기").clicked() {
                    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
                        let p = manager::data_dir()?; std::fs::create_dir_all(&p)?; open::that(p)?; Ok(())
                    })();
                    if let Err(e) = result { self.settings_error = Some(e.to_string()); }
                }
                if ui.add_enabled(self.job.is_none(), egui::Button::new("기본 경로 복원")).clicked() {
                    match crate::paths::default_dir() {
                        Ok(p) => { self.data_edit = path_text(Some(&p)); self.change_data_path(&path_text(Some(&p)), &ctx); }
                        Err(e) => self.settings_error = Some(e.to_string()),
                    }
                }
            });
            muted(ui, "저장 위치 변경 시 DB와 작업 로그를 복제합니다.");
        });
        section(ui, |ui| {
            section_title(ui, "업데이트");
            ui.separator();
            if ui.checkbox(&mut self.config.check_updates, "프로그램 시작 시 최신 버전 확인").changed() {
                self.save();
                if self.config_error.is_none() { self.update_check.start(self.config.check_updates, &ctx); }
                else { self.config.check_updates = !self.config.check_updates; }
            }
            muted(ui, "GitHub에서 최신 정식 릴리스 버전을 확인합니다.");
            ui.horizontal(|ui| {
                muted(ui, format!("현재 버전: v{}", env!("CARGO_PKG_VERSION")));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("릴리스 페이지").clicked() {
                        if let Err(e) = open::that(RELEASES) { self.settings_error = Some(format!("릴리스 페이지 열기 실패: {e}")); }
                    }
                });
            });
        });
        section(ui, |ui| {
            section_title(ui, "프로그램 정보");
            ui.label(egui::RichText::new("Record archive tool").strong());
            muted(ui, format!("v{} · Copyright © 2026 MaybeCheese", env!("CARGO_PKG_VERSION")));
            ui.hyperlink_to("GitHub", "https://github.com/maybe-cheese/Record-Archive-Tool");
            ui.hyperlink_to("외부 라이선스 고지", "https://github.com/maybe-cheese/Record-Archive-Tool/blob/main/THIRD_PARTY_NOTICES.md");
            egui::CollapsingHeader::new("MIT License").show(ui, |ui| { ui.label(include_str!("../LICENSE")); });
        });
        if let Some(e) = &self.settings_error { ui.colored_label(danger(&ctx), e); }
        if let Some(e) = &self.config_error { ui.colored_label(warning_color(&ctx), e); }
    }

    fn show_history(&mut self, ui: &mut egui::Ui) {
        if self.history_refresh.is_none_or(|t| t.elapsed() >= Duration::from_secs(2)) {
            self.refresh_history();
        }
        let mut delete_id = None;
        section(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                if filter_chip(ui, self.history_service.is_empty(), &format!("전체 {}회", self.history_totals.0)).clicked() {
                    self.history_service.clear();
                    self.history_page = 0;
                    self.refresh_history();
                }
                if filter_chip(ui, self.history_service == "mega", &format!("MEGA {}회", self.history_totals.1)).clicked() {
                    self.history_service = "mega".to_string();
                    self.history_page = 0;
                    self.refresh_history();
                }
                if filter_chip(ui, self.history_service == "telegram", &format!("Telegram {}회", self.history_totals.2)).clicked() {
                    self.history_service = "telegram".to_string();
                    self.history_page = 0;
                    self.refresh_history();
                }
            });
            muted(ui, "링크 클릭 기록이며 실제 재생·다운로드 완료가 아닙니다. 과거 개별 로그가 없는 누적 기록은 전체 삭제로 초기화할 수 있습니다.");
            let mut changed = false;
            ui.horizontal_wrapped(|ui| {
                let response = ui.add_sized([340.0_f32.min(ui.available_width()), 34.0], search_edit(&mut self.history_search, "스트리머 / 방송 제목 / 파일명 검색"));
                changed |= response.changed();
                if ui.add_sized([96.0, 34.0], egui::Button::new("새로고침")).clicked() {
                    self.refresh_history();
                }
                if ui.add_enabled(self.history_totals.0 > 0 || !self.history_rows.is_empty(), egui::Button::new("전체 삭제").min_size(egui::vec2(96.0, 34.0))).clicked() {
                    self.history_delete_all = true;
                    self.history_delete_error = None;
                }
            });
            if changed {
                self.history_page = 0;
                self.refresh_history();
            }
            if let Some(e) = &self.history_error {
                ui.colored_label(danger(ui.ctx()), e);
            }
            if !self.history_delete_all {
                if let Some(e) = &self.history_delete_error { ui.colored_label(danger(ui.ctx()), e); }
            }
            ui.horizontal(|ui| {
                if ui.add_enabled(self.history_page > 0, egui::Button::new("이전").min_size(egui::vec2(60.0, 34.0))).clicked() {
                    self.history_page -= 1;
                    self.refresh_history();
                }
                ui.label(egui::RichText::new(format!("{} 페이지 · 최근 기록순", self.history_page + 1)).strong());
                if ui.add_enabled(self.history_rows.len() > 100, egui::Button::new("다음").min_size(egui::vec2(60.0, 34.0))).clicked() {
                    self.history_page += 1;
                    self.refresh_history();
                }
            });
            if self.history_rows.is_empty() {
                empty_hint(ui, "표시할 개별 로그가 없습니다.");
            }
            for event in self.history_rows.iter().take(100) {
                if event_row(ui, event) {
                    delete_id = Some(event.id);
                }
            }
        });
        if let Some(id) = delete_id {
            self.history_delete_error = None;
            match Self::user_db().and_then(|db| Ok(crate::history::delete_event(&db, id)?)) {
                Ok(()) => {
                    self.refresh_history();
                    if self.history_error.is_none() && self.history_rows.is_empty() && self.history_page > 0 {
                        self.history_page -= 1;
                        self.refresh_history();
                    }
                    ui.ctx().request_repaint();
                }
                Err(e) => self.history_delete_error = Some(format!("삭제 실패: {e}")),
            }
        }
        if self.history_delete_all {
            let modal = egui::Modal::new(egui::Id::new("history_delete_all_confirm")).show(ui.ctx(), |ui| {
                ui.set_max_width(360.0);
                ui.set_min_width(280.0);
                section_title(ui, "전체 열람 기록 삭제");
                ui.label("검색 및 서비스 필터와 관계없이 모든 개별 로그와 누적 열람 횟수를 삭제합니다. 이 작업은 되돌릴 수 없습니다.");
                ui.label("즐겨찾기와 설정은 유지됩니다.");
                if let Some(error) = &self.history_delete_error { ui.colored_label(danger(ui.ctx()), error); }
                ui.horizontal(|ui| {
                    let confirm = ui.button("전체 삭제").clicked();
                    let cancel = ui.button("취소").clicked();
                    (confirm, cancel)
                }).inner
            });
            if modal.inner.0 {
                match Self::user_db().and_then(|db| Ok(crate::history::delete_all(&db)?)) {
                    Ok(()) => {
                        self.history_delete_all = false;
                        self.history_delete_error = None;
                        self.history_page = 0;
                        self.refresh_history();
                        ui.ctx().request_repaint();
                    }
                    Err(e) => self.history_delete_error = Some(format!("전체 삭제 실패: {e}")),
                }
            } else if modal.inner.1 || modal.should_close() {
                self.history_delete_all = false;
                self.history_delete_error = None;
            }
        }
    }

    fn save(&mut self) {
        self.config_error = manager::save_config(&self.config).err().map(|e| format!("설정 저장 실패: {e}"));
    }

    fn sync_startup_favorites(&mut self) {
        let Some(path) = self.config.output.clone() else { return; };
        let result = (|| -> Result<_, Box<dyn std::error::Error>> {
            if !path.try_exists()? { return Ok(None); }
            let db = Self::user_db()?;
            crate::archive_server::sync_startup_favorites(&path, &db)
        })();
        match result {
            Ok(Some((previous, next))) => {
                if self.config.update_export_stamp(previous, next) { self.save(); }
                self.note.push_str("\n즐겨찾기 자동 동기화 완료.");
                self.lines.push("즐겨찾기 자동 동기화 완료.".into());
            }
            Ok(None) => (),
            Err(e) => {
                let message = format!("즐겨찾기 자동 동기화 실패: {e}");
                self.lines.push(message.clone());
                self.error = Some(message);
            }
        }
    }

    fn sync_export(&mut self) {
        let Some((previous, next)) = self.session.as_ref().and_then(Session::take_export) else { return; };
        if self.config.update_export_stamp(previous, next) { self.save(); }
    }
    fn stop_session(&mut self) {
        if let Some(s) = &self.session { s.stop(); }
        self.sync_export();
        if let Some(s) = self.session.take() { if s.alive() { self.retired_sessions.push(s); } }
    }
    fn select(&mut self, path: PathBuf, ctx: &egui::Context) {
        self.change_archive_path(PathKind::Xlsx, Some(path), ctx);
    }

    fn change_archive_path(&mut self, kind: PathKind, path: Option<PathBuf>, ctx: &egui::Context) {
        if self.job.is_some() || self.startup_failed { return; }
        let result = (|| -> Result<_, Box<dyn std::error::Error>> {
            let path = path.as_deref().map(crate::paths::resolve).transpose()?;
            if let Some(p) = &path {
                let ext = if kind == PathKind::Xlsx { "xlsx" } else { "html" };
                if !p.extension().and_then(|v| v.to_str()).is_some_and(|v| v.eq_ignore_ascii_case(ext)) {
                    return Err(format!("올바른 .{ext} 경로를 지정하세요.").into());
                }
                if kind == PathKind::Xlsx && !p.is_file() { return Err("XLSX 파일을 찾을 수 없습니다.".into()); }
                if kind == PathKind::Html && (!p.parent().is_some_and(Path::is_dir) || (p.exists() && !p.is_file())) {
                    return Err("HTML 파일 또는 저장 폴더를 확인하세요.".into());
                }
                if kind == PathKind::Html && p.is_file() {
                    // Reject unrelated HTML before it becomes the active archive.
                    let html = std::fs::read_to_string(p)?;
                    crate::html::payload(&html)?;
                }
            }
            let mut input = self.config.input.clone();
            let mut output = self.config.output.clone();
            if kind == PathKind::Xlsx {
                if output.is_none() || output == input.as_deref().map(output_path) {
                    if path.is_some() { output = path.as_deref().map(output_path); }
                }
                input = path;
            } else { output = path; }
            crate::paths::save_archive(input.as_deref(), output.as_deref())?;
            Ok((input, output))
        })();
        match result {
            Ok((input, output)) => {
                self.stop_session();
                self.config.input = input;
                self.config.output = output;
                self.xlsx_edit = path_text(self.config.input.as_deref());
                self.html_edit = path_text(self.config.output.as_deref());
                self.error = None;
                self.stage = 0; self.lines.clear(); self.log_path = None; self.log_error = None;
                self.favorites = FavoritePage::default();
                if kind == PathKind::Xlsx { self.prepare(ctx); }
                else { self.note = "HTML 경로를 변경했습니다.".into(); }
                if self.job.is_none() { self.sync_startup_favorites(); }
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    fn change_data_path(&mut self, value: &str, ctx: &egui::Context) {
        if self.job.is_some() || self.startup_failed { return; }
        let result = (|| -> Result<_, Box<dyn std::error::Error>> {
            let target = crate::paths::resolve(Path::new(value.trim()))?;
            let current = manager::data_dir()?;
            if std::fs::canonicalize(&target).ok().is_some_and(|p| std::fs::canonicalize(&current).ok().as_ref() == Some(&p)) {
                return Ok(None);
            }
            let existing = target.join("user_data.db").try_exists()?;
            let message = if existing {
                "지정한 위치에 DB가 있습니다. 해당 DB로 전환할까요? 두 DB는 병합하지 않으며 기존 작업 로그는 덮어쓰지 않고 복제합니다. 원본은 보존됩니다. 다른 RAT 인스턴스는 먼저 종료하세요."
            } else { "기존 DB와 작업 로그를 새 위치에 복제할까요? 원본은 기존 위치에 보존됩니다. 다른 RAT 인스턴스는 먼저 종료하세요." };
            if rfd::MessageDialog::new().set_title("데이터 저장 위치 변경").set_description(message)
                .set_buttons(rfd::MessageButtons::YesNo).show() != rfd::MessageDialogResult::Yes { return Ok(None); }
            // Retired sessions can still be completing a request. Wait before copying.
            self.stop_session();
            let start = Instant::now();
            while self.retired_sessions.iter().any(Session::alive) && start.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(25));
            }
            if self.retired_sessions.iter().any(Session::alive) { return Err("서버 종료 대기 중입니다. 브라우저를 닫고 다시 시도하세요.".into()); }
            self.retired_sessions.clear();
            Ok(Some(manager::change_data_dir(&target, existing)?))
        })();
        match result {
            Ok(Some(config)) => {
                self.config = config;
                self.update_check.start(self.config.check_updates, ctx);
                self.data_edit = path_text(manager::data_dir().ok().as_deref());
                self.favorites = FavoritePage::default();
                self.history_refresh = None; self.history_rows.clear(); self.history_page = 0;
                self.history_totals = (0,0,0); self.history_error = None;
                self.history_delete_all = false; self.history_delete_error = None;
                self.config_error = None; self.settings_error = None;
                self.stage = 0; self.lines.clear(); self.log_path = None; self.log_error = None;
                self.error = None;
                self.note = "개인 데이터 저장 위치를 변경했습니다.".into();
                apply_theme(ctx, self.config.dark_mode);
                self.refresh_html_theme(); self.sync_startup_favorites();
            }
            Ok(None) => { self.data_edit = path_text(manager::data_dir().ok().as_deref()); }
            Err(e) => self.settings_error = Some(format!("데이터 경로 변경 실패: {e}")),
        }
    }

    fn prepare(&mut self, ctx: &egui::Context) {
        if self.config.output.as_ref().is_some_and(|p| p.is_file()) {
            self.note = "기존 HTML을 발견했습니다. XLSX는 자동으로 다시 변환하지 않습니다.".into();
        } else if self.config.input.as_ref().is_some_and(|p| p.is_file()) && self.config.output.is_some() {
            self.start(false, ctx);
        } else { self.note = "XLSX 또는 기존 HTML 경로를 지정하세요.".into(); }
    }

    fn start(&mut self, overwrite: bool, ctx: &egui::Context) {
        if self.job.is_some() { return; }
        let Some(path) = self.config.input.clone() else { return; };
        let Some(output) = self.config.output.clone() else { return; };
        self.error = None;
        self.note = if overwrite { "변경 내역을 비교하고 있습니다. 확인 전에는 HTML을 교체하지 않습니다." }
            else { self.stop_session(); "XLSX 검사 및 HTML 변환 중..." }.into();
        self.lines.clear(); self.stage = 0; self.log_path = None; self.log_error = None;
        let (ltx, lrx) = mpsc::channel(); self.log_rx = Some(lrx);
        let (tx, rx) = mpsc::channel();
        let repaint = ctx.clone();
        self.job = Some(rx);
        std::thread::spawn(move || {
            crate::worklog::install(ltx);
            let result = manager::generate_reviewed(&path, &output, overwrite, true, |report| {
                // Only the report crosses the UI boundary. Dropping the sender cancels the write.
                let (approve, decision) = mpsc::channel();
                tx.send(JobResult::Review(Preview { report, approve })).ok()?;
                repaint.request_repaint();
                decision.recv().ok()
            }).map_err(|e| e.to_string());
            let _ = tx.send(JobResult::Finished(result));
            repaint.request_repaint();
        });
    }

    fn drain_logs(&mut self) {
        if let Some(rx) = &self.log_rx {
            while let Ok(line) = rx.try_recv() {
                if let Some(stage) = line.strip_prefix('[').and_then(|x| x.split_once('/')).and_then(|(x, _)| x.parse::<u8>().ok()) {
                    self.stage = stage.min(8);
                }
                self.lines.push(line);
            }
        }
    }

    fn persist_log(&mut self) {
        let result = (|| -> Result<PathBuf, Box<dyn std::error::Error>> {
            let dir = manager::data_dir()?.join("logs");
            std::fs::create_dir_all(&dir)?;
            let p = dir.join(format!("conversion-{}.log", uuid::Uuid::new_v4()));
            std::fs::write(&p, self.lines.join("\n"))?;
            Ok(p)
        })();
        match result { Ok(p) => self.log_path = Some(p), Err(e) => self.log_error = Some(format!("로그 저장 실패: {e}")) }
    }

    fn review_dialog(&mut self, ctx: &egui::Context) {
        let Some(preview) = &self.preview else { return; };
        let modal = egui::Modal::new(egui::Id::new("archive_preview")).show(ctx, |ui| {
            ui.set_width((ctx.screen_rect().width() - 88.0).clamp(300.0, 620.0));
            ui.heading("HTML 교체 미리보기");
            if let Some(path) = &self.config.output {
                ui.add(egui::Label::new(path.display().to_string()).truncate()).on_hover_text(path.display().to_string());
            }
            egui::ScrollArea::vertical().id_salt("preview_report")
                .max_height((ctx.screen_rect().height() - 210.0).max(120.0))
                .show(ui, |ui| show_comparison(ui, &preview.report));
            ui.separator();
            if preview.report.is_err() {
                ui.colored_label(warning_color(ctx), "비교할 수 없습니다. 계속하면 기존 HTML이 교체됩니다.");
            } else {
                muted(ui, "교체 후에는 아카이브를 다시 열어 주세요.");
            }
            ui.horizontal(|ui| {
                let cancel = ui.button("취소").clicked();
                let label = if preview.report.is_ok() { "HTML 교체" } else { "비교 없이 교체" };
                (cancel, primary(ui, true, label).clicked())
            }).inner
        });
        if modal.inner.0 || modal.should_close() || ctx.input(|i| i.viewport().close_requested()) {
            self.preview = None;
            self.job = None;
            self.log_rx = None;
            self.stage = 0;
            self.note = "HTML 교체 취소 · 기존 파일을 유지했습니다.".into();
            self.lines.push(self.note.clone());
            self.persist_log();
        } else if modal.inner.1 {
            if let Some(Preview { report, approve }) = self.preview.take() {
                self.stop_session();
                self.note = "HTML 생성 및 저장 중...".into();
                let _ = approve.send(report);
            }
        }
    }

    fn poll(&mut self) {
        self.drain_logs();
        let result = match self.job.as_ref().map(|rx| rx.try_recv()) {
            Some(Ok(JobResult::Review(preview))) => {
                self.preview = Some(preview);
                return;
            }
            Some(Ok(JobResult::Finished(r))) => r,
            Some(Err(TryRecvError::Disconnected)) => Err("변환 작업이 비정상적으로 종료되었습니다. 결과 파일을 확인하세요.".into()),
            _ => return,
        };
        self.job = None;
        self.drain_logs(); self.log_rx = None;
        match result {
            Ok(g) => {
                self.note = format!("변환 완료: {}개 기록 / {:.2} MiB", g.records, g.bytes as f64 / 1_048_576.0);
                self.stage = 8;
                self.lines.push(self.note.clone());
                self.config.generated = Some(g);
                self.save();
            }
            Err(e) => {
                self.note = "변환 실패. 검증 또는 저장 오류를 확인하세요.".into();
                self.lines.push(format!("오류: {e}"));
                self.error = Some(e);
            }
        }
        self.persist_log();
    }

    fn status(&self, ctx: &egui::Context) -> (&'static str, egui::Color32, Option<&'static str>) {
        let warning = warning_color(ctx);
        if self.job.is_some() { return ("변환 중", warning, None); }
        let input = self.config.input.as_ref().filter(|p| p.is_file());
        let output = self.config.output.as_ref().filter(|p| p.is_file());
        let Some(output) = output else { return ("HTML 없음", warning, None); };
        let Some(input) = input else { return ("아카이브 열람 가능 · 원본 XLSX 없음", success_color(ctx), None); };
        if let Some(g) = self.config.generated.as_ref().filter(|g| &g.input == input && &g.output == output) {
            if crate::files::stamp(input).ok().as_ref() != Some(&g.source_stamp) { return ("XLSX 변경 감지", warning, Some("최신 데이터로 갱신하려면 하단의 'HTML 다시 생성'을 이용하세요.")); }
            if crate::files::stamp(output).ok().as_ref() != Some(&g.output_stamp) { return ("HTML 변경 감지 · 생성 정보 불일치", warning, None); }
            return ("HTML 준비 완료 · 파일 크기/수정 시각 일치", success_color(ctx), None);
        }
        ("기존 HTML 발견 · 원본 일치 여부 미확인", warning, None)
    }

    fn open_archive(&mut self) {
        let Some(path) = self.config.output.clone() else { return; };
        self.error = None;
        if !path.is_file() { self.error = Some("HTML 파일이 없습니다.".into()); return; }
        if !self.session.as_ref().is_some_and(Session::alive) {
            self.stop_session();
            let result = (|| -> Result<Session, Box<dyn std::error::Error>> {
                let dir = manager::data_dir()?; std::fs::create_dir_all(&dir)?;
                Session::start(&path, &dir.join("user_data.db"))
            })();
            match result { Ok(s) => self.session = Some(s), Err(e) => { self.error = Some(format!("아카이브 실행 실패: {e}")); return; } }
        }
        if let Some(s) = &self.session { if let Err(e) = open::that(&s.url) { self.error = Some(format!("브라우저 열기 실패: {e}")); } }
    }
}

fn rgb(r:u8,g:u8,b:u8)->egui::Color32 { egui::Color32::from_rgb(r,g,b) }
fn read_temp_color(ctx: &egui::Context, key: &str, fallback: egui::Color32) -> egui::Color32 {
    ctx.data(|d| d.get_temp::<egui::Color32>(egui::Id::new(key)).unwrap_or(fallback))
}
fn muted_color(ctx: &egui::Context) -> egui::Color32 { read_temp_color(ctx, "gui-muted-color", rgb(89,89,89)) }
fn danger(ctx: &egui::Context) -> egui::Color32 { read_temp_color(ctx, "gui-danger-color", rgb(164,38,44)) }
fn success_color(ctx: &egui::Context) -> egui::Color32 { read_temp_color(ctx, "gui-success-color", rgb(16,124,16)) }
fn warning_color(ctx: &egui::Context) -> egui::Color32 { read_temp_color(ctx, "gui-warning-color", rgb(138,83,0)) }
fn primary_fill(ctx: &egui::Context) -> egui::Color32 { read_temp_color(ctx, "gui-primary-fill", rgb(225,237,248)) }
fn primary_stroke(ctx: &egui::Context) -> egui::Color32 { read_temp_color(ctx, "gui-primary-stroke", rgb(116,155,188)) }
fn nav_selected(ctx: &egui::Context) -> egui::Color32 { read_temp_color(ctx, "gui-nav-selected", rgb(232,237,244)) }

fn update_link_color(dark: bool) -> egui::Color32 {
    if dark { rgb(96,165,250) } else { rgb(0,85,164) }
}

fn update_link(ui: &mut egui::Ui, tag: &str) {
    let color = update_link_color(ui.visuals().dark_mode);
    let label = format!("신규 버전 {tag} 출시 ↗");
    // Paint explicitly so the global text-color override cannot mask the update accent.
    let galley = ui.painter().layout_no_wrap(label.clone(), egui::FontId::proportional(13.0), color);
    let size = egui::vec2(galley.size().x + 20.0, galley.size().y.max(16.0));
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Link, ui.is_enabled(), &label));
    if ui.is_rect_visible(rect) {
        let center = egui::pos2(rect.left() + 8.0, rect.center().y);
        let stroke = egui::Stroke::new(1.4_f32, color);
        ui.painter().circle_stroke(center, 7.0, stroke);
        let tip = center + egui::vec2(0.0, -4.0);
        for end in [egui::vec2(-3.0, -0.5), egui::vec2(3.0, -0.5), egui::vec2(0.0, 4.0)] {
            ui.painter().line_segment([tip, center + end], stroke);
        }
        let text_pos = egui::pos2(rect.left() + 20.0, rect.center().y - galley.size().y / 2.0);
        let underline = if response.hovered() || response.has_focus() { egui::Stroke::new(1.0_f32, color) } else { egui::Stroke::NONE };
        ui.painter().add(egui::epaint::TextShape::new(text_pos, galley, color).with_underline(underline));
        if response.hovered() { ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand); }
    }
    if response.clicked() || response.middle_clicked() {
        ui.ctx().open_url(egui::OpenUrl {
            url: format!("https://github.com/maybe-cheese/Record-Archive-Tool/releases/tag/{tag}"),
            new_tab: true,
        });
    }
}

fn search_edit<'a>(text: &'a mut String, hint: &str) -> egui::TextEdit<'a> {
    egui::TextEdit::singleline(text).hint_text(hint)
        .horizontal_align(egui::Align::Min).vertical_align(egui::Align::Center)
        .margin(egui::Margin::symmetric(8, 4)).min_size(egui::vec2(0.0, 34.0))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PathKind { Xlsx, Html, Folder }
fn conversion_progress(ui: &mut egui::Ui, fraction: f32) -> egui::Response {
    let height = ui.text_style_height(&egui::TextStyle::Button) + 10.0;
    ui.add(egui::ProgressBar::new(fraction).desired_width(ui.available_width()).desired_height(height).show_percentage())
}

fn reveal_file(ui: &mut egui::Ui, path: Option<&Path>, label: &str) -> Option<String> {
    let file = path.filter(|p| p.is_file());
    if ui.add_enabled(file.is_some(), egui::Button::new(label).min_size(egui::vec2(0.0, 34.0)))
        .on_hover_text("탐색기에서 현재 적용된 파일 선택").clicked() {
        let Some(root) = std::env::var_os("WINDIR") else { return Some("Windows 폴더를 찾을 수 없습니다.".into()); };
        let explorer = PathBuf::from(root).join("explorer.exe");
        if let Err(e) = std::process::Command::new(explorer).arg("/select,").arg(file?).spawn() {
            return Some(format!("탐색기 실행 실패: {e}"));
        }
    }
    None
}

fn path_text(path: Option<&Path>) -> String { path.map(|p| p.display().to_string()).unwrap_or_default() }
// Draw the existing file outline and small action icons without extra fonts.
fn path_outline(ui: &egui::Ui, rect: egui::Rect, color: egui::Color32, lines: &[((f32, f32), (f32, f32))]) {
    let origin = rect.center() - egui::vec2(9.0, 10.0);
    let stroke = egui::Stroke::new(1.3_f32, color);
    for &((x1, y1), (x2, y2)) in lines {
        ui.painter().line_segment([origin + egui::vec2(x1, y1), origin + egui::vec2(x2, y2)], stroke);
    }
}
fn path_icon(ui: &mut egui::Ui, kind: PathKind) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(18.0, 34.0), egui::Sense::hover());
    let color = if kind == PathKind::Xlsx { success_color(ui.ctx()) } else { warning_color(ui.ctx()) };
    if kind == PathKind::Folder {
        path_outline(ui, rect, color, &[((1.,5.),(1.,17.)),((1.,17.),(17.,17.)),((17.,17.),(17.,6.)),((17.,6.),(8.,6.)),((8.,6.),(6.,3.)),((6.,3.),(1.,3.)),((1.,3.),(1.,5.)),((1.,8.),(17.,8.))]);
    } else {
        path_outline(ui, rect, color, &[((2.,1.),(11.,1.)),((11.,1.),(16.,6.)),((16.,6.),(16.,19.)),((16.,19.),(2.,19.)),((2.,19.),(2.,1.)),((11.,1.),(11.,6.)),((11.,6.),(16.,6.)),((5.,9.),(13.,9.)),((5.,12.),(13.,12.)),((5.,15.),(13.,15.))]);
        if kind == PathKind::Xlsx { path_outline(ui, rect, color, &[((9.,9.),(9.,15.))]); }
    }
}
fn path_action(ui: &mut egui::Ui, enabled: bool, browse: bool) -> bool {
    let label = if browse { "찾아보기" } else { "현재 적용된 전체 경로 복사" };
    let response = ui.add_enabled(enabled, egui::Button::new("").min_size(egui::vec2(34.0, 34.0)));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled() && enabled, label));
    let color = ui.style().interact(&response).fg_stroke.color;
    let lines: &[((f32, f32), (f32, f32))] = if browse {
        &[((1.,16.),(1.,4.)),((1.,4.),(7.,4.)),((7.,4.),(9.,6.)),((9.,6.),(16.,6.)),((16.,6.),(16.,9.)),((4.,9.),(18.,9.)),((18.,9.),(15.,16.)),((15.,16.),(1.,16.)),((1.,16.),(4.,9.))]
    } else {
        &[((3.,13.),(1.,13.)),((1.,13.),(1.,2.)),((1.,2.),(12.,2.)),((12.,2.),(12.,5.)),((6.,6.),(17.,6.)),((17.,6.),(17.,18.)),((17.,18.),(6.,18.)),((6.,18.),(6.,6.))]
    };
    path_outline(ui, response.rect, color, lines);
    response.on_hover_text(label).clicked()
}
fn path_field(ui: &mut egui::Ui, label: &str, draft: &mut String, path: Option<&Path>, kind: PathKind, enabled: bool) -> Option<String> {
    muted(ui, label);
    let applied = path_text(path);
    let portable = crate::paths::read().ok().flatten().and_then(|p| match kind {
        PathKind::Xlsx => p.xlsx_path, PathKind::Html => p.html_path, PathKind::Folder => Some(p.data_path),
    }).as_deref().is_some_and(crate::paths::is_portable);
    let mut apply = None;
    let dark = ui.visuals().dark_mode;
    let fill = if dark { rgb(32,32,32) } else { rgb(245,245,245) };
    let border = if dark { rgb(100,100,100) } else { rgb(159,159,159) };
    let input = |ui: &mut egui::Ui, draft: &mut String, apply: &mut Option<String>, width: f32| {
        let response = ui.add_sized([width.max(1.0), 34.0], search_edit(draft, "경로를 입력하세요").desired_width(f32::INFINITY).frame(false));
        let changed = *draft != applied;
        if changed && response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) { *apply = Some(draft.clone()); }
        let hint = if changed { "미적용 경로 · Enter 또는 적용 버튼으로 저장" } else if portable { "상대 경로로 저장됨 · 프로그램과 함께 이동 가능" } else { "경로를 직접 입력할 수 있습니다." };
        response.on_hover_text(format!("{}\n{hint}", draft));
    };
    let controls = |ui: &mut egui::Ui, draft: &mut String, apply: &mut Option<String>| {
        if path_action(ui, true, true) {
            let mut dialog = rfd::FileDialog::new();
            let directory = if kind == PathKind::Folder { path } else { path.and_then(Path::parent) };
            if let Some(dir) = directory.filter(|p| p.is_dir()) { dialog = dialog.set_directory(dir); }
            let chosen = match kind {
                PathKind::Xlsx => dialog.add_filter("Excel (*.xlsx)", &["xlsx"]).pick_file(),
                PathKind::Html => dialog.add_filter("HTML (*.html)", &["html"]).pick_file(),
                PathKind::Folder => dialog.pick_folder(),
            };
            if let Some(p) = chosen { *draft = path_text(Some(&p)); *apply = Some(draft.clone()); }
        }
        if path_action(ui, path.is_some(), false) { ui.ctx().copy_text(applied.clone()); }
        if ui.add_enabled(*draft != applied, egui::Button::new("적용").min_size(egui::vec2(48.0, 34.0)))
            .on_hover_text("입력한 경로 적용 (Enter)").clicked() { *apply = Some(draft.clone()); }
    };
    egui::Frame::default().fill(fill).stroke(egui::Stroke::new(1.0_f32, border))
        .corner_radius(egui::CornerRadius::same(6)).inner_margin(egui::Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add_enabled_ui(enabled, |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.spacing_mut().button_padding.x = 8.0;
                ui.spacing_mut().interact_size.x = 34.0;
                if ui.available_width() >= 240.0 {
                    ui.horizontal(|ui| {
                        path_icon(ui, kind);
                        let width = ui.available_width() - 34.0 - 34.0 - 48.0 - 3.0 * ui.spacing().item_spacing.x;
                        input(ui, draft, &mut apply, width);
                        controls(ui, draft, &mut apply);
                    });
                } else {
                    ui.horizontal(|ui| {
                        path_icon(ui, kind);
                        let width = ui.available_width();
                        input(ui, draft, &mut apply, width);
                    });
                    ui.horizontal_wrapped(|ui| controls(ui, draft, &mut apply));
                }
            });
        });
    if apply.is_none() && *draft != applied { ui.colored_label(warning_color(ui.ctx()), "미적용 경로 · Enter 또는 적용"); }
    apply
}
fn entered_path(value: &str) -> Option<PathBuf> {
    let value = value.trim();
    if value.is_empty() { None } else { Some(PathBuf::from(value)) }
}

fn section(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::default()
        .fill(ui.visuals().extreme_bg_color)
        .stroke(egui::Stroke::new(1.0_f32, ui.visuals().widgets.noninteractive.bg_stroke.color))
        .corner_radius(egui::CornerRadius::same(8))
        .inner_margin(egui::Margin::same(14))
        .show(ui, |ui| { ui.set_width(ui.available_width()); add(ui); });
    ui.add_space(6.0);
}
fn muted(ui:&mut egui::Ui, text: impl Into<String>) { ui.label(egui::RichText::new(text.into()).color(muted_color(ui.ctx())).size(12.0)); }
fn section_title(ui: &mut egui::Ui, label: &str) { ui.label(egui::RichText::new(label).text_style(egui::TextStyle::Name("section".into())).strong()); }
fn empty_hint(ui: &mut egui::Ui, text: &str) {
    ui.add_space(4.0);
    ui.label(egui::RichText::new(text).size(13.0).color(muted_color(ui.ctx())).italics());
}
fn primary(ui: &mut egui::Ui, enabled: bool, label: &str) -> egui::Response {
    ui.scope(|ui| {
        let fill = primary_fill(ui.ctx());
        let stroke = primary_stroke(ui.ctx());
        let widgets = &mut ui.visuals_mut().widgets;
        for (widget, bg) in [
            (&mut widgets.inactive, fill),
            (&mut widgets.hovered, fill.gamma_multiply(1.05)),
            (&mut widgets.active, fill.gamma_multiply(0.95)),
        ] {
            widget.weak_bg_fill = bg;
            widget.bg_fill = bg;
            widget.fg_stroke.color = stroke;
            widget.bg_stroke = egui::Stroke::new(1.0_f32, stroke);
        }
        ui.add_enabled(enabled, egui::Button::new(label).min_size(egui::vec2(94.0, 34.0)))
    }).inner
}
fn filter_chip(ui: &mut egui::Ui, selected: bool, label: &str) -> egui::Response {
    let (fill, stroke, text) = if selected {
        if ui.visuals().dark_mode {
            (ui.visuals().selection.bg_fill, primary_stroke(ui.ctx()), egui::Color32::WHITE)
        } else {
            (primary_fill(ui.ctx()), primary_stroke(ui.ctx()), rgb(28,67,102))
        }
    } else {
        (ui.visuals().widgets.inactive.bg_fill, ui.visuals().widgets.inactive.bg_stroke.color, ui.visuals().text_color())
    };
    ui.add(
        egui::Button::new(egui::RichText::new(label).size(13.0).strong().color(text))
            .fill(fill)
            .stroke(egui::Stroke::new(1.0_f32, stroke))
            .corner_radius(egui::CornerRadius::same(15))
            .min_size(egui::vec2(84.0, 30.0))
    )
}
fn comparison_item(item: &crate::comparison::Item) -> String {
    format!("{} · {} · {} · {}{}", item.actor, item.date, item.title, item.source, if item.favorite { " · ★" } else { "" })
}
fn comparison_line(ui: &mut egui::Ui, text: String) {
    let display = text.replace(['\r', '\n'], " ");
    ui.add_sized([ui.available_width(), 24.0], egui::Label::new(egui::RichText::new(display).size(12.0)).truncate()).on_hover_text(text);
}
fn comparison_list(ui: &mut egui::Ui, title: &str, items: &[crate::comparison::Item], favorites_only: bool) {
    let count = if favorites_only { items.iter().filter(|r| r.favorite).count() } else { items.len() };
    if count == 0 { return; }
    egui::CollapsingHeader::new(format!("{title} ({count}개)")).id_salt(title).show(ui, |ui| {
        let rows: Vec<_> = items.iter().filter(|r| !favorites_only || r.favorite).collect();
        egui::ScrollArea::vertical().id_salt(title).max_height(220.0).show_rows(ui, 24.0, rows.len(), |ui, range| {
            for i in range { comparison_line(ui, comparison_item(rows[i])); }
        });
    });
}
fn show_comparison(ui: &mut egui::Ui, result: &Result<crate::comparison::Comparison, String>) {
    ui.separator();
    section_title(ui, "XLSX 갱신 내역");
    match result {
        Err(e) => { ui.colored_label(warning_color(ui.ctx()), e); }
        Ok(r) => {
            ui.label(format!("기존 {}개 → 신규 {}개 기록", r.old_count, r.new_count));
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(success_color(ui.ctx()), format!("추가 {}개", r.added.len()));
                ui.colored_label(danger(ui.ctx()), format!("삭제 {}개", r.removed.len()));
                ui.colored_label(warning_color(ui.ctx()), format!("변경 {}개", r.changed.len()));
            });
            ui.label(format!("신규 스트리머 {}명 · 즐겨찾기 신규 방송 {}개", r.new_actors.len(), r.favorite_added));
            muted(ui, "기존 HTML 기준 · 동일 방송 판별이 어려운 기록은 추가/삭제로 집계합니다.");
            comparison_list(ui, "신규 방송", &r.added, false);
            comparison_list(ui, "삭제된 방송", &r.removed, false);
            comparison_list(ui, "즐겨찾기 신규 방송", &r.added, true);
            if !r.changed.is_empty() {
                egui::CollapsingHeader::new(format!("변경된 방송 ({}개)", r.changed.len())).show(ui, |ui| {
                    ui.scope(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        egui::ScrollArea::vertical().id_salt("changed-records").max_height(220.0).show_rows(ui, 48.0, r.changed.len(), |ui, range| {
                            for i in range {
                                let change = &r.changed[i];
                                comparison_line(ui, format!("이전: {}", comparison_item(&change.before)));
                                comparison_line(ui, format!("이후: {}{}", comparison_item(&change.after), if change.files_changed { " · 링크/파일 정보 변경" } else { "" }));
                            }
                        });
                    });
                });
            }
            if !r.new_actors.is_empty() {
                egui::CollapsingHeader::new(format!("신규 스트리머 ({}명)", r.new_actors.len())).show(ui, |ui| {
                    egui::ScrollArea::vertical().id_salt("new-actors").max_height(180.0).show_rows(ui, 24.0, r.new_actors.len(), |ui, range| {
                        for i in range { comparison_line(ui, r.new_actors[i].clone()); }
                    });
                });
            }
        }
    }
}

fn event_row(ui: &mut egui::Ui, event: &crate::history::Event) -> bool {
    ui.push_id(event.id, |ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.spacing_mut().interact_size.y = 24.0;
        ui.spacing_mut().button_padding = egui::vec2(6.0, 3.0);
        ui.separator();
        let delete = ui.horizontal(|ui| {
            ui.label(egui::RichText::new(&event.time).size(11.0).color(muted_color(ui.ctx())));
            ui.label(egui::RichText::new(&event.service).size(11.0).strong());
            ui.label(egui::RichText::new(match event.method.as_str() {"app"=>"앱에서 열기","web"=>"웹에서 열기","download"=>"다운로드 링크",_=>"링크 열기"}).size(11.0).color(muted_color(ui.ctx())));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add(egui::Button::new(egui::RichText::new("×").size(12.0)).min_size(egui::vec2(26.0, 24.0))).on_hover_text("로그 삭제").clicked()
            }).inner
        }).inner;
        let actor = if event.actor.is_empty() { "스트리머 정보 없음" } else { &event.actor };
        let title = if event.title.is_empty() { "방송 제목 정보 없음" } else { &event.title };
        ui.label(egui::RichText::new(format!("{actor} · {title}")).size(13.0));
        let details = [event.broadcast_date.as_str(), event.file_name.as_str(), event.file_type.as_str(), event.file_size.as_str()]
            .into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
        if !details.is_empty() {
            ui.add(egui::Label::new(egui::RichText::new(&details).size(11.0).color(muted_color(ui.ctx()))).truncate()).on_hover_text(&details);
        }
        delete
    }).inner
}

impl eframe::App for ManagerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.startup_failed {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.heading("개인 데이터 설정 오류");
                ui.label(self.config_error.as_deref().unwrap_or("설정을 읽을 수 없습니다."));
                ui.label("기존 DB는 초기화하지 않습니다. EXE 옆 config.json과 DB 경로를 확인한 뒤 다시 실행하세요.");
            });
            return;
        }
        self.retired_sessions.retain(Session::alive);
        self.poll();
        self.review_dialog(ctx);
        self.update_check.poll();
        self.sync_export();
        if let Some(size) = ctx.input(|i| {
            let v = i.viewport();
            if v.maximized == Some(true) || v.minimized == Some(true) { return None; }
            v.inner_rect.map(|r| [r.width(), r.height()])
        }).filter(|s| s.iter().all(|v| v.is_finite() && *v <= 8192.0) && s[0] >= 680.0 && s[1] >= 540.0) {
            self.last_normal_size = Some(size);
        }
        if self.job.is_none() && ctx.input(|i| i.viewport().close_requested()) {
            self.stop_session();
            if self.config.remember_window_size && self.config.window_size != self.last_normal_size {
                self.config.window_size = self.last_normal_size;
                self.save();
            }
        }
        ctx.request_repaint_after(Duration::from_millis(if self.job.is_some() { 100 } else { 750 }));
        if self.job.is_none() {
            let dropped: Vec<_> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
            if dropped.len() == 1 { self.select(dropped[0].clone(), ctx); }
            else if dropped.len() > 1 { self.error = Some("한 번에 하나의 XLSX를 선택하세요.".into()); }
        }

        egui::TopBottomPanel::bottom("footer")
            .frame(egui::Frame::default().fill(ctx.style().visuals.panel_fill).inner_margin(egui::Margin::same(8)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    muted(ui, format!("v{}", env!("CARGO_PKG_VERSION")));
                    if self.config.check_updates && !matches!(&self.update_check, Check::NotStarted) {
                        muted(ui, "│");
                        match &self.update_check {
                            Check::Checking(..) => muted(ui, "최신 버전 확인 중..."),
                            Check::Current => { ui.label(egui::RichText::new("현재 최신 버전입니다.").size(12.0).color(success_color(ctx))); }
                            Check::New(tag) => {
                                update_link(ui, tag);
                            }
                            Check::Failed => muted(ui, "버전 확인 실패"),
                            Check::NotStarted => {}
                        }
                    }
                    if self.job.is_some() { ui.spinner(); muted(ui, "변환 중"); }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        muted(ui, "Developed by MaybeCheese");
                    });
                });
            });

        let nav_width = if ctx.screen_rect().width() < 760.0 { 148.0 } else { 176.0 };
        egui::SidePanel::left("navigation")
            .resizable(false)
            .exact_width(nav_width)
            .frame(egui::Frame::default().fill(ctx.style().visuals.panel_fill).inner_margin(egui::Margin::same(10)))
            .show(ctx, |ui| {
                ui.add_space(10.0);
                for page in [Page::Archive, Page::History, Page::Favorites, Page::Settings] {
                    let selected = self.page == page;
                    let label = page.label();
                    let text = egui::RichText::new(label).size(15.0).strong();
                    let fill = if selected { nav_selected(ctx) } else { ui.visuals().widgets.inactive.bg_fill };
                    let stroke = if selected { primary_stroke(ctx) } else { ui.visuals().widgets.inactive.bg_stroke.color };
                    let response = ui.add_sized([ui.available_width(), 42.0], egui::Button::new(text).fill(fill).stroke(egui::Stroke::new(1.0_f32, stroke)));
                    if selected {
                        let marker = egui::Rect::from_min_size(response.rect.min + egui::vec2(3.0, 10.0), egui::vec2(3.0, 22.0));
                        ui.painter().rect_filled(marker, egui::CornerRadius::same(2), primary_stroke(ctx));
                    }
                    if response.clicked() && !selected {
                        self.page = page;
                        if page == Page::History { self.history_refresh = None; }
                        if page == Page::Favorites { self.favorites.refresh = None; }
                        if page == Page::Settings { self.refresh_html_theme(); }
                    }
                }
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::default().fill(ctx.style().visuals.panel_fill).inner_margin(egui::Margin::same(16)))
            .show(ctx, |ui| {
                let content_height = ui.available_height();
                egui::ScrollArea::vertical().id_salt(self.page.label()).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.heading(self.page.label());
                    ui.add_space(4.0);
                    if self.page == Page::Settings { self.show_settings(ui); return; }
                    if self.page == Page::Favorites {
                        self.favorites.show(ui, self.config.output.as_deref(), content_height);
                        return;
                    }
                    if self.page == Page::History {
                        if let Some(e) = &self.error { ui.colored_label(danger(ctx), e); }
                        if let Some(e) = &self.config_error { ui.colored_label(warning_color(ctx), e); }
                        self.show_history(ui);
                        return;
                    }
                    section(ui, |ui| {
                        section_title(ui, "원본 데이터");
                        let (status, color, hint) = self.status(ctx);
                        ui.label(egui::RichText::new(status).size(12.0).color(color));
                        if let Some(hint) = hint { muted(ui, hint); }
                        if let Some(value) = path_field(ui, "XLSX 파일 경로", &mut self.xlsx_edit, self.config.input.as_deref(), PathKind::Xlsx, self.job.is_none()) {
                            self.change_archive_path(PathKind::Xlsx, entered_path(&value), ctx);
                        }
                        ui.horizontal_wrapped(|ui| {
                            if let Some(error) = reveal_file(ui, self.config.input.as_deref(), "XLSX 위치 열기") {
                                self.error = Some(error);
                            }
                            muted(ui, "XLSX 파일을 드래그할 수 있습니다. 빈 경로 적용 시 연결 해제.");
                        });
                        ui.separator();
                        muted(ui, "필수 열 및 링크 구조를 검증한 후에만 HTML을 교체합니다.");
                    });
                    section(ui, |ui| {
                        section_title(ui, "변환 및 실행");
                        if let Some(value) = path_field(ui, "HTML 파일 경로", &mut self.html_edit, self.config.output.as_deref(), PathKind::Html, self.job.is_none()) {
                            self.change_archive_path(PathKind::Html, entered_path(&value), ctx);
                        }
                        muted(ui, "기존 HTML 선택 또는 새 저장 경로 입력.");
                        if let Some(g) = self.config.generated.as_ref().filter(|g| self.config.output.as_ref() == Some(&g.output)) {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(egui::RichText::new(format!("{}개 기록", g.records)).strong().size(15.0));
                                muted(ui, format!("{:.2} MiB", g.bytes as f64 / 1_048_576.0));
                                muted(ui, format!("마지막 생성 · {}", g.generated_at.as_deref().unwrap_or("기록 없음")));
                            });
                        }
                        let active = self.session.as_ref().is_some_and(Session::alive);
                        ui.label(egui::RichText::new(if active { "로컬 서버 실행 중 · 즐겨찾기 · 링크 열람 기록 자동 저장" } else { "아카이브를 열면 로컬 서버가 시작됩니다." }).size(12.0).color(if active { success_color(ctx) } else { muted_color(ctx) }));
                        ui.horizontal_wrapped(|ui| {
                            let exists = self.config.output.as_ref().is_some_and(|p| p.is_file());
                            let source = self.config.input.as_ref().is_some_and(|p| p.is_file());
                            let idle = self.job.is_none();
                            if primary(ui, exists && idle, "아카이브 열기").clicked() { self.open_archive(); }
                            if ui.add_enabled(source && idle && self.config.output.is_some(), egui::Button::new(if exists { "HTML 다시 생성" } else { "HTML 생성" }).min_size(egui::vec2(118.0, 34.0))).clicked() {
                                self.start(exists, ctx);
                            }
                            if let Some(error) = reveal_file(ui, self.config.output.as_deref(), "HTML 위치 열기") {
                                self.error = Some(error);
                            }
                            if active && ui.add(egui::Button::new("서버 종료").min_size(egui::vec2(88.0, 34.0))).clicked() { self.stop_session(); }
                        });
                    });
                    section(ui, |ui| {
                        section_title(ui, "작업 상태");
                        let busy = self.job.is_some();
                        let (status, color) = if busy { (format!("{}/8 단계 진행 중", self.stage), warning_color(ctx)) }
                            else if self.error.is_some() { ("작업 오류".into(), danger(ctx)) }
                            else if self.stage == 8 { ("변환 완료".into(), success_color(ctx)) }
                            else { ("대기 중".into(), ui.visuals().text_color()) };
                        ui.label(egui::RichText::new(status).size(14.0).strong().color(color));
                        if busy {
                            let fraction = self.stage.saturating_sub(1) as f32 / 8.0;
                            ui.scope(|ui| {
                                ui.visuals_mut().extreme_bg_color = ui.visuals().widgets.inactive.bg_fill;
                                ui.visuals_mut().selection.bg_fill = primary_stroke(ui.ctx());
                                conversion_progress(ui, fraction);
                            });
                        }
                        if !self.note.is_empty() { muted(ui, &self.note); }
                        if let Some(e) = &self.error { ui.colored_label(danger(ctx), e); }
                        if let Some(e) = &self.config_error { ui.colored_label(warning_color(ctx), e); }
                        if let Some(e) = &self.log_error { ui.colored_label(warning_color(ctx), e); }
                        if self.stage == 8 && !busy && self.error.is_none() {
                            if let Some(g) = self.config.generated.as_ref().filter(|g| self.config.output.as_ref() == Some(&g.output)) {
                                if let Some(report) = &g.comparison { show_comparison(ui, report); }
                                else { muted(ui, "기존 HTML이 없어 갱신 비교를 수행하지 않았습니다."); }
                            }
                        }
                        egui::CollapsingHeader::new("상세 작업 로그").show(ui, |ui| {
                            egui::ScrollArea::vertical().id_salt("worklog").max_height(210.0).stick_to_bottom(true).show(ui, |ui| {
                                for line in &self.lines { ui.label(egui::RichText::new(line).monospace().size(12.0)); }
                                if self.lines.is_empty() { muted(ui, "아직 작업 로그가 없습니다."); }
                            });
                            if let Some(path) = &self.log_path { muted(ui, path.display().to_string()); }
                        });
                    });
                });
            });

        if self.job.is_some() && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.note = "변환 중에는 창을 닫을 수 없습니다.".into();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_waits_for_explicit_approval_at_minimum_size() {
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        let mut app = ManagerApp::new(&ctx, None, Ok(Config { check_updates: false, ..Config::default() }));
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("test.xlsx");
        std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/strict_sample.xlsx"), &input).unwrap();
        let output = manager::generate(&input, false, false).unwrap().output;
        let before = std::fs::read(&output).unwrap();
        app.config.input = Some(input);
        app.config.output = Some(output.clone());
        app.start(true, &ctx);
        let deadline = Instant::now() + Duration::from_secs(10);
        while app.preview.is_none() {
            app.poll();
            assert!(app.job.is_some() && Instant::now() < deadline, "{:?}", app.error);
            std::thread::sleep(Duration::from_millis(5));
        }
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(680.0, 540.0));
        let mut frame = |events| ctx.run(egui::RawInput {
            screen_rect: Some(screen), events, ..Default::default()
        }, |ctx| app.review_dialog(ctx));
        frame(vec![]);
        let rendered = frame(vec![]);
        let pos = rendered.shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == "HTML 교체" => {
                let rect = egui::Rect::from_min_size(t.pos, t.galley.size());
                assert!(screen.contains_rect(rect) && s.clip_rect.contains_rect(rect));
                Some(rect.center())
            }
            _ => None,
        }).expect("preview approval button");
        assert_eq!(std::fs::read(&output).unwrap(), before);
        frame(vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(vec![egui::Event::PointerButton { pos, button: egui::PointerButton::Primary,
                pressed, modifiers: egui::Modifiers::NONE }]);
        }
        assert!(app.preview.is_none());
        let result = app.job.take().unwrap().recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(matches!(result, JobResult::Finished(Ok(g)) if g.comparison.as_ref().unwrap().as_ref().unwrap().new_count == 2));
    }

    #[test]
    fn section_title_survives_system_and_gui_theme_changes() {
        use egui::Theme::{Dark, Light};

        for initial_dark in [false, true] {
            for (first, next) in [(Light, Dark), (Dark, Light)] {
                let ctx = egui::Context::default();
                ctx.set_fonts(bundled_font_definitions());
                assert_eq!(ctx.system_theme(), None);
                for (dark, themes) in [(initial_dark, [first, next]), (!initial_dark, [next, first])] {
                    apply_theme(&ctx, dark);
                    for theme in themes {
                        let input = egui::RawInput { system_theme: Some(theme), ..Default::default() };
                        let output = ctx.run(input, |ctx| {
                            egui::CentralPanel::default().show(ctx, |ui| {
                                section_title(ui, "Section");
                                assert_eq!(ui.visuals().dark_mode, dark);
                                assert_eq!(ui.spacing().item_spacing, egui::vec2(10.0, 10.0));
                            });
                        });
                        assert!(!output.shapes.is_empty());
                    }
                }
            }
        }
    }

    #[test]
    fn update_link_uses_theme_accent_and_renders() {
        let ctx = egui::Context::default();
        for (dark, expected) in [(false, rgb(0,85,164)), (true, rgb(96,165,250))] {
            apply_theme(&ctx, dark);
            assert_eq!(update_link_color(ctx.style().visuals.dark_mode), expected);
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| update_link(ui, "v1.2.0"));
            });
            assert!(!output.shapes.is_empty());
        }
    }

    #[test]
    fn status_colors_follow_theme() {
        let ctx = egui::Context::default();
        for (dark, success, warning, error) in [
            (false, rgb(16,124,16), rgb(138,83,0), rgb(164,38,44)),
            (true, rgb(108,203,95), rgb(240,198,116), rgb(255,153,164)),
            (false, rgb(16,124,16), rgb(138,83,0), rgb(164,38,44)),
        ] {
            apply_theme(&ctx, dark);
            assert_eq!(success_color(&ctx), success);
            assert_eq!(warning_color(&ctx), warning);
            assert_eq!(danger(&ctx), error);
        }
    }
}
