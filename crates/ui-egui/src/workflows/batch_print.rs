//! Batch Print & Staple + Print Presets workbench (integrated from PrintApp).
//!
//! Features:
//! - Live high-res page preview rendered via `pdfcraft_render::RenderPool` (non-blocking),
//!   with mouse-wheel scrolling, Prev/Next page buttons, grayscale preview, drop shadow,
//!   and a live visual **Staple Corner Indicator** (Top-Right for Arabic, Top-Left for English).
//! - Unified queue for PDF and Office documents (Word, PowerPoint, Excel, ODT, ODP, ODS, RTF).
//! - Automatic reading-direction detection (Arabic RTL vs English LTR, >= 50% Arabic letters).
//! - Smart Stapling Split Mode: Arabic (Top-Right) & English (Top-Left) with one-click move buttons.
//! - Named Print Presets (quick pill buttons + dropdown + save/delete custom presets in JSON).
//! - Two print modes:
//!   1. Print each file separately with its staple corner.
//!   2. Merge all queued PDFs via `Session::combine` and print as one stapled packet.
//! - Cross-platform spooling: Windows staple helper (`pdfcraft-staple.ps1` / `.py`) +
//!   `rundll32 printui.dll` printer properties; Linux CUPS (`lp`) with StapleLocation options.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use pdfcraft_render::{RenderConfig, RenderPool, RenderRequest};
use serde::{Deserialize, Serialize};

use crate::PdfCraftApp;

/// Standard Windows `DEVMODE.dmStaple` constants.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub const DM_STAPLE_NONE: u32 = 0;
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub const DM_STAPLE_TOPLEFT: u32 = 2;
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub const DM_STAPLE_TOPRIGHT: u32 = 3;

