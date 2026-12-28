//! Blocking PDF rasterisation and text extraction through Poppler and Cairo.
//!
//! Call on a blocking worker. Raster pixels are straight RGBA; selectable glyphs
//! use top-left page coordinates in points.

use crate::document_link::{DocumentLink, external_uri};
use crate::message::{PageBitmap, PageThumbnail};
use crate::raster::PageExtent;

const RENDER_WIDTH: f64 = 1000.0;
const MIN_RASTER_SHORT_EDGE: f64 = 64.0;
const MAX_RASTER_EDGE: f64 = 8192.0;
const MAX_RASTER_PIXELS: f64 = 4_194_304.0;
const INITIAL_BAND_PAGES: usize = 4;

/// Target width in device pixels for a "Continue reading" thumbnail: about 2× the 56×72
/// tile for HiDPI crispness.
pub const THUMBNAIL_WIDTH: f64 = 112.0;
pub const THUMBNAIL_MAX_HEIGHT: f64 = 160.0;

// Poppler documents hold this lock for their lifetime to protect process-wide LCMS state.
static POPPLER: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(crate) struct PopplerGuard {
    _lock: std::sync::MutexGuard<'static, ()>,
}

pub(crate) fn poppler_lock() -> PopplerGuard {
    let lock = POPPLER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    #[cfg(test)]
    {
        use std::sync::atomic::Ordering;
        let in_flight = POPPLER_IN_FLIGHT.fetch_add(1, Ordering::SeqCst) + 1;
        POPPLER_MAX_IN_FLIGHT.fetch_max(in_flight, Ordering::SeqCst);
    }
    PopplerGuard { _lock: lock }
}

impl Drop for PopplerGuard {
    fn drop(&mut self) {
        #[cfg(test)]
        POPPLER_IN_FLIGHT.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

// Poppler sections running now, and the most ever seen at once in this
// process, read by the serialisation gate.
#[cfg(test)]
static POPPLER_IN_FLIGHT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
#[cfg(test)]
static POPPLER_MAX_IN_FLIGHT: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

// Paint `page` with its annotations except sticky notes and their popups.
//
// Poppler draws a sticky note as an icon over its words; the reading view draws its own
// clickable margin marker instead.
fn render_page(page: &poppler::Page, cairo: &cairo::Context) {
    let annotations = poppler::RenderAnnotsFlags::ALL
        - poppler::RenderAnnotsFlags::TEXT
        - poppler::RenderAnnotsFlags::POPUP;
    page.render_full(cairo, false, annotations);
}

/// Render the FIRST page of a PDF to a small RGBA thumbnail.
///
/// Returns `None` on any failure, so the card keeps its generic glyph. Only page 0 is
/// rendered, at [`THUMBNAIL_WIDTH`].
pub fn render_first_page_thumbnail(path: &str) -> Option<PageThumbnail> {
    let uri = path_to_uri(path);
    let _poppler = poppler_lock();
    let doc = poppler::Document::from_file(&uri, None).ok()?;
    if doc.n_pages() < 1 {
        return None;
    }
    let page = doc.page(0)?;
    let (w_pts, h_pts) = page.size();
    if !valid_page_size(w_pts, h_pts) {
        return None;
    }
    let scale = (THUMBNAIL_WIDTH / w_pts).min(THUMBNAIL_MAX_HEIGHT / h_pts);
    let pw = (w_pts * scale).round().max(1.0) as i32;
    let ph = (h_pts * scale).round().max(1.0) as i32;

    let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, pw, ph).ok()?;
    {
        let ctx = cairo::Context::new(&surface).ok()?;
        // Poppler renders transparent otherwise.
        ctx.set_source_rgb(1.0, 1.0, 1.0);
        let _ = ctx.paint();
        ctx.scale(scale, scale);
        render_page(&page, &ctx);
    }
    let stride = surface.stride() as usize;
    let width = surface.width() as usize;
    let height = surface.height() as usize;
    let rgba = surface
        .data()
        .ok()
        .map(|data| argb32_to_rgba(&data, stride, width, height))?;

    Some(PageThumbnail {
        rgba,
        width: width as u32,
        height: height as u32,
    })
}

pub fn render_page_thumbnails(
    path: &str,
    password: Option<&str>,
    indices: &[usize],
) -> Result<Vec<PageBitmap>, String> {
    if indices.len() > crate::raster::THUMBNAIL_BATCH_LIMIT {
        return Err("Too many PDF thumbnails were requested at once.".to_string());
    }
    let uri = path_to_uri(path);
    let _poppler = poppler_lock();
    let document = poppler::Document::from_file(&uri, password)
        .map_err(|error| open_error_summary("render_page_thumbnails.open", &error))?;
    let page_count = document.n_pages().max(0) as usize;
    let mut thumbnails = Vec::with_capacity(indices.len());
    for &index in indices {
        if index >= page_count {
            continue;
        }
        let Some(page) = document.page(index as i32) else {
            continue;
        };
        let (width_points, height_points) = page.size();
        if !valid_page_size(width_points, height_points) {
            continue;
        }
        let scale = (THUMBNAIL_WIDTH / width_points).min(THUMBNAIL_MAX_HEIGHT / height_points);
        let width = (width_points * scale).round().max(1.0) as i32;
        let height = (height_points * scale).round().max(1.0) as i32;
        let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, width, height)
            .map_err(|error| backend_error_summary("render_page_thumbnails.surface", &error))?;
        {
            let context = cairo::Context::new(&surface)
                .map_err(|error| backend_error_summary("render_page_thumbnails.context", &error))?;
            context.set_source_rgb(1.0, 1.0, 1.0);
            let _ = context.paint();
            context.scale(scale, scale);
            render_page(&page, &context);
        }
        let stride = surface.stride() as usize;
        let pixel_width = surface.width() as usize;
        let pixel_height = surface.height() as usize;
        let rgba = surface
            .data()
            .map_err(|error| backend_error_summary("render_page_thumbnails.data", &error))
            .map(|data| argb32_to_rgba(&data, stride, pixel_width, pixel_height))?;
        thumbnails.push(PageBitmap {
            index,
            rgba,
            width: pixel_width as u32,
            height: pixel_height as u32,
        });
    }
    Ok(thumbnails)
}

