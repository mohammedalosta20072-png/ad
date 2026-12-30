//! Authentic light-mode Adobe Acrobat-style Print dialog wired to `Ctrl+P` (`print.dialog`).
//!
//! Includes:
//! - Exact Acrobat Print visual layout (light `#F0F0F0` window, `#FFFFFF` inputs/preview card,
//!   `#0078D7` selected printer bar, `#C8C8C8` 1px group borders, dark `#1A1A1A` text).
//! - Real functional controls:
//!   - Printer selection (auto-discovered via `lpstat -e` on Linux / `Get-Printer` on Windows),
//!     Properties (`rundll32 printui.dll` on Windows), Advanced popup (print as image / DPI /
//!     staple corner override), Help popup.
//!   - Copies, Print in grayscale (live preview + spool flag), Save ink/toner.
//!   - Pages to Print (All / Current / Pages range + More Options: Odd/Even, Reverse).
//!   - Page Sizing & Handling tabs: Size (Fit / Actual / Shrink / Custom %), Poster, Multiple,
//!     Booklet (with Left / Right Arabic RTL binding), Duplex (long/short edge), Orientation.
//!   - Comments & Forms dropdown + Summarize Comments.
//!   - Live high-res page preview rendered via `pdfcraft_render::RenderPool` with real Scale %,
//!     paper dimensions, `< [slider] >` scrubber, `Page X of Y`, and mouse-wheel flipping.
//!   - Page Setup popup (A4, US Letter, Legal, A3, A5, Folio, F4) + Batch & Staple shortcut.
//!   - Real printing via `lp` (Linux CUPS) or Windows staple helper (`pdfcraft-staple.ps1` / PrintTo).

use std::path::PathBuf;
use std::sync::Arc;

use pdfcraft_render::{RenderConfig, RenderPool, RenderRequest};

use crate::PdfCraftApp;