const OFFICE_EXTS: &[&str] = &[
    "doc", "docx", "docm", "dot", "dotx", "dotm", "odt", "ott", "rtf",
    "xls", "xlsx", "xlsm", "xlt", "xltx", "xltm", "ods", "ots",
    "ppt", "pptx", "pptm", "pot", "potx", "potm", "pps", "ppsx", "ppsm", "odp", "otp",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Direction {
    Arabic,
    English,
}

impl Direction {
    pub fn label(self) -> &'static str {
        match self {
            Self::Arabic => "عربي (كبس يمين)",
            Self::English => "إنجليزي (كبس يسار)",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Arabic => "AR",
            Self::English => "EN",
        }
    }

    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub fn staple_code(self) -> u32 {
        match self {
            Self::Arabic => DM_STAPLE_TOPRIGHT,
            Self::English => DM_STAPLE_TOPLEFT,
        }
    }

    pub fn cups_staple(self) -> &'static str {
        match self {
            Self::Arabic => "UpperRight",
            Self::English => "UpperLeft",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StapleMode {
    None,
    TopRight,
    TopLeft,
    AutoByDirection,
}

impl StapleMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "بدون كبس",
            Self::TopRight => "أعلى اليمين (عربي)",
            Self::TopLeft => "أعلى اليسار (إنجليزي)",
            Self::AutoByDirection => "تلقائي حسب اللغة",
        }
    }

    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub fn code_for(self, dir: Direction) -> u32 {
        match self {
            Self::None => DM_STAPLE_NONE,
            Self::TopRight => DM_STAPLE_TOPRIGHT,
            Self::TopLeft => DM_STAPLE_TOPLEFT,
            Self::AutoByDirection => dir.staple_code(),
        }
    }

    pub fn cups_for(self, dir: Direction) -> &'static str {
        match self {
            Self::None => "None",
            Self::TopRight => "UpperRight",
            Self::TopLeft => "UpperLeft",
            Self::AutoByDirection => dir.cups_staple(),
        }
    }

    fn effective_corner(self, dir: Direction) -> Option<Direction> {
        match self {
            Self::None => None,
            Self::TopRight => Some(Direction::Arabic),
            Self::TopLeft => Some(Direction::English),
            Self::AutoByDirection => Some(dir),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScaleMode {
    Fit,
    Actual,
}

impl ScaleMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Fit => "Fit (ملاءمة)",
            Self::Actual => "Actual (فعلي)",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DuplexMode {
    PrinterDefault,
    SingleSided,
    LongEdge,
    ShortEdge,
}

impl DuplexMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::PrinterDefault => "افتراضي الطابعة",
            Self::SingleSided => "وجه واحد",
            Self::LongEdge => "وجهين (طويل)",
            Self::ShortEdge => "وجهين (قصير)",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrintPreset {
    pub name: String,
    pub scaling: ScaleMode,
    pub duplex: DuplexMode,
    pub staple: StapleMode,
    pub grayscale: bool,
    pub copies: u32,
    pub builtin: bool,
}

fn default_presets() -> Vec<PrintPreset> {
    vec![
        PrintPreset {
            name: "عربي وجهين + يمين".into(),
            scaling: ScaleMode::Fit,
            duplex: DuplexMode::LongEdge,
            staple: StapleMode::TopRight,
            grayscale: false,
            copies: 1,
            builtin: true,
        },
        PrintPreset {
            name: "إنجليزي وجهين + يسار".into(),
            scaling: ScaleMode::Fit,
            duplex: DuplexMode::LongEdge,
            staple: StapleMode::TopLeft,
            grayscale: false,
            copies: 1,
            builtin: true,
        },
        PrintPreset {
            name: "عربي وجه + يمين".into(),
            scaling: ScaleMode::Fit,
            duplex: DuplexMode::SingleSided,
            staple: StapleMode::TopRight,
            grayscale: false,
            copies: 1,
            builtin: true,
        },
        PrintPreset {
            name: "إنجليزي وجه + يسار".into(),
            scaling: ScaleMode::Fit,
            duplex: DuplexMode::SingleSided,
            staple: StapleMode::TopLeft,
            grayscale: false,
            copies: 1,
            builtin: true,
        },
        PrintPreset {
            name: "بدون كبس (فعلي)".into(),
            scaling: ScaleMode::Actual,
            duplex: DuplexMode::PrinterDefault,
            staple: StapleMode::None,
            grayscale: false,
            copies: 1,
            builtin: true,
        },
    ]
}

#[derive(Clone, Debug)]
pub struct BatchItem {
    pub id: u64,
    #[allow(dead_code)]
    pub original_path: PathBuf,
    pub pdf_path: PathBuf,
    pub display_name: String,
    pub is_office_converted: bool,
    pub pages: usize,
    pub direction: Direction,
    #[allow(dead_code)]
    pub scaling: ScaleMode,
}

struct PreviewCache {
    pool: RenderPool,
    item_id: u64,
    requested_page: usize,
    requested_gray: bool,
    shown_key: Option<(u64, usize, bool)>,
    texture: Option<egui::TextureHandle>,
    error: Option<String>,
    loading: bool,
}

pub struct BatchPrintState {
    pub open: bool,
    pub items: Vec<BatchItem>,
    pub selected_id: Option<u64>,
    pub preview_page: usize,
    pub next_id: u64,
    pub printers: Vec<String>,
    pub selected_printer: String,
    pub split_stapling: bool,
    pub scaling: ScaleMode,
    pub duplex: DuplexMode,
    pub staple: StapleMode,
    pub grayscale: bool,
    pub copies: u32,
    pub presets: Vec<PrintPreset>,
    pub selected_preset: Option<usize>,
    pub new_preset_name: String,
    pub status: Option<(String, bool)>,
    preview: Option<PreviewCache>,
    initialized: bool,
}

impl Default for BatchPrintState {
    fn default() -> Self {
        Self {
            open: false,
            items: Vec::new(),
            selected_id: None,
            preview_page: 0,
            next_id: 1,
            printers: Vec::new(),
            selected_printer: String::new(),
            split_stapling: true,
            scaling: ScaleMode::Fit,
            duplex: DuplexMode::PrinterDefault,
            staple: StapleMode::AutoByDirection,
            grayscale: false,
            copies: 1,
            presets: default_presets(),
            selected_preset: None,
            new_preset_name: String::new(),
            status: None,
            preview: None,
            initialized: false,
        }
    }
}

impl BatchPrintState {
    pub fn total_faces(&self) -> usize {
        self.items.iter().map(|i| i.pages).sum()
    }

    fn selected_item(&self) -> Option<&BatchItem> {
        let id = self.selected_id?;
        self.items.iter().find(|x| x.id == id)
    }

    fn ensure_init(&mut self) {
        if self.initialized {
            return;
        }
        self.initialized = true;
        self.refresh_printers();
        self.load_presets();
    }

    fn set_status(&mut self, msg: impl Into<String>, is_err: bool) {
        self.status = Some((msg.into(), is_err));
    }

    fn refresh_printers(&mut self) {
        self.printers = discover_printers();
        if self.selected_printer.is_empty()
            && let Some(first) = self.printers.first()
        {
            self.selected_printer = first.clone();
        }
    }

    fn load_presets(&mut self) {
        let Some(path) = presets_path() else { return };
        let Ok(text) = std::fs::read_to_string(&path) else { return };
        let Ok(custom) = serde_json::from_str::<Vec<PrintPreset>>(&text) else { return };
        let mut all = default_presets();
        for mut p in custom {
            p.builtin = false;
            all.push(p);
        }
        self.presets = all;
    }

    fn save_presets(&self) {
        let Some(path) = presets_path() else { return };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let custom: Vec<&PrintPreset> = self.presets.iter().filter(|p| !p.builtin).collect();
        if let Ok(json) = serde_json::to_string_pretty(&custom) {
            let _ = std::fs::write(&path, json);
        }
    }

    fn apply_preset(&mut self, idx: usize) {
        let Some(p) = self.presets.get(idx).cloned() else { return };
        self.selected_preset = Some(idx);
        self.scaling = p.scaling;
        self.duplex = p.duplex;
        self.staple = p.staple;
        self.grayscale = p.grayscale;
        self.copies = p.copies.max(1);
        self.set_status(format!("تم تطبيق البريست: {}", p.name), false);
    }

    fn save_new_preset(&mut self) {
        let name = self.new_preset_name.trim().to_string();
        if name.is_empty() {
            self.set_status("اكتب اسماً للبريست قبل الحفظ.", true);
            return;
        }
        let preset = PrintPreset {
            name: name.clone(),
            scaling: self.scaling,
            duplex: self.duplex,
            staple: self.staple,
            grayscale: self.grayscale,
            copies: self.copies.max(1),
            builtin: false,
        };
        self.presets.push(preset);
        self.selected_preset = Some(self.presets.len().saturating_sub(1));
        self.new_preset_name.clear();
        self.save_presets();
        self.set_status(format!("تم حفظ البريست: {name}"), false);
    }

    fn delete_selected_preset(&mut self) {
        let Some(idx) = self.selected_preset else { return };
        let Some(p) = self.presets.get(idx) else { return };
        if p.builtin {
            self.set_status("لا يمكن حذف البريستات الأساسية.", true);
            return;
        }
        let name = self.presets.remove(idx).name;
        self.selected_preset = None;
        self.save_presets();
        self.set_status(format!("تم حذف البريست: {name}"), false);
    }

    pub fn add_paths(&mut self, paths: Vec<PathBuf>) {
        let mut added = 0usize;
        let mut errors = Vec::new();
        for path in paths {
            match build_item(self.next_id, &path) {
                Ok(item) => {
                    self.next_id += 1;
                    self.selected_id = Some(item.id);
                    self.preview_page = 0;
                    self.items.push(item);
                    added += 1;
                }
                Err(err) => errors.push(err),
            }
        }
        if !errors.is_empty() {
            self.set_status(format!("أُضيف {added} | أخطاء: {}", errors.join("؛ ")), true);
        } else if added > 0 {
            self.set_status(format!("تمت إضافة {added} ملف بنجاح."), false);
        }
    }

    fn select_item(&mut self, id: u64) {
        if self.selected_id != Some(id) {
            self.selected_id = Some(id);
            self.preview_page = 0;
        }
    }

    fn remove_selected(&mut self) {
        let Some(id) = self.selected_id else { return };
        if let Some(pos) = self.items.iter().position(|x| x.id == id) {
            self.items.remove(pos);
            self.selected_id = self.items.last().map(|x| x.id);
            self.preview_page = 0;
            if self.selected_id.is_none() {
                self.preview = None;
            }
        }
    }

    fn move_item_direction(&mut self, id: u64, dir: Direction) {
        if let Some(item) = self.items.iter_mut().find(|x| x.id == id) {
            item.direction = dir;
        }
    }

    fn clear_all(&mut self) {
        self.items.clear();
        self.selected_id = None;
        self.preview_page = 0;
        self.preview = None;
        self.set_status("تم مسح القائمة.", false);
    }

    fn pump_preview(&mut self, ctx: &egui::Context) {
        let Some(item) = self.selected_item().cloned() else {
            self.preview = None;
            return;
        };
        let max_page = item.pages.saturating_sub(1);
        if self.preview_page > max_page {
            self.preview_page = max_page;
        }
        let want = (item.id, self.preview_page, self.grayscale);

        let needs_pool = self.preview.as_ref().is_none_or(|c| c.item_id != item.id);
        if needs_pool {
            match std::fs::read(&item.pdf_path) {
                Ok(bytes) => {
                    let pool = RenderPool::new(Arc::new(bytes), 1, RenderConfig::default()).without_replacements();
                    self.preview = Some(PreviewCache {
                        pool,
                        item_id: item.id,
                        requested_page: usize::MAX,
                        requested_gray: !self.grayscale,
                        shown_key: None,
                        texture: None,
                        error: None,
                        loading: true,
                    });
                }
                Err(e) => {
                    self.preview = None;
                    self.set_status(format!("تعذّر فتح المعاينة: {e}"), true);
                    return;
                }
            }
        }

        let Some(cache) = self.preview.as_mut() else { return };
        if cache.shown_key != Some(want) && (cache.requested_page != want.1 || cache.requested_gray != want.2) {
            cache.requested_page = want.1;
            cache.requested_gray = want.2;
            cache.loading = true;
            cache.error = None;
            cache.pool.set_queue(vec![RenderRequest {
                page: want.1,
                scale: 1.5,
                tag: 1,
                ..Default::default()
            }]);
        }

        if let Some(out) = cache.pool.try_recv() {
            if out.request.page == cache.requested_page {
                cache.loading = false;
                if let Some(err) = out.error {
                    cache.error = Some(err);
                } else {
                    let (w, h) = (out.width as usize, out.height as usize);
                    if w > 0 && h > 0 && w.checked_mul(h).and_then(|p| p.checked_mul(4)) == Some(out.rgba.len()) {
                        let image = if want.2 {
                            let mut rgba = out.rgba.to_vec();
                            apply_grayscale(&mut rgba);
                            egui::ColorImage::from_rgba_premultiplied([w, h], &rgba)
                        } else {
                            egui::ColorImage::from_rgba_premultiplied([w, h], &out.rgba)
                        };
                        cache.texture = Some(ctx.load_texture("batch-print-preview", image, egui::TextureOptions::LINEAR));
                        cache.shown_key = Some(want);
                    }
                }
            }
        }

        if cache.loading {
            ctx.request_repaint_after(std::time::Duration::from_millis(24));
        }
    }
}

fn apply_grayscale(rgba: &mut [u8]) {
    for px in rgba.chunks_exact_mut(4) {
        let luma = (0.299 * px[0] as f32 + 0.587 * px[1] as f32 + 0.114 * px[2] as f32) as u8;
        px[0] = luma;
        px[1] = luma;
        px[2] = luma;
    }
}

fn presets_path() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("APPDATA").map(PathBuf::from)?;
    #[cfg(not(target_os = "windows"))]
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("pdfcraft").join("batch_print_presets.json"))
}