/// The result of a PDF render pass: the bitmaps of the pages asked for, plus the geometry
/// of every page. `extents` is `total_pages` long, so the pane can scroll to a page whose
/// raster has not arrived.
pub struct PdfRender {
    pub pages: Vec<PageBitmap>,
    pub total_pages: usize,
    /// The author from the PDF document information.
    pub author: String,
    /// The on-screen extent of every page in raster device pixels, in document order, so
    /// a page's scroll offset does not move when it rasterises.
    pub extents: Vec<PageExtent>,
    /// The selectable text of each rendered page, parallel to `pages`; a drag picks lines
    /// from it for the annotation's `/Rect` and `/Contents`.
    pub text: Vec<PdfPageText>,
}

/// One line of selectable text on a PDF page, with poppler's rectangle in PDF user space
/// (points, origin bottom-left), the space an annotation's `/Rect` uses.
#[derive(Clone, Debug, PartialEq)]
pub struct PdfTextLine {
    pub text: String,
    /// `[x0, y0, x1, y1]`, normalised so `x0 <= x1` and `y0 <= y1`.
    pub rect: [f32; 4],
}

#[derive(Clone, Debug, PartialEq)]
pub struct PdfLink {
    /// Rectangle in Poppler's bottom-left page coordinates.
    pub rect: [f32; 4],
    pub target: DocumentLink,
}

/// The selectable text of a single page, plus the page's own size in points.
///
/// The size maps a bottom-left PDF rectangle onto a top-left widget box; deriving it from
/// the raster would bake in the render scale.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PdfPageText {
    pub width_pts: f32,
    pub height_pts: f32,
    pub lines: Vec<PdfTextLine>,
    /// Every character with its own box, in reading order, in points with a top-left
    /// origin, so a selection can start mid-word. Filled for rendered pages only.
    pub glyphs: enzui_iced_core::glyph_selection::GlyphText,
    pub links: Vec<PdfLink>,
}