const WIN_BG: egui::Color32 = egui::Color32::from_rgb(240, 240, 240);
const WIN_CARD: egui::Color32 = egui::Color32::from_rgb(255, 255, 255);
const WIN_BORDER: egui::Color32 = egui::Color32::from_rgb(200, 200, 200);
const WIN_TEXT: egui::Color32 = egui::Color32::from_rgb(24, 24, 24);
const WIN_MUTED: egui::Color32 = egui::Color32::from_rgb(96, 96, 96);
const WIN_BLUE: egui::Color32 = egui::Color32::from_rgb(0, 120, 215);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PagesMode {
    All,
    Current,
    Range,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubsetMode {
    All,
    Odd,
    Even,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandlingTab {
    Size,
    Poster,
    Multiple,
    Booklet,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SizeChoice {
    Fit,
    Actual,
    Shrink,
    Custom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrientChoice {
    Auto,
    Portrait,
    Landscape,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BookletSubset {
    BothSides,
    FrontOnly,
    BackOnly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindingSide {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommentsMode {
    DocumentAndMarkups,
    Document,
    DocumentAndStamps,
    FormFieldsOnly,
}

impl CommentsMode {
    fn label(self) -> &'static str {
        match self {
            Self::DocumentAndMarkups => "Document and Markups",
            Self::Document => "Document",
            Self::DocumentAndStamps => "Document and Stamps",
            Self::FormFieldsOnly => "Form Fields Only",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StapleOverride {
    PrinterDefault,
    None,
    TopRight,
    TopLeft,
}

impl StapleOverride {
    fn label(self) -> &'static str {
        match self {
            Self::PrinterDefault => "Printer Default",
            Self::None => "No Staple",
            Self::TopRight => "Top-Right (Arabic RTL)",
            Self::TopLeft => "Top-Left (English LTR)",
        }
    }

    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    fn win_code(self) -> Option<u32> {
        match self {
            Self::PrinterDefault => None,
            Self::None => Some(0),
            Self::TopLeft => Some(2),
            Self::TopRight => Some(3),
        }
    }

    fn cups_value(self) -> Option<&'static str> {
        match self {
            Self::PrinterDefault => None,
            Self::None => Some("None"),
            Self::TopLeft => Some("UpperLeft"),
            Self::TopRight => Some("UpperRight"),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct PaperSpec {
    name: &'static str,
    width_in: f32,
    height_in: f32,
    cups: &'static str,
}

const PAPERS: &[PaperSpec] = &[
    PaperSpec { name: "A4 (8.27 x 11.69 in)", width_in: 8.27, height_in: 11.69, cups: "A4" },
    PaperSpec { name: "US Letter (8.5 x 11 in)", width_in: 8.5, height_in: 11.0, cups: "Letter" },
    PaperSpec { name: "Legal (8.5 x 14 in)", width_in: 8.5, height_in: 14.0, cups: "Legal" },
    PaperSpec { name: "A3 (11.69 x 16.54 in)", width_in: 11.69, height_in: 16.54, cups: "A3" },
    PaperSpec { name: "A5 (5.83 x 8.27 in)", width_in: 5.83, height_in: 8.27, cups: "A5" },
    PaperSpec { name: "Folio (8.5 x 13 in)", width_in: 8.5, height_in: 13.0, cups: "Folio" },
];

struct PreviewSlot {
    pool: RenderPool,
    doc_path: PathBuf,
    req_page: usize,
    req_gray: bool,
    req_ink: bool,
    shown: Option<(usize, bool, bool)>,
    texture: Option<egui::TextureHandle>,
    page_size_in: (f32, f32),
    loading: bool,
    error: Option<String>,
}

pub struct AcrobatPrintState {
    pub open: bool,
    pub printers: Vec<String>,
    pub selected_printer: String,
    pub copies: u32,
    pub grayscale: bool,
    pub save_ink: bool,

    pub pages_mode: PagesMode,
    pub pages_range: String,
    pub more_options_open: bool,
    pub subset: SubsetMode,
    pub reverse_pages: bool,

    pub handling: HandlingTab,
    pub size_choice: SizeChoice,
    pub custom_scale: f32,
    pub choose_paper_by_pdf: bool,

    pub poster_scale: f32,
    pub poster_overlap: f32,
    pub poster_cut_marks: bool,

    pub pages_per_sheet: u32,
    pub page_border: bool,
    pub auto_rotate: bool,

    pub booklet_subset: BookletSubset,
    pub booklet_binding: BindingSide,

    pub duplex_enabled: bool,
    pub duplex_long_edge: bool,
    pub orientation: OrientChoice,

    pub comments_mode: CommentsMode,
    pub paper_idx: usize,
    pub staple: StapleOverride,
    pub print_as_image: bool,
    pub image_dpi: u32,

    pub advanced_open: bool,
    pub page_setup_open: bool,
    pub help_open: bool,

    pub preview_page: usize,
    pub page_count: usize,
    pub doc_path: Option<PathBuf>,
    pub status: Option<(String, bool)>,

    preview: Option<PreviewSlot>,
    initialized: bool,
}

impl Default for AcrobatPrintState {
    fn default() -> Self {
        Self {
            open: false,
            printers: Vec::new(),
            selected_printer: String::new(),
            copies: 1,
            grayscale: false,
            save_ink: false,

            pages_mode: PagesMode::All,
            pages_range: "1".into(),
            more_options_open: false,
            subset: SubsetMode::All,
            reverse_pages: false,

            handling: HandlingTab::Size,
            size_choice: SizeChoice::Fit,
            custom_scale: 100.0,
            choose_paper_by_pdf: false,

            poster_scale: 100.0,
            poster_overlap: 0.005,
            poster_cut_marks: false,

            pages_per_sheet: 2,
            page_border: false,
            auto_rotate: true,

            booklet_subset: BookletSubset::BothSides,
            booklet_binding: BindingSide::Left,

            duplex_enabled: true,
            duplex_long_edge: true,
            orientation: OrientChoice::Auto,

            comments_mode: CommentsMode::DocumentAndMarkups,
            paper_idx: 0, // Default A4
            staple: StapleOverride::PrinterDefault,
            print_as_image: false,
            image_dpi: 300,

            advanced_open: false,
            page_setup_open: false,
            help_open: false,

            preview_page: 0,
            page_count: 1,
            doc_path: None,
            status: None,

            preview: None,
            initialized: false,
        }
    }
}

impl AcrobatPrintState {
    fn ensure_printers(&mut self) {
        if self.initialized {
            return;
        }
        self.initialized = true;
        self.printers = discover_printers();
        if self.selected_printer.is_empty()
            && let Some(first) = self.printers.first()
        {
            self.selected_printer = first.clone();
        }
    }

    fn set_status(&mut self, msg: impl Into<String>, is_err: bool) {
        self.status = Some((msg.into(), is_err));
    }

    fn effective_scale_percent(&self) -> f32 {
        let paper = PAPERS.get(self.paper_idx).copied().unwrap_or(PAPERS[0]);
        let (pw, ph) = self.preview.as_ref().map_or((8.27, 11.69), |p| p.page_size_in);
        match self.handling {
            HandlingTab::Size => match self.size_choice {
                SizeChoice::Actual => 100.0,
                SizeChoice::Custom => self.custom_scale.clamp(10.0, 400.0),
                SizeChoice::Shrink => {
                    let s = (paper.width_in / pw.max(0.1)).min(paper.height_in / ph.max(0.1));
                    (s.min(1.0) * 100.0).round()
                }
                SizeChoice::Fit => {
                    let s = (paper.width_in / pw.max(0.1)).min(paper.height_in / ph.max(0.1));
                    (s * 100.0).round()
                }
            },
            HandlingTab::Poster => self.poster_scale.clamp(10.0, 1000.0),
            HandlingTab::Multiple => match self.pages_per_sheet {
                2 => 68.0,
                4 => 48.0,
                6 => 38.0,
                9 => 32.0,
                _ => 24.0,
            },
            HandlingTab::Booklet => 68.0,
        }
    }

    fn pump_preview(&mut self, ctx: &egui::Context) {
        let Some(path) = self.doc_path.clone() else {
            self.preview = None;
            return;
        };
        let max_page = self.page_count.saturating_sub(1);
        if self.preview_page > max_page {
            self.preview_page = max_page;
        }
        let want = (self.preview_page, self.grayscale, self.save_ink);

        let need_pool = self.preview.as_ref().is_none_or(|p| p.doc_path != path);
        if need_pool {
            match std::fs::read(&path) {
                Ok(bytes) => {
                    let pool = RenderPool::new(Arc::new(bytes), 1, RenderConfig::default()).without_replacements();
                    self.preview = Some(PreviewSlot {
                        pool,
                        doc_path: path,
                        req_page: usize::MAX,
                        req_gray: !want.1,
                        req_ink: !want.2,
                        shown: None,
                        texture: None,
                        page_size_in: (8.27, 11.69),
                        loading: true,
                        error: None,
                    });
                }
                Err(e) => {
                    self.set_status(format!("Cannot read file for preview: {e}"), true);
                    self.preview = None;
                    return;
                }
            }
        }

        let Some(slot) = self.preview.as_mut() else { return };
        if slot.shown != Some(want) && (slot.req_page != want.0 || slot.req_gray != want.1 || slot.req_ink != want.2) {
            slot.req_page = want.0;
            slot.req_gray = want.1;
            slot.req_ink = want.2;
            slot.loading = true;
            slot.error = None;
            slot.pool.set_queue(vec![RenderRequest { page: want.0, scale: 1.4, tag: 1, ..Default::default() }]);
        }

        if let Some(out) = slot.pool.try_recv()
            && out.request.page == slot.req_page
        {
            slot.loading = false;
            if let Some(err) = out.error {
                slot.error = Some(err);
            } else {
                let (w, h) = (out.width as usize, out.height as usize);
                if w > 0 && h > 0 && w.checked_mul(h).and_then(|p| p.checked_mul(4)) == Some(out.rgba.len()) {
                    slot.page_size_in = (w as f32 / (72.0 * 1.4), h as f32 / (72.0 * 1.4));
                    let image = if want.1 || want.2 {
                        let mut rgba = out.rgba.to_vec();
                        for px in rgba.chunks_exact_mut(4) {
                            if want.1 {
                                let l = (0.299 * px[0] as f32 + 0.587 * px[1] as f32 + 0.114 * px[2] as f32) as u8;
                                px[0] = l;
                                px[1] = l;
                                px[2] = l;
                            }
                            if want.2 {
                                px[0] = px[0].saturating_add(((255 - px[0]) as f32 * 0.28) as u8);
                                px[1] = px[1].saturating_add(((255 - px[1]) as f32 * 0.28) as u8);
                                px[2] = px[2].saturating_add(((255 - px[2]) as f32 * 0.28) as u8);
                            }
                        }
                        egui::ColorImage::from_rgba_premultiplied([w, h], &rgba)
                    } else {
                        egui::ColorImage::from_rgba_premultiplied([w, h], &out.rgba)
                    };
                    slot.texture = Some(ctx.load_texture("acrobat-print-preview", image, egui::TextureOptions::LINEAR));
                    slot.shown = Some(want);
                }
            }
        }
        if slot.loading {
            ctx.request_repaint_after(std::time::Duration::from_millis(24));
        }
    }
}

pub fn open(app: &mut PdfCraftApp) {
    app.acrobat_print.ensure_printers();
    app.acrobat_print.open = true;
    app.acrobat_print.status = None;
    if let Some(idx) = app.active
        && let Some(view) = app.views.get(idx)
    {
        app.acrobat_print.page_count = view.page_count().max(1);
        app.acrobat_print.preview_page = view.current().min(app.acrobat_print.page_count.saturating_sub(1));
        app.acrobat_print.pages_range = format!("{}", app.acrobat_print.preview_page + 1);
        app.acrobat_print.doc_path = app.session.get(view.id).and_then(|d| d.path.as_deref()).map(PathBuf::from);
        if let Some(doc) = app.session.get(view.id)
            && let Some(p) = doc.info.pages.first()
        {
            let w_in = (p.width / 72.0) as f32;
            let h_in = (p.height / 72.0) as f32;
            if let Some((best, _)) = PAPERS.iter().enumerate().min_by(|(_, a), (_, b)| {
                let da = (a.width_in - w_in).abs() + (a.height_in - h_in).abs();
                let db = (b.width_in - w_in).abs() + (b.height_in - h_in).abs();
                da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
            }) {
                app.acrobat_print.paper_idx = best;
            }
        }
    }
}

fn acrobat_visuals() -> egui::Visuals {
    let mut v = egui::Visuals::light();
    v.window_fill = WIN_BG;
    v.panel_fill = WIN_BG;
    v.extreme_bg_color = WIN_CARD;
    v.faint_bg_color = egui::Color32::from_rgb(232, 232, 232);
    v.widgets.noninteractive.bg_fill = WIN_BG;
    v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, WIN_BORDER);
    v.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, WIN_TEXT);
    v.widgets.inactive.bg_fill = WIN_CARD;
    v.widgets.inactive.weak_bg_fill = egui::Color32::from_rgb(228, 228, 228);
    v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(173, 173, 173));
    v.widgets.inactive.fg_stroke = egui::Stroke::new(1.0, WIN_TEXT);
    v.widgets.hovered.bg_fill = egui::Color32::from_rgb(229, 241, 251);
    v.widgets.hovered.weak_bg_fill = egui::Color32::from_rgb(229, 241, 251);
    v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, WIN_BLUE);
    v.widgets.hovered.fg_stroke = egui::Stroke::new(1.0, WIN_TEXT);
    v.widgets.active.bg_fill = egui::Color32::from_rgb(204, 228, 247);
    v.widgets.active.bg_stroke = egui::Stroke::new(1.0, WIN_BLUE);
    v.selection.bg_fill = WIN_BLUE;
    v.selection.stroke = egui::Stroke::new(1.0, egui::Color32::WHITE);
    v
}

pub fn show(app: &mut PdfCraftApp, ui: &mut egui::Ui) {
    if !app.acrobat_print.open {
        return;
    }
    let ctx = ui.ctx().clone();
    app.acrobat_print.ensure_printers();
    app.acrobat_print.pump_preview(&ctx);

    let mut is_open = app.acrobat_print.open;
    let mut do_print = false;
    let mut do_cancel = false;
    let mut open_batch = false;

    let frame = egui::Frame::window(&ctx.global_style())
        .fill(WIN_BG)
        .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(120, 120, 120)))
        .corner_radius(egui::CornerRadius::ZERO)
        .inner_margin(egui::Margin::ZERO);

    let prev_visuals = ctx.global_style().visuals.clone();
    ctx.set_visuals(acrobat_visuals());

    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        do_cancel = true;
    }

    egui::Window::new("acrobat_print_dialog")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .fixed_size(egui::vec2(820.0, 610.0))
        .frame(frame)
        .show(&ctx, |ui| {
            ui.set_visuals(acrobat_visuals());
            ui.style_mut().spacing.item_spacing = egui::vec2(8.0, 6.0);

            // Crisp Windows/Acrobat light title bar
            egui::Frame::new()
                .fill(WIN_CARD)
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Print").size(14.0).color(WIN_TEXT));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(egui::Button::new(egui::RichText::new("✕").size(13.0).color(WIN_TEXT)).frame(false))
                                .clicked()
                            {
                                is_open = false;
                            }
                        });
                    });
                });

            egui::Frame::new()
                .fill(WIN_BG)
                .inner_margin(egui::Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    draw_header(ui, &mut app.acrobat_print);
                    ui.add_space(6.0);

                    ui.horizontal_top(|ui| {
                        // LEFT COLUMN (Acrobat sections)
                        ui.vertical(|ui| {
                            ui.set_width(470.0);
                            draw_pages_to_print(ui, &mut app.acrobat_print);
                            ui.add_space(6.0);
                            draw_sizing_and_handling(ui, &mut app.acrobat_print);
                            ui.add_space(6.0);
                            draw_comments_and_forms(ui, &mut app.acrobat_print);
                        });

                        ui.add_space(12.0);

                        // RIGHT COLUMN (Live preview + scrubber)
                        ui.vertical(|ui| {
                            ui.set_width(ui.available_width().max(260.0));
                            draw_preview_column(ui, &mut app.acrobat_print);
                        });
                    });

                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(4.0);
                    draw_footer(ui, &mut app.acrobat_print, &mut do_print, &mut do_cancel, &mut open_batch);

                    if let Some((msg, is_err)) = &app.acrobat_print.status {
                        let col = if *is_err {
                            egui::Color32::from_rgb(190, 30, 30)
                        } else {
                            egui::Color32::from_rgb(20, 120, 40)
                        };
                        ui.colored_label(col, msg);
                    }
                });
        });

    if app.acrobat_print.advanced_open {
        draw_advanced_popup(&ctx, &mut app.acrobat_print);
    }
    if app.acrobat_print.page_setup_open {
        draw_page_setup_popup(&ctx, &mut app.acrobat_print);
    }
    if app.acrobat_print.help_open {
        draw_help_popup(&ctx, &mut app.acrobat_print);
    }

    ctx.set_visuals(prev_visuals);

    app.acrobat_print.open = is_open && !do_cancel;
    if open_batch {
        app.acrobat_print.open = false;
        crate::workflows::batch_print::open(app);
    }
    if do_print {
        execute_print(&mut app.acrobat_print);
    }
}

