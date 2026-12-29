use std::collections::HashMap;
use std::fs::File;
use std::io::{Seek, SeekFrom};
use std::os::fd::IntoRawFd;

use enzui_iced_core::blocking_task::BlockingTaskDispatcher;
use iced::futures::StreamExt;
use zbus::zvariant::{Fd, OwnedObjectPath, OwnedValue, Value};

const MAX_JOB_PAGES: usize = 10_000;
const MAX_SPOOL_BYTES: u64 = 512 * 1024 * 1024;
const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const PRINT: &str = "org.freedesktop.portal.Print";
const REQUEST: &str = "org.freedesktop.portal.Request";

type Dict = HashMap<String, OwnedValue>;
type PrintError = Box<dyn std::error::Error + Send + Sync>;

pub(crate) struct Source {
    pub file: File,
    pub password: Option<String>,
    pub title: String,
    pub page_count: usize,
    pub current_page: usize,
}

pub(crate) async fn print(
    source: Source,
    parent: &str,
    dispatcher: &BlockingTaskDispatcher,
    generation: u64,
) -> Result<(), PrintError> {
    let bus = zbus::Connection::session().await?;
    let empty = Dict::new();
    // Scale the source page before compositing it onto the selected paper.
    let hints = HashMap::from([("print-scaling", Value::from("auto"))]);
    let prepare_options = HashMap::from([
        ("handle_token", Value::from("reader_prepare")),
        ("modal", Value::from(true)),
        ("has_current_page", Value::from(true)),
        ("supported_output_file_formats", Value::from(vec!["pdf"])),
    ]);
    let Some(mut choice) = request(
        &bus,
        "reader_prepare",
        "PreparePrint",
        &(
            parent,
            source.title.as_str(),
            &hints,
            &empty,
            prepare_options,
        ),
    )
    .await?
    else {
        return Ok(());
    };

    let token = u32::try_from(choice.remove("token").ok_or("Missing print token")?)?;
    let settings = Dict::try_from(choice.remove("settings").ok_or("Missing print settings")?)?;
    let setup = Dict::try_from(
        choice
            .remove("page-setup")
            .ok_or("Missing print page setup")?,
    )?;
    let title = source.title.clone();
    let native_desktop = std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktops| {
        desktops
            .split(':')
            .any(|name| name.eq_ignore_ascii_case("enzui"))
    });
    // With a PreparePrint token, enzUI spools one copy of the supplied file. GTK's
    // printer backend applies copies itself, while its file backend also needs them rendered.
    let render_copies = native_desktop || settings.contains_key("output-uri");
    let plan = PrintPlan::new(
        &settings,
        &setup,
        source.page_count,
        source.current_page,
        render_copies,
    )?;
    let document = dispatcher
        .submit(generation, move |context| {
            render(source, plan, || context.is_cancelled())
        })
        .await
        .into_result()??;
    let print_options = HashMap::from([
        ("handle_token", Value::from("reader_print")),
        ("token", Value::from(token)),
        ("supported_output_file_formats", Value::from(vec!["pdf"])),
    ]);
    request(
        &bus,
        "reader_print",
        "Print",
        &(parent, title.as_str(), Fd::from(&document), print_options),
    )
    .await?;
    Ok(())
}

async fn request<B>(
    bus: &zbus::Connection,
    handle_token: &str,
    method: &str,
    args: &B,
) -> Result<Option<Dict>, PrintError>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
{
    let sender = bus.unique_name().ok_or("Missing session bus name")?;
    let sender = sender.as_str().trim_start_matches(':').replace('.', "_");
    let path = OwnedObjectPath::try_from(format!("{PORTAL_PATH}/request/{sender}/{handle_token}"))?;
    let proxy = zbus::Proxy::new(bus, PORTAL, path.clone(), REQUEST).await?;
    let mut owners = proxy.receive_owner_changed().await?;
    let mut replies = proxy.receive_signal("Response").await?;
    let reply = bus
        .call_method(Some(PORTAL), PORTAL_PATH, Some(PRINT), method, args)
        .await?;
    if reply.body().deserialize::<OwnedObjectPath>()? != path {
        return Err("Unexpected print request path".into());
    }
    let header = reply.header();
    let owner = header.sender().ok_or("Missing print portal owner")?;
    // Activation can announce the responding owner before the method returns.
    let disconnected = async {
        while let Some(Some(current)) = owners.next().await {
            if &current != owner {
                break;
            }
        }
        None
    };
    let reply = iced::futures::future::select(replies.next(), std::pin::pin!(disconnected))
        .await
        .factor_first()
        .0
        .ok_or("Print request ended without a response")?;
    let (response, results): (u32, Dict) = reply.body().deserialize()?;
    match response {
        0 => Ok(Some(results)),
        1 => Ok(None),
        _ => Err("Print portal declined the request".into()),
    }
}