impl PdfPageText {
    /// Replace this page's text with `text`, keeping a glyph layer already
    /// here when `text` has none (the whole-document text pass carries no
    /// boxes), and synthesizing one from the lines when neither does.
    pub fn absorb(&mut self, mut text: PdfPageText) {
        let links = std::mem::take(&mut text.links);
        self.absorb_search_text(text);
        self.links = links;
        if self.glyphs.is_empty() {
            self.glyphs = self.selectable_glyphs().into_owned();
        }
    }

    /// Merge scanned text without expanding unseen pages into per-character boxes.
    ///
    /// Existing rendered glyphs remain authoritative when the scan supplies no boxes.
    pub fn absorb_search_text(&mut self, mut text: PdfPageText) {
        if text.glyphs.is_empty() {
            text.glyphs = std::mem::take(&mut self.glyphs);
        }
        text.links = std::mem::take(&mut self.links);
        *self = text;
    }

    /// Return a hit-tested range in logical text order.
    pub fn selected_text(
        glyphs: &enzui_iced_core::glyph_selection::GlyphText,
        range: std::ops::Range<usize>,
    ) -> String {
        use unicode_bidi::{BidiClass, BidiInfo, bidi_class};
        let text = glyphs.text(range);
        if !text
            .chars()
            .any(|ch| matches!(bidi_class(ch), BidiClass::R | BidiClass::AL))
        {
            return text;
        }
        text.split('\n')
            .map(|line| {
                let bidi = BidiInfo::new(line, None);
                let Some(paragraph) = bidi.paragraphs.first() else {
                    return String::new();
                };
                let levels = bidi.reordered_levels_per_char(paragraph, paragraph.range.clone());
                let chars: Vec<_> = line.chars().collect();
                BidiInfo::reorder_visual(&levels)
                    .into_iter()
                    .map(|index| chars[index])
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The page's selectable glyphs: poppler's boxes when available, otherwise each line's
    /// characters spread evenly across its rectangle.
    pub fn selectable_glyphs(
        &self,
    ) -> std::borrow::Cow<'_, enzui_iced_core::glyph_selection::GlyphText> {
        use enzui_iced_core::glyph_selection::{Glyph, GlyphText};
        if !self.glyphs.is_empty() {
            return std::borrow::Cow::Borrowed(&self.glyphs);
        }
        let mut glyphs = Vec::new();
        for (line, text) in self.lines.iter().enumerate() {
            let [x0, y0, x1, y1] = text.rect;
            let count = text.text.chars().count().max(1) as f32;
            let advance = (x1 - x0) / count;
            let top = self.height_pts - y1;
            for (i, ch) in text.text.chars().enumerate() {
                glyphs.push(Glyph::new(
                    ch,
                    [x0 + advance * i as f32, top, advance, y1 - y0],
                    line as u32,
                ));
            }
        }
        std::borrow::Cow::Owned(GlyphText::new(glyphs))
    }
}

// How many characters of one page are selectable, so OCR noise cannot make the text
// layer cost more than the raster.
const MAX_PAGE_GLYPHS: usize = 50_000;

#[allow(unsafe_code)] // reviewed Poppler layout FFI.
fn with_text_layout<T>(
    page: &poppler::Page,
    read: impl FnOnce(&[poppler::ffi::PopplerRectangle]) -> T,
) -> T {
    use glib::translate::ToGlibPtr;
    let mut rects: *mut poppler::ffi::PopplerRectangle = std::ptr::null_mut();
    let mut count: std::os::raw::c_uint = 0;
    // SAFETY: `page` is a live PopplerPage for the call; on success poppler
    // returns an owned array of `count` rectangles, freed after copying.
    let ok = unsafe {
        poppler::ffi::poppler_page_get_text_layout(page.to_glib_none().0, &mut rects, &mut count)
    };
    if ok == glib::ffi::GFALSE || rects.is_null() {
        return read(&[]);
    }
    // SAFETY: poppler returned `count` initialised rectangles at `rects`.
    let boxes = unsafe { std::slice::from_raw_parts(rects, count as usize) };
    let result = read(boxes);
    // SAFETY: the array was allocated by Poppler with g_malloc and is ours.
    unsafe { glib::ffi::g_free(rects.cast()) };
    result
}

// Poppler adds embedding controls to its text output without adding layout entries.
fn has_layout_entry(ch: char) -> bool {
    !matches!(ch, '\u{202a}'..='\u{202c}')
}

fn page_glyphs(page: &poppler::Page) -> enzui_iced_core::glyph_selection::GlyphText {
    use enzui_iced_core::glyph_selection::{Glyph, GlyphText};
    let Some(text) = page.text() else {
        return GlyphText::default();
    };
    with_text_layout(page, |boxes| {
        let mut glyphs = Vec::new();
        let mut boxes = boxes.iter();
        for (line, text) in text.split('\n').enumerate() {
            let start = glyphs.len();
            let mut embeddings = Vec::new();
            let mut bidi = false;
            for ch in text.chars() {
                match ch {
                    '\u{202a}' | '\u{202b}' => {
                        embeddings.push(glyphs.len());
                        bidi = true;
                    }
                    '\u{202c}' => {
                        if let Some(start) = embeddings.pop() {
                            reverse_glyph_chars(&mut glyphs[start..]);
                        }
                    }
                    _ => {
                        let Some(r) = boxes.next() else { break };
                        let (x0, x1) = (r.x1.min(r.x2), r.x1.max(r.x2));
                        let (y0, y1) = (r.y1.min(r.y2), r.y1.max(r.y2));
                        glyphs.push(Glyph::new(
                            ch,
                            [x0 as f32, y0 as f32, (x1 - x0) as f32, (y1 - y0) as f32],
                            line as u32,
                        ));
                        if glyphs.len() == MAX_PAGE_GLYPHS {
                            break;
                        }
                    }
                }
            }
            // Embedding spans reorder characters within a word; layout boxes stay physical.
            while let Some(start) = embeddings.pop() {
                reverse_glyph_chars(&mut glyphs[start..]);
            }
            if bidi {
                // Poppler traverses words right to left on RTL pages; hit testing uses x order.
                glyphs[start..].sort_by(|a, b| {
                    let center = |g: &Glyph| g.rect[0] + g.rect[2] * 0.5;
                    center(a).total_cmp(&center(b))
                });
            }
            if glyphs.len() == MAX_PAGE_GLYPHS {
                break;
            }
            boxes.next(); // newline
        }
        GlyphText::new(glyphs)
    })
}

fn reverse_glyph_chars(glyphs: &mut [enzui_iced_core::glyph_selection::Glyph]) {
    for index in 0..glyphs.len() / 2 {
        let other = glyphs.len() - index - 1;
        let ch = glyphs[index].ch;
        glyphs[index].ch = glyphs[other].ch;
        glyphs[other].ch = ch;
    }
}

#[allow(unsafe_code)] // Poppler exposes annotation actions as a C tagged union.
fn page_links(document: &poppler::Document, page: &poppler::Page) -> Vec<PdfLink> {
    use glib::translate::ToGlibPtr;
    use poppler::ffi;
    use std::ffi::CStr;

    page.link_mapping()
        .iter()
        .take(2048)
        .filter_map(|mapping| {
            let raw: *const ffi::PopplerLinkMapping = mapping.to_glib_none().0;
            // SAFETY: the live mapping owns the action and each action variant's data.
            let (area, target) = unsafe {
                let action = (*raw).action.as_ref()?;
                let target = match action.type_ {
                    ffi::POPPLER_ACTION_URI => {
                        let uri = action.uri.uri;
                        if uri.is_null() {
                            return None;
                        }
                        DocumentLink::External(external_uri(CStr::from_ptr(uri).to_str().ok()?)?)
                    }
                    ffi::POPPLER_ACTION_GOTO_DEST => {
                        let dest = action.goto_dest.dest.as_ref()?;
                        let page_num = if dest.type_ == ffi::POPPLER_DEST_NAMED {
                            if dest.named_dest.is_null() {
                                return None;
                            }
                            let name = CStr::from_ptr(dest.named_dest).to_str().ok()?;
                            let named = document.find_dest(name)?;
                            let raw: *const ffi::PopplerDest = named.to_glib_none().0;
                            (*raw).page_num
                        } else {
                            dest.page_num
                        };
                        if !(1..=document.n_pages()).contains(&page_num) {
                            return None;
                        }
                        DocumentLink::PdfPage((page_num - 1) as usize)
                    }
                    _ => return None,
                };
                (&(*raw).area, target)
            };
            let rect = [
                area.x1.min(area.x2) as f32,
                area.y1.min(area.y2) as f32,
                area.x1.max(area.x2) as f32,
                area.y1.max(area.y2) as f32,
            ];
            (rect.iter().all(|v| v.is_finite()) && rect[0] < rect[2] && rect[1] < rect[3])
                .then_some(PdfLink { rect, target })
        })
        .collect()
}

const MAX_TEXT_LINE_CHARS: usize = 4_096;
pub const MAX_PDF_SEARCH_PAGES: usize = 4_096;
pub const MAX_PDF_SEARCH_TEXT_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug, Default)]
pub struct PdfSearchText {
    pub pdf_version: (u32, u32),
    pub pages: Vec<PdfPageText>,
    pub page_count: usize,
    pub truncated: bool,
}