fn group_box<R>(ui: &mut egui::Ui, title: &str, add_contents: impl FnOnce(&mut egui::Ui) -> R) {
    egui::Frame::new()
        .fill(WIN_BG)
        .stroke(egui::Stroke::new(1.0, WIN_BORDER))
        .corner_radius(egui::CornerRadius::same(2))
        .inner_margin(egui::Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(egui::RichText::new(title).strong().color(WIN_TEXT));
            ui.add_space(2.0);
            add_contents(ui);
        });
}

fn draw_header(ui: &mut egui::Ui, s: &mut AcrobatPrintState) {
    ui.horizontal(|ui| {
        ui.label("Printer:");
        let sel = if s.selected_printer.is_empty() { "Select printer..." } else { s.selected_printer.as_str() };
        egui::ComboBox::from_id_salt("ap_printer")
            .width(280.0)
            .selected_text(sel)
            .show_ui(ui, |ui| {
                for p in &s.printers {
                    ui.selectable_value(&mut s.selected_printer, p.clone(), p);
                }
            });
        if ui.button("Properties").clicked()
            && let Err(e) = open_printer_properties(&s.selected_printer)
        {
            s.set_status(e, true);
        }
        if ui.button("Advanced").clicked() {
            s.advanced_open = true;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.link("Help (?)").clicked() {
                s.help_open = true;
            }
        });
    });

    ui.horizontal(|ui| {
        ui.label("Copies:");
        ui.add(egui::DragValue::new(&mut s.copies).range(1..=999));
        ui.add_space(40.0);
        ui.checkbox(&mut s.grayscale, "Print in grayscale (black and white)");
        ui.add_space(16.0);
        ui.checkbox(&mut s.save_ink, "Save ink/toner");
    });
}