fn is_office_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| OFFICE_EXTS.iter().any(|x| x.eq_ignore_ascii_case(ext)))
}

fn is_pdf_path(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
}

fn build_item(id: u64, path: &Path) -> Result<BatchItem, String> {
    let display_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file").to_string();
    let (pdf_path, is_office_converted) = if is_pdf_path(path) {
        (path.to_path_buf(), false)
    } else if is_office_path(path) {
        let converted = convert_office_to_temp_pdf(path, id)?;
        (converted, true)
    } else {
        return Err(format!("صيغة غير مدعومة: {display_name}"));
    };

    let bytes = std::fs::read(&pdf_path).map_err(|e| format!("تعذّر قراءة {display_name}: {e}"))?;
    let pages = count_pdf_pages(&bytes);
    let direction = detect_direction(&bytes);

    Ok(BatchItem {
        id,
        original_path: path.to_path_buf(),
        pdf_path,
        display_name,
        is_office_converted,
        pages,
        direction,
        scaling: ScaleMode::Fit,
    })
}

fn convert_office_to_temp_pdf(path: &Path, id: u64) -> Result<PathBuf, String> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("doc.docx");
    let bytes = std::fs::read(path).map_err(|e| format!("تعذّر قراءة {name}: {e}"))?;
    let pdf_bytes = pdfcraft_engine::office_to_pdf(name, &Arc::new(bytes)).map_err(|e| e.to_string())?;
    let temp_dir = std::env::temp_dir().join("pdfcraft_batch_print");
    std::fs::create_dir_all(&temp_dir).map_err(|e| e.to_string())?;
    let out = temp_dir.join(format!("office_{}_{id}.pdf", std::process::id()));
    std::fs::write(&out, &*pdf_bytes).map_err(|e| e.to_string())?;
    Ok(out)
}