fn rendered_text_lines(page: &poppler::Page) -> PdfPageText {
    let mut budget = MAX_PDF_SEARCH_TEXT_BYTES;
    page_text_lines(page, &mut budget, &mut false)
}

fn page_text_lines(page: &poppler::Page, budget: &mut usize, truncated: &mut bool) -> PdfPageText {
    let (w_pts, h_pts) = page.size();
    let mut out = PdfPageText {
        width_pts: w_pts as f32,
        height_pts: h_pts as f32,
        ..PdfPageText::default()
    };
    let Some(text) = page.text() else {
        return out;
    };
    with_text_layout(page, |boxes| {
        let mut offset = 0usize;
        for line in text.split('\n') {
            let count = line.chars().filter(|&ch| has_layout_entry(ch)).count();
            let rects = boxes.get(offset..offset + count);
            offset += count + 1;
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let mut chars = line.char_indices();
            let end = chars
                .nth(MAX_TEXT_LINE_CHARS)
                .map_or(line.len(), |(end, _)| end);
            *truncated |= end < line.len();
            if end > *budget {
                *truncated = true;
                *budget = 0;
                break;
            }
            *budget -= end;
            let mut rect = [
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            ];
            for r in rects.into_iter().flatten() {
                rect[0] = rect[0].min(r.x1.min(r.x2));
                rect[1] = rect[1].min(h_pts - r.y1.max(r.y2));
                rect[2] = rect[2].max(r.x1.max(r.x2));
                rect[3] = rect[3].max(h_pts - r.y1.min(r.y2));
            }
            out.lines.push(PdfTextLine {
                text: line[..end].to_owned(),
                rect: if rect.iter().all(|value| value.is_finite()) {
                    rect.map(|value| value as f32)
                } else {
                    [0.0; 4]
                },
            });
        }
    });
    out
}