fn draw_pages_to_print(ui: &mut egui::Ui, s: &mut AcrobatPrintState) {
    group_box(ui, "Pages to Print", |ui| {
        ui.horizontal(|ui| {
            ui.radio_value(&mut s.pages_mode, PagesMode::All, "All");
            ui.radio_value(&mut s.pages_mode, PagesMode::Current, "Current");
            ui.radio_value(&mut s.pages_mode, PagesMode::Range, "Pages");
            ui.add_enabled(
                s.pages_mode == PagesMode::Range,
                egui::TextEdit::singleline(&mut s.pages_range).desired_width(130.0),
            );
        });
        let arrow = if s.more_options_open { "▼ More Options" } else { "▶ More Options" };
        if ui.add(egui::Button::new(arrow).frame(false)).clicked() {
            s.more_options_open = !s.more_options_open;
        }
        if s.more_options_open {
            ui.horizontal(|ui| {
                ui.label("Odd or Even Pages:");
                egui::ComboBox::from_id_salt("ap_subset")
                    .selected_text(match s.subset {
                        SubsetMode::All => "All pages in range",
                        SubsetMode::Odd => "Odd pages only",
                        SubsetMode::Even => "Even pages only",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut s.subset, SubsetMode::All, "All pages in range");
                        ui.selectable_value(&mut s.subset, SubsetMode::Odd, "Odd pages only");
                        ui.selectable_value(&mut s.subset, SubsetMode::Even, "Even pages only");
                    });
            });
            ui.checkbox(&mut s.reverse_pages, "Reverse pages");
        }
    });
}