fn count_pdf_pages(bytes: &[u8]) -> usize {
    pdfcraft_engine::source_page_count(&Arc::new(bytes.to_vec()), None).unwrap_or(0)
}

fn detect_direction(bytes: &[u8]) -> Direction {
    let sample = String::from_utf8_lossy(&bytes[..bytes.len().min(65536)]);
    let arabic = sample.chars().filter(|c| ('\u{0600}'..='\u{06FF}').contains(c)).count();
    let latin = sample.chars().filter(|c| c.is_ascii_alphabetic()).count();
    let total = arabic + latin;
    if total == 0 {
        return Direction::English;
    }
    if arabic * 2 >= total {
        Direction::Arabic
    } else {
        Direction::English
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn discover_printers() -> Vec<String> {
    #[cfg(target_os = "windows")]
    {
        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", "Get-Printer | Select-Object -ExpandProperty Name"])
            .output();
        if let Ok(o) = out
            && o.status.success()
        {
            return String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
                .collect();
        }
        Vec::new()
    }
    #[cfg(not(target_os = "windows"))]
    {
        let out = std::process::Command::new("lpstat").arg("-e").output();
        if let Ok(o) = out
            && o.status.success()
        {
            return String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(str::trim)
                .filter(|s| !s.is_empty())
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

fn open_printer_settings(printer: &str) -> Result<(), String> {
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
        Err("إعدادات خصائص الطابعة الأصلية متاحة على ويندوز.".into())
    }
}

fn send_pdf_to_printer(pdf_path: &Path, state: &BatchPrintState, dir: Direction) -> Result<(), String> {
    let printer = state.selected_printer.trim();
    if printer.is_empty() {
        return Err("الرجاء اختيار طابعة أولاً.".into());
    }
    #[cfg(target_os = "windows")]
    {
        let staple_code = state.staple.code_for(dir);
        let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));
        let helper = exe_dir.map(|d| d.join("pdfcraft-staple.ps1"));
        if let Some(script) = helper.filter(|p| p.exists()) {
            let status = std::process::Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-ExecutionPolicy",
                    "Bypass",
                    "-File",
                    &script.to_string_lossy(),
                    "-PrinterName",
                    printer,
                    "-FilePath",
                    &pdf_path.to_string_lossy(),
                    "-StapleCode",
                    &staple_code.to_string(),
                ])
                .status()
                .map_err(|e| e.to_string())?;
            if !status.success() {
                return Err(format!("فشلت الطباعة عبر المساعد (كود {status})."));
            }
            return Ok(());
        }
        let status = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                &format!(
                    "Start-Process -FilePath '{}' -Verb PrintTo -ArgumentList '{}' -Wait",
                    pdf_path.to_string_lossy().replace('\'', "''"),
                    printer.replace('\'', "''")
                ),
            ])
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err("تعذّر إرسال الملف إلى الطابعة.".into())
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let mut cmd = std::process::Command::new("lp");
        cmd.arg("-d").arg(printer);
        cmd.arg("-n").arg(state.copies.max(1).to_string());
        cmd.arg("-o").arg(format!("StapleLocation={}", state.staple.cups_for(dir)));
        if state.scaling == ScaleMode::Fit {
            cmd.arg("-o").arg("fit-to-page");
        }
        match state.duplex {
            DuplexMode::SingleSided => {
                cmd.arg("-o").arg("sides=one-sided");
            }
            DuplexMode::LongEdge => {
                cmd.arg("-o").arg("sides=two-sided-long-edge");
            }
            DuplexMode::ShortEdge => {
                cmd.arg("-o").arg("sides=two-sided-short-edge");
            }
            DuplexMode::PrinterDefault => {}
        }
        if state.grayscale {
            cmd.arg("-o").arg("ColorModel=Gray");
        }
        cmd.arg(pdf_path);
        let out = cmd.output().map_err(|e| format!("فشل تشغيل lp: {e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
        }
    }
}