/// The bounded raster size in device pixels for a page of `w_pts × h_pts`.
pub fn raster_size(w_pts: f64, h_pts: f64) -> PageExtent {
    if !valid_page_size(w_pts, h_pts) {
        return raster_size(612.0, 792.0);
    }
    let long_edge = w_pts.max(h_pts);
    let width = w_pts / long_edge;
    let height = h_pts / long_edge;
    let scale = (RENDER_WIDTH / width)
        .max(MIN_RASTER_SHORT_EDGE / width.min(height))
        .min(MAX_RASTER_EDGE)
        .min((MAX_RASTER_PIXELS / (width * height)).sqrt());
    PageExtent {
        width: (width * scale).floor().max(1.0) as u32,
        height: (height * scale).floor().max(1.0) as u32,
    }
}

fn valid_page_size(width: f64, height: f64) -> bool {
    width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0
}

/// The extent of every page of `path`, without rasterising any of them.
///
/// Poppler parses the page tree and reports sizes; nothing is rasterised. A page poppler
/// cannot produce, or one with a degenerate size, falls back to US Letter, since a
/// zero-height page would shift every offset below it.
pub fn page_extents(path: &str, password: Option<&str>) -> Result<Vec<PageExtent>, String> {
    let uri = path_to_uri(path);
    let _poppler = poppler_lock();
    let doc = poppler::Document::from_file(&uri, password)
        .map_err(|error| open_error_summary("page_extents.open", &error))?;
    let n = doc.n_pages().max(0) as usize;
    Ok((0..n).map(|i| extent_of(&doc, i)).collect())
}