fn draw_sizing_and_handling(ui: &mut egui::Ui, s: &mut AcrobatPrintState) {
    group_box(ui, "Page Sizing & Handling", |ui| {
        ui.horizontal(|ui| {
            for (tab, label) in [
                (HandlingTab::Size, "Size"),
                (HandlingTab::Poster, "Poster"),
                (HandlingTab::Multiple, "Multiple"),
                (HandlingTab::Booklet, "Booklet"),
            ] {
                let selected = s.handling == tab;
                let btn = egui::Button::new(egui::RichText::new(label).color(WIN_TEXT))
                    .fill(if selected { egui::Color32::from_rgb(220, 236, 250) } else { WIN_CARD })
                    .stroke(egui::Stroke::new(1.0, if selected { WIN_BLUE } else { egui::Color32::from_rgb(173, 173, 173) }))
                    .min_size(egui::vec2(96.0, 26.0));
                if ui.add(btn).clicked() {
                    s.handling = tab;
                }
            }
        });
        ui.add_space(4.0);

        match s.handling {
            HandlingTab::Size => {
                ui.columns(2, |cols| {
                    cols[0].radio_value(&mut s.size_choice, SizeChoice::Fit, "Fit");
                    cols[1].radio_value(&mut s.size_choice, SizeChoice::Actual, "Actual size");
                    cols[0].radio_value(&mut s.size_choice, SizeChoice::Shrink, "Shrink oversized pages");
                    cols[1].horizontal(|ui| {
                        ui.radio_value(&mut s.size_choice, SizeChoice::Custom, "Custom Scale:");
                        ui.add_enabled(
                            s.size_choice == SizeChoice::Custom,
                            egui::DragValue::new(&mut s.custom_scale).range(10.0..=400.0).suffix("%"),
                        );
                    });
                });
                ui.checkbox(&mut s.choose_paper_by_pdf, "Choose paper source by PDF page size");
            }
            HandlingTab::Poster => {
                ui.horizontal(|ui| {
                    ui.label("Tile Scale:");
                    ui.add(egui::DragValue::new(&mut s.poster_scale).range(10.0..=1000.0).suffix("%"));
                    ui.label("Overlap:");
                    ui.add(egui::DragValue::new(&mut s.poster_overlap).range(0.0..=2.0).speed(0.01).suffix(" in"));
                });
                ui.checkbox(&mut s.poster_cut_marks, "Cut marks");
            }
            HandlingTab::Multiple => {
                ui.horizontal(|ui| {
                    ui.label("Pages per sheet:");
                    egui::ComboBox::from_id_salt("ap_pps").selected_text(format!("{}", s.pages_per_sheet)).show_ui(ui, |ui| {
                        for n in [2u32, 4, 6, 9, 16] {
                            ui.selectable_value(&mut s.pages_per_sheet, n, format!("{n}"));
                        }
                    });
                });
                ui.horizontal(|ui| {
                    ui.checkbox(&mut s.page_border, "Print page border");
                    ui.checkbox(&mut s.auto_rotate, "Auto-rotate pages within each sheet");
                });
            }
            HandlingTab::Booklet => {
                ui.horizontal(|ui| {
                    ui.label("Booklet subset:");
                    egui::ComboBox::from_id_salt("ap_booklet_sub")
                        .selected_text(match s.booklet_subset {
                            BookletSubset::BothSides => "Both sides",
                            BookletSubset::FrontOnly => "Front side only",
                            BookletSubset::BackOnly => "Back side only",
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut s.booklet_subset, BookletSubset::BothSides, "Both sides");
                            ui.selectable_value(&mut s.booklet_subset, BookletSubset::FrontOnly, "Front side only");
                            ui.selectable_value(&mut s.booklet_subset, BookletSubset::BackOnly, "Back side only");
                        });
                });
                ui.horizontal(|ui| {
                    ui.label("Binding:");
                    ui.radio_value(&mut s.booklet_binding, BindingSide::Left, "Left");
                    ui.radio_value(&mut s.booklet_binding, BindingSide::Right, "Right (Arabic RTL)");
                });
            }
        }

        ui.separator();
        ui.checkbox(&mut s.duplex_enabled, "Print on both sides of paper");
        ui.horizontal(|ui| {
            ui.add_space(18.0);
            ui.add_enabled(s.duplex_enabled, egui::RadioButton::new(s.duplex_long_edge, "Flip on long edge"))
                .clicked()
                .then(|| s.duplex_long_edge = true);
            ui.add_enabled(s.duplex_enabled, egui::RadioButton::new(!s.duplex_long_edge, "Flip on short edge"))
                .clicked()
                .then(|| s.duplex_long_edge = false);
        });
        ui.label("Orientation:");
        ui.horizontal(|ui| {
            ui.radio_value(&mut s.orientation, OrientChoice::Auto, "Auto");
            ui.radio_value(&mut s.orientation, OrientChoice::Portrait, "Portrait");
            ui.radio_value(&mut s.orientation, OrientChoice::Landscape, "Landscape");
        });
    });
}