fn print_each_separately(state: &mut BatchPrintState, only_dir: Option<Direction>) {
    let targets: Vec<(PathBuf, Direction, String)> = state
        .items
        .iter()
        .filter(|i| only_dir.is_none_or(|d| i.direction == d))
        .map(|i| (i.pdf_path.clone(), i.direction, i.display_name.clone()))
        .collect();
    if targets.is_empty() {
        state.set_status("لا توجد ملفات في القائمة المحددة.", true);
        return;
    }
    let mut ok = 0usize;
    let mut errs = Vec::new();
    for (path, dir, name) in targets {
        match send_pdf_to_printer(&path, state, dir) {
            Ok(()) => ok += 1,
            Err(e) => errs.push(format!("{name}: {e}")),
        }
    }
    if errs.is_empty() {
        state.set_status(format!("تم إرسال {ok} ملف للطباعة والكبس كل ملف لحاله."), false);
    } else {
        state.set_status(format!("نجح {ok} | أخطاء: {}", errs.join("؛ ")), true);
    }
}

fn merge_and_print(app: &mut PdfCraftApp) {
    if app.batch_print.items.is_empty() {
        app.batch_print.set_status("القائمة فارغة!", true);
        return;
    }
    let mut sources: Vec<(String, Arc<Vec<u8>>)> = Vec::new();
    for item in &app.batch_print.items {
        match std::fs::read(&item.pdf_path) {
            Ok(bytes) => sources.push((item.display_name.clone(), Arc::new(bytes))),
            Err(e) => {
                app.batch_print.set_status(format!("تعذّر قراءة {}: {e}", item.display_name), true);
                return;
            }
        }
    }
    let merged = match app.session.combine(&sources) {
        Ok(bytes) => bytes,
        Err(e) => {
            app.batch_print.set_status(format!("فشل دمج الملفات: {e}"), true);
            return;
        }
    };
    let temp_dir = std::env::temp_dir().join("pdfcraft_batch_print");
    let _ = std::fs::create_dir_all(&temp_dir);
    let out = temp_dir.join(format!("merged_{}.pdf", std::process::id()));
    if let Err(e) = std::fs::write(&out, &*merged) {
        app.batch_print.set_status(format!("فشل حفظ الملف المدمج: {e}"), true);
        return;
    }
    let dir = app.batch_print.items.first().map_or(Direction::Arabic, |i| i.direction);
    match send_pdf_to_printer(&out, &app.batch_print, dir) {
        Ok(()) => app.batch_print.set_status("تم دمج جميع الملفات وإرسالها كرزمة واحدة مكبوسة.", false),
        Err(e) => app.batch_print.set_status(format!("فشلت الطباعة المجمّعة: {e}"), true),
    }
}

pub fn open(app: &mut PdfCraftApp) {
    app.batch_print.open = true;
    app.batch_print.ensure_init();
}

pub fn show(app: &mut PdfCraftApp, ui: &mut egui::Ui) {
    if !app.batch_print.open {
        return;
    }
    let ctx = ui.ctx().clone();
    app.batch_print.ensure_init();

    let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
    if !dropped.is_empty() {
        app.batch_print.add_paths(dropped);
    }
    app.batch_print.pump_preview(&ctx);

    let mut is_open = app.batch_print.open;
    let mut trigger_merge = false;
    let mut trigger_add_current = false;

    egui::Window::new("الطباعة المتقدمة والكبس والبريستات")
        .open(&mut is_open)
        .default_size([1060.0, 680.0])
        .min_size([820.0, 520.0])
        .resizable(true)
        .show(&ctx, |ui| {
            draw_top_bar(ui, &mut app.batch_print);
            ui.add_space(4.0);
            draw_presets_bar(ui, &mut app.batch_print);
            ui.separator();

            let available_h = (ui.available_height() - 62.0).max(260.0);
            ui.horizontal_top(|ui| {
                // LEFT: Queue & Smart Stapling Split
                let left_w = (ui.available_width() * 0.50).clamp(360.0, 560.0);
                ui.vertical(|ui| {
                    ui.set_width(left_w);
                    ui.set_min_height(available_h);
                    draw_actions_bar(ui, &mut app.batch_print, &mut trigger_add_current);
                    ui.add_space(4.0);
                    draw_queue(ui, &mut app.batch_print, available_h - 46.0);
                });

                ui.separator();

                // RIGHT: Live High-Res Page Preview + Staple Visual Overlay
                ui.vertical(|ui| {
                    ui.set_min_height(available_h);
                    draw_preview_panel(ui, &mut app.batch_print, available_h);
                });
            });

            ui.separator();
            draw_bottom_bar(ui, &mut app.batch_print, &mut trigger_merge);
            if let Some((msg, is_err)) = &app.batch_print.status {
                ui.add_space(3.0);
                let color = if *is_err {
                    egui::Color32::from_rgb(255, 110, 110)
                } else {
                    egui::Color32::from_rgb(137, 193, 118)
                };
                ui.colored_label(color, msg);
            }
        });

    app.batch_print.open = is_open;
    if trigger_add_current
        && let Some(idx) = app.active
        && let Some(view) = app.views.get(idx)
        && let Some(path) = app.session.get(view.id).and_then(|d| d.path.as_deref())
    {
        app.batch_print.add_paths(vec![PathBuf::from(path)]);
    }
    if trigger_merge {
        merge_and_print(app);
    }
}