// One page's extent, with the degenerate-page fallback in a single place.
fn extent_of(doc: &poppler::Document, index: usize) -> PageExtent {
    const LETTER: (f64, f64) = (612.0, 792.0);
    let (w, h) = doc
        .page(index as i32)
        .map(|p| p.size())
        .filter(|&(w, h)| valid_page_size(w, h))
        .unwrap_or(LETTER);
    raster_size(w, h)
}

/// The selectable text of every page of `path`.
///
/// A re-render after a password unlock takes the same route as the first open.
pub fn searchable_page_text(path: &str, password: Option<&str>) -> Result<PdfSearchText, String> {
    let uri = path_to_uri(path);
    let _poppler = poppler_lock();
    let doc = poppler::Document::from_file(&uri, password)
        .map_err(|error| open_error_summary("searchable_page_text.open", &error))?;
    let page_count = doc.n_pages().max(0) as usize;
    let retained = page_count.min(MAX_PDF_SEARCH_PAGES);
    let mut pages = Vec::with_capacity(retained);
    let mut budget = MAX_PDF_SEARCH_TEXT_BYTES;
    let mut truncated = retained < page_count;
    for index in 0..retained {
        let text = doc
            .page(index as i32)
            .map(|page| page_text_lines(&page, &mut budget, &mut truncated))
            .unwrap_or_default();
        pages.push(text);
        if budget == 0 {
            truncated |= index + 1 < page_count;
            break;
        }
    }
    Ok(PdfSearchText {
        pdf_version: doc.pdf_version(),
        pages,
        page_count,
        truncated,
    })
}

pub fn page_text(path: &str, password: Option<&str>) -> Vec<PdfPageText> {
    let uri = path_to_uri(path);
    let _poppler = poppler_lock();
    let Ok(doc) = poppler::Document::from_file(&uri, password) else {
        return Vec::new();
    };
    let n = doc.n_pages().max(0) as usize;
    (0..n)
        .map(|i| {
            doc.page(i as i32)
                .as_ref()
                .map(rendered_text_lines)
                .unwrap_or_default()
        })
        .collect()
}

/// Open a PDF and return its complete geometry plus the initial page rasters.
///
/// Encrypted PDFs without a password return a classified error.
pub fn render_pdf(path: &str, password: Option<&str>) -> Result<PdfRender, String> {
    let indices: Vec<usize> = (0..INITIAL_BAND_PAGES).collect();
    render_pages(path, password, &indices)
}

/// Rasterise exactly the pages in `indices` (0-based, out-of-range ignored).
///
/// Includes the geometry of every page for callers building the whole page column.
///
/// # Blocking
///
/// Rendering blocks on Poppler and Cairo and must run off the UI thread.
pub fn render_pages(
    path: &str,
    password: Option<&str>,
    indices: &[usize],
) -> Result<PdfRender, String> {
    with_render_document(path, password, |doc, total_pages| {
        let extents = (0..total_pages).map(|i| extent_of(doc, i)).collect();
        let (pages, text) = rasterise_requested(doc, total_pages, indices)?;
        Ok(PdfRender {
            pages,
            total_pages,
            author: doc
                .author()
                .map(|author| author.trim().to_owned())
                .unwrap_or_default(),
            extents,
            text,
        })
    })
}

pub(crate) fn render_page_band(
    path: &str,
    password: Option<&str>,
    indices: &[usize],
) -> Result<(Vec<PageBitmap>, Vec<PdfPageText>), String> {
    with_render_document(path, password, |doc, total_pages| {
        rasterise_requested(doc, total_pages, indices)
    })
}