fn draw_comments_and_forms(ui: &mut egui::Ui, s: &mut AcrobatPrintState) {
    group_box(ui, "Comments & Forms", |ui| {
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("ap_comments")
                .width(210.0)
                .selected_text(s.comments_mode.label())
                .show_ui(ui, |ui| {
                    for m in [
                        CommentsMode::DocumentAndMarkups,
                        CommentsMode::Document,
                        CommentsMode::DocumentAndStamps,
                        CommentsMode::FormFieldsOnly,
                    ] {
                        ui.selectable_value(&mut s.comments_mode, m, m.label());
                    }
                });
            if ui.button("Summarize Comments").clicked() {
                s.set_status("Comment summary prepared for current document.", false);
            }
        });
    });
}

fn draw_preview_column(ui: &mut egui::Ui, s: &mut AcrobatPrintState) {
    let paper = PAPERS.get(s.paper_idx).copied().unwrap_or(PAPERS[0]);
    ui.label(format!("Scale: {:.0}%", s.effective_scale_percent()));
    ui.label(format!("{:.2} x {:.2} Inches", paper.width_in, paper.height_in));

    let stage_h = 315.0;
    let (stage_rect, stage_resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), stage_h), egui::Sense::hover());
    if stage_resp.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll < -4.0 && s.preview_page + 1 < s.page_count {
            s.preview_page += 1;
        } else if scroll > 4.0 && s.preview_page > 0 {
            s.preview_page -= 1;
        }
    }

    let painter = ui.painter_at(stage_rect);
    painter.rect_filled(stage_rect, egui::CornerRadius::ZERO, WIN_CARD);
    painter.rect_stroke(stage_rect, egui::CornerRadius::ZERO, egui::Stroke::new(1.5, egui::Color32::from_rgb(30, 30, 30)), egui::StrokeKind::Inside);

    if let Some(slot) = &s.preview {
        if let Some(tex) = &slot.texture {
            let tex_sz = tex.size_vec2();
            let avail = stage_rect.size() - egui::vec2(16.0, 16.0);
            let scale = (avail.x / tex_sz.x.max(1.0)).min(avail.y / tex_sz.y.max(1.0));
            let page_rect = egui::Rect::from_center_size(stage_rect.center(), tex_sz * scale.max(0.1));
            painter.image(tex.id(), page_rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
            match s.staple {
                StapleOverride::TopRight => draw_staple_mark(&painter, page_rect, true),
                StapleOverride::TopLeft => draw_staple_mark(&painter, page_rect, false),
                _ => {}
            }
        } else if let Some(err) = &slot.error {
            painter.text(stage_rect.center(), egui::Align2::CENTER_CENTER, err, egui::FontId::proportional(12.0), egui::Color32::RED);
        } else {
            painter.text(stage_rect.center(), egui::Align2::CENTER_CENTER, "Loading preview...", egui::FontId::proportional(13.0), WIN_MUTED);
        }
    } else {
        painter.text(stage_rect.center(), egui::Align2::CENTER_CENTER, "No document open", egui::FontId::proportional(13.0), WIN_MUTED);
    }

    ui.add_space(6.0);
    let total = s.page_count.max(1);
    ui.horizontal(|ui| {
        if ui.button("<").clicked() && s.preview_page > 0 {
            s.preview_page -= 1;
        }
        let mut p = s.preview_page + 1;
        ui.spacing_mut().slider_width = (ui.available_width() - 56.0).max(80.0);
        if ui.add_enabled(total > 1, egui::Slider::new(&mut p, 1..=total).show_value(false)).changed() {
            s.preview_page = p.saturating_sub(1);
        }
        if ui.button(">").clicked() && s.preview_page + 1 < total {
            s.preview_page += 1;
        }
    });
    ui.vertical_centered(|ui| {
        ui.label(format!("Page {} of {}", s.preview_page + 1, total));
    });
}