fn draw_top_bar(ui: &mut egui::Ui, state: &mut BatchPrintState) {
    ui.horizontal_wrapped(|ui| {
        ui.strong("Printer:");
        egui::ComboBox::from_id_salt("bp_printer")
            .width(260.0)
            .selected_text(if state.selected_printer.is_empty() { "اختر طابعة..." } else { &state.selected_printer })
            .show_ui(ui, |ui| {
                for p in &state.printers {
                    ui.selectable_value(&mut state.selected_printer, p.clone(), p);
                }
            });
        if ui.button("Properties").clicked()
            && let Err(e) = open_printer_settings(&state.selected_printer)
        {
            state.set_status(e, true);
        }
        if ui.button("↻").on_hover_text("تحديث الطابعات").clicked() {
            state.refresh_printers();
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let faces = state.total_faces();
            let badge = egui::RichText::new(format!("Faces: {faces}"))
                .strong()
                .color(egui::Color32::from_rgb(137, 193, 118));
            egui::Frame::group(ui.style())
                .inner_margin(egui::Margin::symmetric(10, 3))
                .show(ui, |ui| {
                    ui.label(badge);
                });
        });
    });
    ui.add_space(2.0);
    ui.horizontal_wrapped(|ui| {
        ui.label("Copies:");
        ui.add(egui::DragValue::new(&mut state.copies).range(1..=99));
        ui.separator();
        ui.checkbox(&mut state.grayscale, "Print in grayscale (black and white)");
    });
}

fn draw_presets_bar(ui: &mut egui::Ui, state: &mut BatchPrintState) {
    egui::Frame::group(ui.style())
        .inner_margin(egui::Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong("بريستات:");
                let mut pick = None;
                for (i, p) in state.presets.iter().enumerate() {
                    let active = state.selected_preset == Some(i);
                    if ui.selectable_label(active, &p.name).clicked() {
                        pick = Some(i);
                    }
                }
                if let Some(i) = pick {
                    state.apply_preset(i);
                }
                ui.separator();
                ui.add(egui::TextEdit::singleline(&mut state.new_preset_name).desired_width(120.0).hint_text("اسم بريست جديد"));
                if ui.button("+ حفظ").clicked() {
                    state.save_new_preset();
                }
                if state.selected_preset.is_some_and(|i| state.presets.get(i).is_some_and(|p| !p.builtin))
                    && ui.button("حذف").clicked()
                {
                    state.delete_selected_preset();
                }
            });
            ui.add_space(3.0);
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_id_salt("bp_scale").selected_text(state.scaling.label()).show_ui(ui, |ui| {
                    ui.selectable_value(&mut state.scaling, ScaleMode::Fit, ScaleMode::Fit.label());
                    ui.selectable_value(&mut state.scaling, ScaleMode::Actual, ScaleMode::Actual.label());
                });
                egui::ComboBox::from_id_salt("bp_duplex").selected_text(state.duplex.label()).show_ui(ui, |ui| {
                    for d in [DuplexMode::PrinterDefault, DuplexMode::SingleSided, DuplexMode::LongEdge, DuplexMode::ShortEdge] {
                        ui.selectable_value(&mut state.duplex, d, d.label());
                    }
                });
                egui::ComboBox::from_id_salt("bp_staple").selected_text(state.staple.label()).show_ui(ui, |ui| {
                    for s in [StapleMode::AutoByDirection, StapleMode::TopRight, StapleMode::TopLeft, StapleMode::None] {
                        ui.selectable_value(&mut state.staple, s, s.label());
                    }
                });
            });
        });
}

fn draw_actions_bar(ui: &mut egui::Ui, state: &mut BatchPrintState, trigger_add_current: &mut bool) {
    ui.horizontal_wrapped(|ui| {
        if ui.button("+ PDF").clicked()
            && let Some(files) = rfd::FileDialog::new().add_filter("PDF", &["pdf"]).pick_files()
        {
            state.add_paths(files);
        }
        if ui.button("+ Office (Word/PPT/Excel)").clicked()
            && let Some(files) = rfd::FileDialog::new().add_filter("Office", OFFICE_EXTS).pick_files()
        {
            state.add_paths(files);
        }
        if ui.button("+ الملف المفتوح").clicked() {
            *trigger_add_current = true;
        }
        ui.checkbox(&mut state.split_stapling, "فصل الكبس");
        if ui.button("حذف").clicked() {
            state.remove_selected();
        }
        if ui.button("مسح").clicked() {
            state.clear_all();
        }
    });
}