fn with_render_document<T>(
    path: &str,
    password: Option<&str>,
    render: impl FnOnce(&poppler::Document, usize) -> Result<T, String>,
) -> Result<T, String> {
    let uri = path_to_uri(path);
    let _poppler = poppler_lock();
    let doc = poppler::Document::from_file(&uri, password)
        .map_err(|error| open_error_summary("render_pages.open", &error))?;
    let n = doc.n_pages().max(0) as usize;
    render(&doc, n)
}

fn rasterise_requested(
    doc: &poppler::Document,
    n: usize,
    indices: &[usize],
) -> Result<(Vec<PageBitmap>, Vec<PdfPageText>), String> {
    let mut out = Vec::with_capacity(indices.len());
    let mut text = Vec::with_capacity(indices.len());
    for &i in indices {
        if i >= n {
            continue;
        }
        let Some(page) = doc.page(i as i32) else {
            continue;
        };
        let (w_pts, h_pts) = page.size();
        if !valid_page_size(w_pts, h_pts) {
            continue;
        }
        // Collected with the raster so `pages[i]` and `text[i]` describe the same page.
        let mut page_text = rendered_text_lines(&page);
        page_text.glyphs = page_glyphs(&page);
        page_text.links = page_links(doc, &page);
        text.push(page_text);
        let extent = raster_size(w_pts, h_pts);
        let (pw, ph) = (extent.width as i32, extent.height as i32);

        let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, pw, ph)
            .map_err(|error| backend_error_summary("render_pages.surface", &error))?;
        {
            let ctx = cairo::Context::new(&surface)
                .map_err(|error| backend_error_summary("render_pages.context", &error))?;
            // Poppler renders transparent otherwise.
            ctx.set_source_rgb(1.0, 1.0, 1.0);
            let _ = ctx.paint();
            ctx.scale(f64::from(pw) / w_pts, f64::from(ph) / h_pts);
            render_page(&page, &ctx);
            ctx.status()
                .map_err(|error| backend_error_summary("render_pages.paint", &error))?;
        }
        let stride = surface.stride() as usize;
        let width = surface.width() as usize;
        let height = surface.height() as usize;
        let rgba = surface
            .data()
            .map_err(|error| backend_error_summary("render_pages.data", &error))
            .map(|data| argb32_to_rgba(&data, stride, width, height))?;

        out.push(PageBitmap {
            index: i,
            rgba,
            width: width as u32,
            height: height as u32,
        });
    }
    Ok((out, text))
}

// Convert cairo ARGB32 (premultiplied, native-endian → BGRA on LE) to straight
// RGBA, dropping row padding from `stride`.
fn argb32_to_rgba(data: &[u8], stride: usize, width: usize, height: usize) -> Vec<u8> {
    let mut out = vec![0u8; width * height * 4];
    for y in 0..height {
        let row = &data[y * stride..y * stride + width * 4];
        for x in 0..width {
            let px = &row[x * 4..x * 4 + 4];
            let b = px[0];
            let g = px[1];
            let r = px[2];
            let a = px[3];
            let o = (y * width + x) * 4;
            // Un-premultiply so iced's straight-alpha compositing matches.
            if a == 0 {
                out[o] = 0;
                out[o + 1] = 0;
                out[o + 2] = 0;
                out[o + 3] = 0;
            } else if a == 255 {
                out[o] = r;
                out[o + 1] = g;
                out[o + 2] = b;
                out[o + 3] = 255;
            } else {
                let af = a as f32 / 255.0;
                out[o] = (r as f32 / af).round().min(255.0) as u8;
                out[o + 1] = (g as f32 / af).round().min(255.0) as u8;
                out[o + 2] = (b as f32 / af).round().min(255.0) as u8;
                out[o + 3] = a;
            }
        }
    }
    out
}

// poppler wants a `file://` URI, not a bare path.
fn path_to_uri(path: &str) -> String {
    if path.starts_with("file://") {
        return path.to_string();
    }
    // GIO builds the URI from an absolute path, encoding every reserved character (`#`
    // would otherwise become a fragment).
    let abs = std::fs::canonicalize(path)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| path.to_string());
    match glib::filename_to_uri(&abs, None) {
        Ok(uri) => uri.to_string(),
        // Fallback if GIO refuses: space-only encoding.
        Err(_) => format!("file://{}", abs.replace(' ', "%20")),
    }
}