fn setting<'a>(dict: &'a Dict, key: &str) -> Option<&'a str> {
    dict.get(key).and_then(|value| <&str>::try_from(value).ok())
}

struct PrintPlan {
    pages: Vec<usize>,
    copies: usize,
    collate: bool,
    pad_copies: bool,
    paper: Paper,
    scaling: Scaling,
    dpi: (f64, f64),
}

impl PrintPlan {
    fn new(
        settings: &Dict,
        setup: &Dict,
        count: usize,
        current: usize,
        render_copies: bool,
    ) -> Result<Self, PrintError> {
        if count == 0 || count > MAX_JOB_PAGES {
            return Err("Unsupported print page count".into());
        }
        let mut pages = match setting(settings, "print-pages") {
            Some("current") if current < count => vec![current],
            Some("ranges") => page_ranges(setting(settings, "page-ranges").unwrap_or(""), count)?,
            None | Some("all") => (0..count).collect(),
            _ => return Err("Unsupported page selection".into()),
        };
        match setting(settings, "page-set") {
            Some("odd") => pages.retain(|page| page % 2 == 0),
            Some("even") => pages.retain(|page| page % 2 == 1),
            _ => {}
        }
        if setting(settings, "reverse") == Some("true") {
            pages.reverse();
        }
        let copies: usize = setting(settings, "n-copies").unwrap_or("1").parse()?;
        let copies = if render_copies { copies } else { 1 };
        let collate = setting(settings, "collate") != Some("false");
        let pad_copies = collate
            && pages.len() % 2 == 1
            && matches!(setting(settings, "duplex"), Some("vertical" | "horizontal"));
        let blanks = if pad_copies {
            copies.saturating_sub(1)
        } else {
            0
        };
        let total = pages.len().saturating_mul(copies).saturating_add(blanks);
        if copies == 0 || pages.is_empty() || total > MAX_JOB_PAGES {
            return Err("Empty or oversized print job".into());
        }
        let dpi = |axis| {
            setting(settings, axis)
                .or_else(|| setting(settings, "resolution"))
                .and_then(|dpi| dpi.parse::<u32>().ok())
                .map_or(300.0, |dpi| f64::from(dpi.clamp(72, 600)))
        };
        Ok(Self {
            pages,
            copies,
            collate,
            pad_copies,
            paper: Paper::new(setup, settings)?,
            scaling: match setting(settings, "print-scaling") {
                Some("fit") => Scaling::Fit,
                Some("none") => Scaling::Actual,
                _ => Scaling::Shrink,
            },
            dpi: (dpi("resolution-x"), dpi("resolution-y")),
        })
    }

    fn pages(&self) -> impl Iterator<Item = usize> + '_ {
        let pages = self.pages.len();
        (0..pages * self.copies).map(move |index| {
            self.pages[if self.collate {
                index % pages
            } else {
                index / self.copies
            }]
        })
    }
}

fn page_ranges(spec: &str, count: usize) -> Result<Vec<usize>, PrintError> {
    if spec.len() > 4096 {
        return Err("Print page range is too long".into());
    }
    let mut selected = vec![false; count];
    for part in spec.split(',').map(str::trim) {
        let (start, end) = part.split_once('-').unwrap_or((part, part));
        let start = start.trim().parse::<usize>()?;
        let end = end.trim().parse::<usize>()?;
        if end < start {
            return Err("Invalid print page range".into());
        }
        if start < count {
            selected[start..=end.min(count - 1)].fill(true);
        }
    }
    Ok(selected
        .iter()
        .enumerate()
        .filter_map(|(page, &yes)| yes.then_some(page))
        .collect())
}

enum Scaling {
    Shrink,
    Fit,
    Actual,
}

impl Scaling {
    fn factor(&self, available: (f64, f64), page: (f64, f64)) -> f64 {
        let fit = (available.0 / page.0).min(available.1 / page.1);
        match self {
            Self::Fit => fit,
            Self::Actual => 1.0,
            Self::Shrink => fit.min(1.0),
        }
    }
}

struct Paper {
    size: (f64, f64),
    margins: [f64; 4],
    reverse: bool,
}