fn draw_queue(ui: &mut egui::Ui, state: &mut BatchPrintState, height: f32) {
    let mut move_req: Option<(u64, Direction)> = None;
    let mut select_req: Option<u64> = None;

    egui::ScrollArea::vertical().max_height(height).show(ui, |ui| {
        if state.items.is_empty() {
            egui::Frame::group(ui.style())
                .inner_margin(egui::Margin::same(24))
                .show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.strong("اسحب وأفلت الملفات هنا");
                        ui.add_space(6.0);
                        ui.label("يدعم: PDF, Word, PowerPoint, Excel");
                        ui.label("أو اضغط + PDF / + Office / + الملف المفتوح");
                    });
                });
            return;
        }

        if state.split_stapling {
            ui.strong("العربية — كبس أعلى اليمين");
            draw_section_cards(ui, &state.items, Direction::Arabic, state.selected_id, &mut select_req, &mut move_req);
            ui.add_space(8.0);
            ui.strong("الإنجليزية — كبس أعلى اليسار");
            draw_section_cards(ui, &state.items, Direction::English, state.selected_id, &mut select_req, &mut move_req);
        } else {
            for item in &state.items {
                let selected = state.selected_id == Some(item.id);
                let tag = if item.is_office_converted { "Office" } else { "PDF" };
                let text = format!("[{tag} | {}] ({} ص.) {}", item.direction.short_label(), item.pages, item.display_name);
                if ui.selectable_label(selected, text).clicked() {
                    select_req = Some(item.id);
                }
            }
        }
    });

    if let Some(id) = select_req {
        state.select_item(id);
    }
    if let Some((id, dir)) = move_req {
        state.move_item_direction(id, dir);
    }
}

fn draw_section_cards(
    ui: &mut egui::Ui,
    items: &[BatchItem],
    dir: Direction,
    selected_id: Option<u64>,
    select_req: &mut Option<u64>,
    move_req: &mut Option<(u64, Direction)>,
) {
    let target = if dir == Direction::Arabic { Direction::English } else { Direction::Arabic };
    let move_label = if target == Direction::Arabic { "← عربي" } else { "إنجليزي →" };
    let mut any = false;
    for item in items.iter().filter(|i| i.direction == dir) {
        any = true;
        let is_sel = selected_id == Some(item.id);
        let fill = if is_sel {
            egui::Color32::from_rgb(52, 84, 128)
        } else {
            ui.visuals().faint_bg_color
        };
        egui::Frame::new()
            .fill(fill)
            .corner_radius(egui::CornerRadius::same(4))
            .inner_margin(egui::Margin::symmetric(8, 5))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let tag = if item.is_office_converted { "Office" } else { "PDF" };
                    let text = format!("[{tag}] {} ({} ص.)", item.display_name, item.pages);
                    if ui.selectable_label(is_sel, text).clicked() {
                        *select_req = Some(item.id);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button(move_label).clicked() {
                            *move_req = Some((item.id, target));
                        }
                    });
                });
            });
        ui.add_space(2.0);
    }
    if !any {
        ui.weak("— لا توجد ملفات —");
    }
}