// The kind of failure a PDF open produced, resolved from the typed
// poppler / GLib error rather than from the C library's raw message.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub(crate) enum PdfOpenErrorKind {
    /// Encrypted document with no (or a wrong) password.
    Password,
    /// No file exists at the target path, or a path component is not a directory.
    NotFound,
    /// The file exists but the process cannot read it.
    Permission,
    /// The PDF structure or catalog is damaged.
    Corrupt,
    /// The input is not a supported PDF.
    Unsupported,
    /// A PDF backend or cairo rendering operation failed.
    Backend,
    /// Any other typed or untyped error.
    Unknown,
}

impl PdfOpenErrorKind {
    // A bounded, path-free, control-free user-facing summary.
    pub(crate) const fn user_summary(self) -> &'static str {
        match self {
            Self::Password => PASSWORD_PROTECTED,
            Self::NotFound => "Couldn\u{2019}t find the PDF file.",
            Self::Permission => "Couldn\u{2019}t open the PDF: permission denied.",
            Self::Corrupt => "The PDF is damaged or unreadable.",
            Self::Unsupported => "This file isn\u{2019}t a supported PDF.",
            Self::Backend => "Couldn\u{2019}t render the PDF.",
            Self::Unknown => "Couldn\u{2019}t open the PDF.",
        }
    }
}

// Classify a domain-tagged error returned by `poppler::Document::from_file`.
//
// The raw message is consulted only as a defensive password fallback after
// both known domains miss. It never becomes user-facing prose.
pub(crate) fn classify_open_error(err: &glib::Error) -> PdfOpenErrorKind {
    if let Some(kind) = err.kind::<poppler::Error>() {
        return match kind {
            poppler::Error::Encrypted => PdfOpenErrorKind::Password,
            poppler::Error::Damaged | poppler::Error::BadCatalog => PdfOpenErrorKind::Corrupt,
            poppler::Error::Invalid => PdfOpenErrorKind::Unsupported,
            // Poppler documents OpenFile as a write failure, so here it is a backend error.
            poppler::Error::OpenFile => PdfOpenErrorKind::Backend,
            _ => PdfOpenErrorKind::Unknown,
        };
    }
    if let Some(kind) = err.kind::<glib::FileError>() {
        return match kind {
            glib::FileError::Noent | glib::FileError::Notdir => PdfOpenErrorKind::NotFound,
            glib::FileError::Acces | glib::FileError::Perm => PdfOpenErrorKind::Permission,
            _ => PdfOpenErrorKind::Unknown,
        };
    }

    let lower = err.message().to_lowercase();
    if lower.contains("encrypted") || lower.contains("password") {
        return PdfOpenErrorKind::Password;
    }
    PdfOpenErrorKind::Unknown
}

// Emit raw backend detail through the single diagnostic sink.
//
// Debug formatting escapes line breaks, terminal controls, and bidi payloads
// into one physical log record. Password errors never call this function.
fn log_pdf_diagnostic(boundary: &'static str, diagnostic: &str) {
    eprintln!("[READER_PDF] boundary={boundary} diagnostic={diagnostic:?}");
}

// Translate a Poppler open failure while retaining non-password diagnostics.
pub(crate) fn open_error_summary(boundary: &'static str, error: &glib::Error) -> String {
    let kind = classify_open_error(error);
    if kind != PdfOpenErrorKind::Password {
        log_pdf_diagnostic(boundary, error.message());
    }
    kind.user_summary().to_string()
}

// Translate a cairo failure while retaining its escaped diagnostic.
fn backend_error_summary(boundary: &'static str, error: &impl std::fmt::Display) -> String {
    log_pdf_diagnostic(boundary, &error.to_string());
    PdfOpenErrorKind::Backend.user_summary().to_string()
}

/// Password-error sentinel used by [`is_password_error`] to request secure unlock.
pub const PASSWORD_PROTECTED: &str = "This PDF is password-protected.";

/// Whether an open error means the document is locked, which raises a password prompt
/// rather than an error banner.
pub fn is_password_error(message: &str) -> bool {
    message == PASSWORD_PROTECTED
}