impl Paper {
    fn new(setup: &Dict, settings: &Dict) -> Result<Self, PrintError> {
        let points = |key, default| {
            setup
                .get(key)
                .and_then(|value| f64::try_from(value).ok())
                .filter(|value| value.is_finite() && *value >= 0.0)
                .map_or(default, |mm| mm * 72.0 / 25.4)
        };
        let mut size = (points("Width", 612.0), points("Height", 792.0));
        let mut margins =
            ["MarginTop", "MarginRight", "MarginBottom", "MarginLeft"].map(|key| points(key, 0.0));
        let orientation = setting(setup, "Orientation")
            .or_else(|| setting(settings, "orientation"))
            .unwrap_or("portrait");
        if orientation.ends_with("landscape") {
            size = (size.1, size.0);
            margins.rotate_left(1);
        }
        if !(1.0..=14_400.0).contains(&size.0)
            || !(1.0..=14_400.0).contains(&size.1)
            || margins[1] + margins[3] >= size.0
            || margins[0] + margins[2] >= size.1
        {
            return Err("Invalid print paper geometry".into());
        }
        Ok(Self {
            size,
            margins,
            reverse: orientation.starts_with("reverse"),
        })
    }
}

fn render(
    source: Source,
    plan: PrintPlan,
    cancelled: impl Fn() -> bool,
) -> Result<File, PrintError> {
    let _poppler = crate::pdf::poppler_lock();
    let pdf = poppler::Document::from_fd(source.file.into_raw_fd(), source.password.as_deref())?;
    if pdf.n_pages() as usize != source.page_count {
        return Err("Print source page count changed".into());
    }
    if !pdf
        .permissions()
        .contains(poppler::Permissions::OK_TO_PRINT)
    {
        return Err("PDF printing is restricted".into());
    }
    let high_resolution = pdf
        .permissions()
        .contains(poppler::Permissions::OK_TO_PRINT_HIGH_RESOLUTION);
    let mut output = tempfile::tempfile()?;
    let (width, height) = plan.paper.size;
    let surface = cairo::PdfSurface::for_stream(width, height, output.try_clone()?)?;
    let max_dpi = 72.0 * 8192.0 / width.max(height);
    surface.set_fallback_resolution(plan.dpi.0.min(max_dpi), plan.dpi.1.min(max_dpi));
    let ctx = cairo::Context::new(&surface)?;
    for (index, page) in plan.pages().enumerate() {
        if cancelled() {
            return Err("Print rendering cancelled".into());
        }
        // Keep the first page of each collated copy on a fresh sheet.
        if plan.pad_copies && index > 0 && index % plan.pages.len() == 0 {
            ctx.show_page()?;
        }
        let page = pdf.page(page as i32).ok_or("Missing PDF page")?;
        let (w, h) = page.size();
        if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) {
            return Err("Invalid PDF page geometry".into());
        }
        let [top, right, bottom, left] = plan.paper.margins;
        let (print_width, print_height) = (width - left - right, height - top - bottom);
        let scale = plan.scaling.factor((print_width, print_height), (w, h));
        ctx.save()?;
        if plan.paper.reverse {
            ctx.translate(width, height);
            ctx.rotate(std::f64::consts::PI);
        }
        ctx.translate(
            left + (print_width - w * scale) / 2.0,
            top + (print_height - h * scale) / 2.0,
        );
        ctx.scale(scale, scale);
        if high_resolution {
            page.render_for_printing(&ctx);
        } else {
            // The PDF allows printing only at low resolution.
            let raster_scale = (150.0 / 72.0 * scale).min(4096.0 / w.max(h));
            let bitmap = cairo::ImageSurface::create(
                cairo::Format::Rgb24,
                (raster_scale * w).ceil().max(1.0) as i32,
                (raster_scale * h).ceil().max(1.0) as i32,
            )?;
            let raster = cairo::Context::new(&bitmap)?;
            raster.set_source_rgb(1.0, 1.0, 1.0);
            raster.paint()?;
            raster.scale(raster_scale, raster_scale);
            page.render_for_printing(&raster);
            ctx.scale(1.0 / raster_scale, 1.0 / raster_scale);
            ctx.set_source_surface(&bitmap, 0.0, 0.0)?;
            ctx.paint()?;
        }
        ctx.restore()?;
        ctx.show_page()?;
        if output.metadata()?.len() > MAX_SPOOL_BYTES {
            return Err("Print document exceeds the spool size limit".into());
        }
    }
    drop(ctx);
    surface
        .finish_output_stream()
        .map_err(|error| error.error)?;
    surface.status()?;
    if output.metadata()?.len() > MAX_SPOOL_BYTES {
        return Err("Print document exceeds the spool size limit".into());
    }
    output.seek(SeekFrom::Start(0))?;
    Ok(output)
}