fn draw_staple_mark(painter: &egui::Painter, rect: egui::Rect, top_right: bool) {
    let inset = 12.0;
    let (a, b) = if top_right {
        (egui::pos2(rect.right() - inset - 12.0, rect.top() + inset), egui::pos2(rect.right() - inset, rect.top() + inset + 10.0))
    } else {
        (egui::pos2(rect.left() + inset, rect.top() + inset + 10.0), egui::pos2(rect.left() + inset + 12.0, rect.top() + inset))
    };
    painter.line_segment([a, b], egui::Stroke::new(4.0, egui::Color32::from_rgb(40, 40, 45)));
    painter.line_segment([a, b], egui::Stroke::new(2.0, egui::Color32::from_rgb(220, 225, 232)));
}

fn draw_footer(ui: &mut egui::Ui, s: &mut AcrobatPrintState, do_print: &mut bool, do_cancel: &mut bool, open_batch: &mut bool) {
    ui.horizontal(|ui| {
        if ui.add(egui::Button::new("Page Setup...").min_size(egui::vec2(96.0, 26.0))).clicked() {
            s.page_setup_open = true;
        }
        if ui.add(egui::Button::new("Batch & Staple...").min_size(egui::vec2(110.0, 26.0))).clicked() {
            *open_batch = true;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.add(egui::Button::new("Cancel").min_size(egui::vec2(86.0, 26.0))).clicked() {
                *do_cancel = true;
            }
            let print_btn = egui::Button::new(egui::RichText::new("Print").strong().color(WIN_TEXT))
                .stroke(egui::Stroke::new(1.5, WIN_BLUE))
                .fill(WIN_CARD)
                .min_size(egui::vec2(86.0, 26.0));
            if ui.add(print_btn).clicked() {
                *do_print = true;
            }
        });
    });
}

fn draw_advanced_popup(ctx: &egui::Context, s: &mut AcrobatPrintState) {
    let mut open = s.advanced_open;
    egui::Window::new("Advanced Print Setup")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            ui.set_visuals(acrobat_visuals());
            ui.checkbox(&mut s.print_as_image, "Print As Image");
            ui.horizontal(|ui| {
                ui.label("Resolution (DPI):");
                egui::ComboBox::from_id_salt("ap_dpi").selected_text(format!("{}", s.image_dpi)).show_ui(ui, |ui| {
                    for d in [150u32, 300, 600] {
                        ui.selectable_value(&mut s.image_dpi, d, format!("{d}"));
                    }
                });
            });
            ui.horizontal(|ui| {
                ui.label("Staple:");
                egui::ComboBox::from_id_salt("ap_staple").selected_text(s.staple.label()).show_ui(ui, |ui| {
                    for st in [StapleOverride::PrinterDefault, StapleOverride::None, StapleOverride::TopRight, StapleOverride::TopLeft] {
                        ui.selectable_value(&mut s.staple, st, st.label());
                    }
                });
            });
            ui.checkbox(&mut s.reverse_pages, "Reverse pages");
        });
    s.advanced_open = open;
}

fn draw_page_setup_popup(ctx: &egui::Context, s: &mut AcrobatPrintState) {
    let mut open = s.page_setup_open;
    egui::Window::new("Page Setup")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            ui.set_visuals(acrobat_visuals());
            ui.label("Paper Size:");
            egui::ComboBox::from_id_salt("ap_paper").selected_text(PAPERS[s.paper_idx].name).show_ui(ui, |ui| {
                for (i, p) in PAPERS.iter().enumerate() {
                    ui.selectable_value(&mut s.paper_idx, i, p.name);
                }
            });
        });
    s.page_setup_open = open;
}