fn draw_preview_panel(ui: &mut egui::Ui, state: &mut BatchPrintState, height: f32) {
    let Some(item) = state.selected_item().cloned() else {
        egui::Frame::group(ui.style())
            .inner_margin(egui::Margin::same(16))
            .show(ui, |ui| {
                ui.set_min_size(egui::vec2(ui.available_width(), height));
                ui.centered_and_justified(|ui| {
                    ui.label("اختر ملفاً من القائمة لعرض المعاينة وموضع الكبس");
                });
            });
        return;
    };

    let page_count = item.pages.max(1);
    let corner = state.staple.effective_corner(item.direction);

    // Acrobat-style header above preview
    ui.horizontal(|ui| {
        let scale_label = if state.scaling == ScaleMode::Fit { "Scale: Fit" } else { "Scale: 100%" };
        ui.label(egui::RichText::new(scale_label).strong());
        ui.separator();
        ui.label(&item.display_name);
    });

    // Main preview stage with crisp bordered white sheet + staple corner visual overlay
    let stage_h = (height - 76.0).max(200.0);
    let (stage_rect, stage_resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), stage_h), egui::Sense::hover());

    // Mouse-wheel flips pages over the preview
    if stage_resp.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll < -4.0 && state.preview_page + 1 < page_count {
            state.preview_page += 1;
        } else if scroll > 4.0 && state.preview_page > 0 {
            state.preview_page -= 1;
        }
    }

    let painter = ui.painter_at(stage_rect);
    painter.rect_filled(stage_rect, egui::CornerRadius::same(4), egui::Color32::from_rgb(232, 235, 240));
    painter.rect_stroke(stage_rect, egui::CornerRadius::same(4), egui::Stroke::new(1.0, egui::Color32::from_gray(180)), egui::StrokeKind::Inside);

    if let Some(cache) = &state.preview {
        if let Some(tex) = &cache.texture {
            let tex_size = tex.size_vec2();
            let pad = 16.0;
            let avail = stage_rect.size() - egui::vec2(pad * 2.0, pad * 2.0);
            let scale = (avail.x / tex_size.x.max(1.0)).min(avail.y / tex_size.y.max(1.0));
            let draw_size = tex_size * scale.max(0.1);
            let page_rect = egui::Rect::from_center_size(stage_rect.center(), draw_size);

            // Crisp Acrobat-style white paper sheet + outer dark border
            painter.rect_filled(page_rect, egui::CornerRadius::ZERO, egui::Color32::WHITE);
            painter.image(tex.id(), page_rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
            painter.rect_stroke(page_rect, egui::CornerRadius::ZERO, egui::Stroke::new(1.5, egui::Color32::from_gray(55)), egui::StrokeKind::Outside);

            // Visual staple indicator directly on the paper corner
            if let Some(staple_dir) = corner {
                draw_staple_indicator(&painter, page_rect, staple_dir);
            }
        } else if let Some(err) = &cache.error {
            painter.text(
                stage_rect.center(),
                egui::Align2::CENTER_CENTER,
                format!("تعذّر عرض الصفحة:\n{err}"),
                egui::FontId::proportional(13.0),
                egui::Color32::from_rgb(190, 45, 45),
            );
        } else {
            painter.text(
                stage_rect.center(),
                egui::Align2::CENTER_CENTER,
                "جارٍ تحميل المعاينة...",
                egui::FontId::proportional(14.0),
                egui::Color32::from_gray(80),
            );
        }
    }

    // Acrobat-style bottom scrubber: < [slider] >  Page X of Y
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if ui.button("<").on_hover_text("Previous page").clicked() && state.preview_page > 0 {
            state.preview_page -= 1;
        }
        let mut page_num = state.preview_page + 1;
        let slider_w = (ui.available_width() - 48.0).max(80.0);
        ui.spacing_mut().slider_width = slider_w;
        if ui.add_enabled(page_count > 1, egui::Slider::new(&mut page_num, 1..=page_count).show_value(false)).changed() {
            state.preview_page = page_num.saturating_sub(1);
        }
        if ui.button(">").on_hover_text("Next page").clicked() && state.preview_page + 1 < page_count {
            state.preview_page += 1;
        }
    });
    ui.horizontal(|ui| {
        let staple_text = match corner {
            Some(Direction::Arabic) => "Staple: Top-Right (AR)",
            Some(Direction::English) => "Staple: Top-Left (EN)",
            None => "Staple: None",
        };
        ui.small(staple_text);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(format!("Page {} of {}", state.preview_page + 1, page_count));
        });
    });
}

fn draw_staple_indicator(painter: &egui::Painter, page_rect: egui::Rect, dir: Direction) {
    let inset = 14.0;
    let (a, b, badge_pos, label) = match dir {
        Direction::Arabic => (
            egui::pos2(page_rect.right() - inset - 14.0, page_rect.top() + inset),
            egui::pos2(page_rect.right() - inset, page_rect.top() + inset + 12.0),
            egui::pos2(page_rect.right() - 8.0, page_rect.top() + 8.0),
            "كبس",
        ),
        Direction::English => (
            egui::pos2(page_rect.left() + inset, page_rect.top() + inset + 12.0),
            egui::pos2(page_rect.left() + inset + 14.0, page_rect.top() + inset),
            egui::pos2(page_rect.left() + 8.0, page_rect.top() + 8.0),
            "كبس",
        ),
    };
    // Highlighted corner ring
    let center = egui::pos2((a.x + b.x) * 0.5, (a.y + b.y) * 0.5);
    painter.circle_filled(center, 13.0, egui::Color32::from_rgba_unmultiplied(230, 80, 60, 75));
    painter.circle_stroke(center, 13.0, egui::Stroke::new(1.5, egui::Color32::from_rgb(230, 80, 60)));
    // Metallic staple bar
    painter.line_segment([a, b], egui::Stroke::new(4.0, egui::Color32::from_rgb(35, 35, 40)));
    painter.line_segment([a, b], egui::Stroke::new(2.0, egui::Color32::from_rgb(215, 220, 230)));
    // Tiny label
    let align = if dir == Direction::Arabic { egui::Align2::RIGHT_TOP } else { egui::Align2::LEFT_TOP };
    painter.text(
        egui::pos2(badge_pos.x, badge_pos.y + 24.0),
        align,
        label,
        egui::FontId::proportional(11.0),
        egui::Color32::from_rgb(220, 60, 45),
    );
}

fn draw_bottom_bar(ui: &mut egui::Ui, state: &mut BatchPrintState, trigger_merge: &mut bool) {
    ui.horizontal_wrapped(|ui| {
        if state.split_stapling {
            if ui.button("طباعة وكبس العربية فقط").clicked() {
                print_each_separately(state, Some(Direction::Arabic));
            }
            if ui.button("طباعة وكبس الإنجليزية فقط").clicked() {
                print_each_separately(state, Some(Direction::English));
            }
        }
        let print_all_btn = egui::Button::new(egui::RichText::new("كبس كل ملف لحاله (الكل)").strong())
            .fill(egui::Color32::from_rgb(70, 145, 95));
        if ui.add(print_all_btn).clicked() {
            print_each_separately(state, None);
        }
        let merge_btn = egui::Button::new(egui::RichText::new("دمج وكبس الكل معاً").strong())
            .fill(egui::Color32::from_rgb(65, 115, 190));
        if ui.add(merge_btn).clicked() {
            *trigger_merge = true;
        }
    });
}