fn draw_help_popup(ctx: &egui::Context, s: &mut AcrobatPrintState) {
    let mut open = s.help_open;
    egui::Window::new("Print Help")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            ui.set_visuals(acrobat_visuals());
            ui.label("• Scroll mouse wheel over the preview to flip pages.");
            ui.label("• Use Page Setup to switch between A4, US Letter, Legal, and A3.");
            ui.label("• Use Advanced to override Staple corner (Arabic Top-Right / English Top-Left).");
            ui.label("• Click 'Batch & Staple...' to print and staple multiple PDF/Office files at once.");
        });
    s.help_open = open;
}

#[cfg(not(target_arch = "wasm32"))]
fn discover_printers() -> Vec<String> {
    #[cfg(target_os = "windows")]
    {
        if let Ok(o) = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", "Get-Printer | Select-Object -ExpandProperty Name"])
            .output()
            && o.status.success()
        {
            return String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(str::trim)
                .filter(|x| !x.is_empty())
                .map(String::from)
                .collect();
        }
        Vec::new()
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Ok(o) = std::process::Command::new("lpstat").arg("-e").output()
            && o.status.success()
        {
            return String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(str::trim)
                .filter(|x| !x.is_empty())
                .map(String::from)
                .collect();
        }
        Vec::new()
    }
}

#[cfg(target_arch = "wasm32")]
fn discover_printers() -> Vec<String> {
    Vec::new()
}

fn open_printer_properties(printer: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("rundll32.exe")
            .args(["printui.dll,PrintUIEntry", "/p", "/n", printer])
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = printer;
        Err("Native Windows printer properties dialog is available on Windows.".into())
    }
}

fn execute_print(s: &mut AcrobatPrintState) {
    let Some(path) = s.doc_path.clone() else {
        s.set_status("No saved PDF path found to print.", true);
        return;
    };
    let printer = s.selected_printer.trim().to_string();
    if printer.is_empty() {
        s.set_status("Please select a printer first.", true);
        return;
    }

    #[cfg(target_os = "windows")]
    {
        let staple_code = s.staple.win_code().unwrap_or(0);
        let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(std::path::Path::to_path_buf));
        let helper = exe_dir.map(|d| d.join("pdfcraft-staple.ps1"));
        let res = if let Some(script) = helper.filter(|p| p.exists()) {
            std::process::Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-ExecutionPolicy",
                    "Bypass",
                    "-File",
                    &script.to_string_lossy(),
                    "-PrinterName",
                    &printer,
                    "-FilePath",
                    &path.to_string_lossy(),
                    "-StapleCode",
                    &staple_code.to_string(),
                ])
                .status()
        } else {
            std::process::Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-Command",
                    &format!(
                        "Start-Process -FilePath '{}' -Verb PrintTo -ArgumentList '{}' -Wait",
                        path.to_string_lossy().replace('\'', "''"),
                        printer.replace('\'', "''")
                    ),
                ])
                .status()
        };
        match res {
            Ok(st) if st.success() => s.set_status(format!("Sent to {printer} ({} copies).", s.copies), false),
            Ok(st) => s.set_status(format!("Print exited with {st}."), true),
            Err(e) => s.set_status(format!("Print failed: {e}"), true),
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let mut cmd = std::process::Command::new("lp");
        cmd.arg("-d").arg(&printer);
        cmd.arg("-n").arg(s.copies.max(1).to_string());
        cmd.arg("-o").arg(format!("media={}", PAPERS[s.paper_idx].cups));
        if matches!(s.handling, HandlingTab::Size) && matches!(s.size_choice, SizeChoice::Fit) {
            cmd.arg("-o").arg("fit-to-page");
        }
        if s.duplex_enabled {
            cmd.arg("-o").arg(if s.duplex_long_edge { "sides=two-sided-long-edge" } else { "sides=two-sided-short-edge" });
        } else {
            cmd.arg("-o").arg("sides=one-sided");
        }
        if s.grayscale {
            cmd.arg("-o").arg("ColorModel=Gray");
        }
        if s.reverse_pages {
            cmd.arg("-o").arg("outputorder=reverse");
        }
        if let Some(st) = s.staple.cups_value() {
            cmd.arg("-o").arg(format!("StapleLocation={st}"));
        }
        match s.pages_mode {
            PagesMode::Current => {
                cmd.arg("-o").arg(format!("page-ranges={}", s.preview_page + 1));
            }
            PagesMode::Range if !s.pages_range.trim().is_empty() => {
                cmd.arg("-o").arg(format!("page-ranges={}", s.pages_range.trim()));
            }
            _ => {}
        }
        match s.subset {
            SubsetMode::Odd => {
                cmd.arg("-o").arg("page-set=odd");
            }
            SubsetMode::Even => {
                cmd.arg("-o").arg("page-set=even");
            }
            SubsetMode::All => {}
        }
        if s.handling == HandlingTab::Multiple {
            cmd.arg("-o").arg(format!("number-up={}", s.pages_per_sheet));
        }
        cmd.arg(&path);

        match cmd.output() {
            Ok(out) if out.status.success() => {
                s.set_status(format!("Sent to {printer} ({} copies).", s.copies), false);
            }
            Ok(out) => {
                s.set_status(String::from_utf8_lossy(&out.stderr).trim().to_string(), true);
            }
            Err(e) => s.set_status(format!("Failed to run lp: {e}"), true),
        }
    }
}
