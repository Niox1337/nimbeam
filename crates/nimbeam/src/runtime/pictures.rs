use crate::*;
use cpui::{Bitmap, FileDialog, FileDialogOutcome, Ui};
use nimbeam_core::{ENSEMBLE, Pictures, flush_file};
use nimbeam_locale::t;
use std::{
    fs,
    io::Write,
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use winc_preview::{image, svg};
#[derive(Clone, PartialEq)]
pub struct PictureSpec {
    pub use_for: PictureUse,
    pub path: String,
    pub w: u64,
    pub h: u64,
    pub fit: u32,
    pub scale: f32,
    pub blur: u32,
    /// Whether an SVG icon lies on a dark ground.
    pub dark: bool,
}
impl PictureSpec {
    pub fn same(&self, other: &Self) -> bool {
        self == other
    }
}
#[derive(Clone)]
pub struct PictureWork {
    pub spec: PictureSpec,
    pub data: String,
    pub source: String,
    pub original: Option<String>,
    pub pixels: Vec<u8>,
}
pub fn picture_path(data: &str, path: &str) -> String {
    if path.len() > 32768 {
        return String::new();
    }
    let full = if path.starts_with("~/") || cfg!(windows) && path.starts_with("~\\") {
        let Some(home) = std::env::home_dir() else {
            return String::new();
        };
        home.join(&path[2..])
    } else {
        Path::new(data).join(path)
    };
    full.into_os_string().into_string().unwrap_or_default()
}
fn picture_extensions(use_for: PictureUse) -> Vec<&'static str> {
    let mut known = vec!["png", "jpg", "jpeg", "webp"];
    if cfg!(target_os = "macos") {
        known.push("heic")
    }
    if is_icon(use_for) {
        known.push("svg")
    }
    known
}
fn is_icon(use_for: PictureUse) -> bool {
    matches!(
        use_for,
        PictureUse::Agent(_) | PictureUse::Icon | PictureUse::Project(_) | PictureUse::ProjectDraft
    )
}
fn copy_picture(data: &str, path: &str, bytes: &[u8], use_for: PictureUse) -> Option<String> {
    if data.is_empty() {
        return None;
    }
    let ext = Path::new(path).extension()?.to_str()?.to_ascii_lowercase();
    if !picture_extensions(use_for).contains(&ext.as_str()) {
        return None;
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_nanos();
    let relative = format!("pictures/{stamp}.{ext}");
    fs::create_dir_all(Path::new(data).join("pictures")).ok()?;
    let target = Path::new(data).join(&relative);
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(&target).ok()?;
    let written = file.write_all(bytes);
    if written.and_then(|()| flush_file(&file)).is_err() {
        drop(file);
        let _ = fs::remove_file(target);
        return None;
    }
    Some(relative)
}
fn box_blur(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
    let count = (2 * r + 1) as u32;
    for (y, row) in src.chunks_exact(w * 4).enumerate() {
        let mut sum = [0u32; 4];
        for x in 0..=2 * r {
            let i = x.saturating_sub(r).min(w - 1) * 4;
            for k in 0..4 {
                sum[k] += row[i + k] as u32
            }
        }
        for x in 0..w {
            let left = x.saturating_sub(r) * 4;
            let right = (x + r + 1).min(w - 1) * 4;
            for k in 0..4 {
                dst[(x * h + y) * 4 + k] = ((sum[k] + count / 2) / count) as u8;
                sum[k] = sum[k] + row[right + k] as u32 - row[left + k] as u32
            }
        }
    }
}
pub fn decodes(bytes: &[u8]) -> bool {
    let spec = PictureSpec {
        use_for: PictureUse::Background(false),
        path: String::new(),
        w: 1,
        h: 1,
        fit: 1,
        scale: 1.,
        blur: 0,
        dark: false,
    };
    render(bytes, &spec).is_some()
}
/// Draws an SVG into the middle of the picture. It cannot load other files.
fn render_svg(bytes: &[u8], spec: &PictureSpec) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(bytes).ok()?;
    if text.len() > 1024 * 1024 {
        return None;
    }
    // A drawing without any fill is black, which a dark ground would hide.
    let filled = if text.contains("fill=") || text.contains("fill:") {
        text.into()
    } else {
        text.replacen("<svg ", "<svg fill=\"currentColor\" ", 1)
    };
    let [_, r, g, b] = crate::view::logos::logo_ink(spec.dark).to_be_bytes();
    let drawing = svg::load_tinted(&filled, None, None, [r, g, b, 255]).ok()?;
    let (w, h) = (spec.w as usize, spec.h as usize);
    let scale = (w as f32 / drawing.width as f32).min(h as f32 / drawing.height as f32);
    let side = |n: u32, most: usize| ((n as f32 * scale).round() as usize).clamp(1, most);
    let (dw, dh) = (side(drawing.width, w), side(drawing.height, h));
    let pixels = drawing.render(dw as u32, dh as u32).rgba;
    let mut out = vec![0; 4 * w * h];
    for (y, row) in pixels.chunks_exact(4 * dw).enumerate() {
        let at = 4 * ((y + (h - dh) / 2) * w + (w - dw) / 2);
        out[at..at + 4 * dw].copy_from_slice(row)
    }
    Some(out)
}
fn render(bytes: &[u8], spec: &PictureSpec) -> Option<Vec<u8>> {
    unsafe extern "C" {
        fn nimbeam_picture(
            bytes: *const u8,
            len: usize,
            w: i32,
            h: i32,
            fit: i32,
            scale: f32,
            out: *mut u8,
            dw: *mut i32,
            dh: *mut i32,
        ) -> i32;
    }
    if !(1..=8192).contains(&spec.w)
        || !(1..=8192).contains(&spec.h)
        || spec.fit > 3
        || spec.blur > 300
        || !(spec.scale > 0. && spec.scale <= 3.)
        || !(12..=64 * 1024 * 1024).contains(&bytes.len())
    {
        return None;
    }
    let (w, h) = (spec.w as usize, spec.h as usize);
    if is_icon(spec.use_for) && image::is_svg(Path::new(&spec.path)) {
        return render_svg(bytes, spec);
    }
    let mut out = vec![0; 4 * w * h];
    let (mut dw, mut dh) = (0, 0);
    // SAFETY: The decoder borrows the input and draws into the checked four-byte RGBA buffer.
    let ok = unsafe {
        nimbeam_picture(
            bytes.as_ptr(),
            bytes.len(),
            w as i32,
            h as i32,
            spec.fit as i32,
            spec.scale,
            out.as_mut_ptr(),
            &mut dw,
            &mut dh,
        )
    };
    if ok == 0 || dw <= 0 || dh <= 0 {
        return None;
    }
    if spec.fit == 2 {
        let stride = w * 4;
        for row in out.chunks_exact_mut(stride).take(dh as usize) {
            let mut n = dw as usize * 4;
            while n < stride {
                row.copy_within(..n.min(stride - n), n);
                n *= 2
            }
        }
        let mut n = dh as usize * stride;
        while n < out.len() {
            let count = n.min(out.len() - n);
            out.copy_within(..count, n);
            n *= 2
        }
    }
    if spec.blur > 0 {
        let mut tmp = vec![0; out.len()];
        box_blur(&out, &mut tmp, w, h, spec.blur as usize);
        box_blur(&tmp, &mut out, h, w, spec.blur as usize)
    }
    for pixel in out.as_chunks_mut::<4>().0 {
        let a = pixel[3] as u32;
        if a > 0 && a < 255 {
            for value in &mut pixel[..3] {
                *value = ((*value as u32 * 255 + a / 2) / a).min(255) as u8
            }
        }
    }
    Some(out)
}
pub fn read_picture(mut work: PictureWork) -> PictureWork {
    if work.source.is_empty() || work.source.contains('\0') {
        return work;
    }
    let Some(bytes) = bounded(Path::new(&work.source), 64 * 1024 * 1024, false) else {
        return work;
    };
    let Some(pixels) = render(&bytes, &work.spec) else {
        return work;
    };
    if work.original.is_some() {
        let Some(relative) = copy_picture(&work.data, &work.source, &bytes, work.spec.use_for)
        else {
            return work;
        };
        work.spec.path = relative
    }
    work.pixels = pixels;
    work
}
pub fn background_spec(p: &Pictures, dark: bool, size: (f32, f32), scale: f32) -> PictureSpec {
    let density = scale.clamp(1., 3.).min(2560. / size.0.max(size.1));
    let fit = match p.fit() {
        "contain" => 1,
        "tile" => 2,
        "center" => 3,
        _ => 0,
    };
    PictureSpec {
        use_for: PictureUse::Background(dark),
        path: if dark {
            p.background_dark.clone()
        } else {
            p.background.clone()
        },
        w: (size.0 * density).round().max(1.) as u64,
        h: (size.1 * density).round().max(1.) as u64,
        scale: density,
        fit,
        blur: (p.blur() * density as f64).round() as u32,
        dark: false,
    }
}
fn icon_spec(s: &State, use_for: PictureUse, path: &str, fit: u32) -> PictureSpec {
    PictureSpec {
        use_for,
        path: path.into(),
        w: 48,
        h: 48,
        fit,
        scale: 1.,
        blur: 0,
        dark: image::is_svg(Path::new(path)) && s.is_dark(),
    }
}
pub fn wanted_pictures(s: &State, scale: f32) -> Vec<PictureSpec> {
    let p = &s.settings.pictures;
    let mut out = Vec::new();
    let dark = s.is_dark() && !p.background_dark.is_empty();
    if !p.background.is_empty() && (!dark || s.pictures.edit == Some(false)) {
        out.push(background_spec(p, false, s.pictures.size, scale))
    }
    if !p.background_dark.is_empty() && (dark || s.pictures.edit == Some(true)) {
        out.push(background_spec(p, true, s.pictures.size, scale))
    }
    if !p.welcome.is_empty() {
        out.push(PictureSpec {
            use_for: PictureUse::Welcome,
            path: p.welcome.clone(),
            w: 400,
            h: 160,
            fit: 1,
            scale: 1.,
            blur: 0,
            dark: false,
        })
    }
    if !p.agents.is_empty() {
        for agent in ENSEMBLE {
            let profile = agent.profile();
            if let Some(path) = p
                .agents
                .get(profile.label)
                .or_else(|| p.agents.get(profile.program))
                && !path.is_empty()
            {
                out.push(icon_spec(s, PictureUse::Agent(agent), path, 0))
            }
        }
    }
    for project in s.settings.visible_projects() {
        if !project.icon.is_empty() {
            out.push(icon_spec(
                s,
                PictureUse::project(&project.folder),
                &project.icon,
                1,
            ))
        }
    }
    if let Some(draft) = &s.project.draft
        && !draft.icon.is_empty()
    {
        out.push(icon_spec(s, PictureUse::ProjectDraft, &draft.icon, 1))
    }
    for custom in &s.settings.custom_agents {
        if !custom.icon.is_empty() {
            let use_for = PictureUse::Agent(custom.agent());
            out.push(icon_spec(s, use_for, &custom.icon, 1))
        }
    }
    if let Some(edit) = &s.custom.edit
        && !edit.icon.is_empty()
    {
        out.push(icon_spec(s, PictureUse::Icon, &edit.icon, 1))
    }
    out
}
pub fn finish_picture(s: &mut State, work: PictureWork, scale: f32) {
    let use_for = work.spec.use_for;
    if let Some(old) = work.original {
        if work.pixels.is_empty() {
            s.notice = t!("Could not import the picture.").into();
            return;
        }
        let p = &mut s.settings.pictures;
        let path = match use_for {
            PictureUse::Background(true) => &mut p.background_dark,
            PictureUse::Background(false) => &mut p.background,
            PictureUse::ProjectDraft => match &mut s.project.draft {
                Some(draft) => &mut draft.icon,
                None => return,
            },
            _ => match &mut s.custom.edit {
                Some(edit) => &mut edit.icon,
                None => return,
            },
        };
        if old != *path {
            return;
        }
        path.clone_from(&work.spec.path);
        s.save_settings |= !is_icon(use_for)
    }
    if !wanted_pictures(s, scale).contains(&work.spec) {
        return;
    }
    let image = Bitmap::from_rgba(work.spec.w as u32, work.spec.h as u32, work.pixels);
    s.pictures
        .loaded
        .retain(|item| item.spec.use_for != use_for);
    if image.is_none() {
        s.notice = t!("Could not open a picture.").into()
    }
    s.pictures.loaded.push(LoadedPicture {
        spec: work.spec,
        image,
    })
}
#[derive(Default)]
pub struct PictureJob {
    running: Option<Worker<PictureWork>>,
    picking: Option<PictureSpec>,
}
pub fn picture_work(s: &mut State, job: &mut PictureJob, ui: &mut Ui<'_>, notify: &Notify) {
    let scale = ui.scale_factor();
    let (w, h) = ui.window_size();
    let place = s.picture_place(w, h);
    let size = (place.w, place.h);
    let now = ui.elapsed().as_nanos() as u64;
    if s.pictures.size != size || s.pictures.adjusting {
        if s.pictures
            .loaded
            .iter()
            .any(|i| matches!(i.spec.use_for, PictureUse::Background(_)))
        {
            s.pictures.due_ns = now.saturating_add(180_000_000)
        }
        s.pictures.adjusting = false;
        s.pictures.size = size
    }
    if now >= s.pictures.due_ns {
        s.pictures.due_ns = 0
    } else {
        ui.request_repaint_after(Duration::from_nanos(s.pictures.due_ns - now))
    }
    if let Some(worker) = &job.running {
        match worker.result() {
            Ok(work) => finish_picture(s, work, scale),
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(_) => s.notice = t!("Could not open a picture.").into(),
        }
        job.running = None;
        s.pictures.busy = false
    }
    if std::mem::take(&mut s.pictures.choose)
        && let Some(spec) = match (&s.custom.edit, &s.project.draft, s.pictures.edit) {
            (Some(edit), _, _) => Some(icon_spec(s, PictureUse::Icon, &edit.icon, 1)),
            (_, Some(p), _) => Some(icon_spec(s, PictureUse::ProjectDraft, &p.icon, 1)),
            (_, _, Some(dark)) => Some(background_spec(&s.settings.pictures, dark, size, scale)),
            _ => None,
        }
    {
        let known = picture_extensions(spec.use_for);
        job.picking = Some(spec);
        ui.show_file_dialog(
            "pictures",
            FileDialog::open_file()
                .title(t!("Choose"))
                .filter(t!("Pictures"), &known),
        )
    }
    let mut next = None;
    if let Some(outcome) = ui.file_dialog_outcome("pictures")
        && let Some(mut spec) = job.picking.take()
    {
        match outcome {
            FileDialogOutcome::Chosen(paths) => {
                if let Some(path) = paths.first().and_then(|p| p.to_str()) {
                    let old = std::mem::replace(&mut spec.path, path.into());
                    next = Some((spec, Some(old)))
                }
            }
            FileDialogOutcome::Unavailable => {
                s.notice = t!("Could not open the picture picker.").into()
            }
            _ => {}
        }
    }
    let wanted = wanted_pictures(s, scale);
    s.pictures.loaded.retain(|item| {
        wanted
            .iter()
            .any(|spec| spec.use_for == item.spec.use_for && spec.path == item.spec.path)
    });
    if job.picking.is_some() {
        return;
    }
    if next.is_none() {
        next = wanted
            .into_iter()
            .find(|spec| {
                !(matches!(spec.use_for, PictureUse::Background(_)) && s.pictures.due_ns > 0
                    || s.pictures.loaded.iter().any(|item| {
                        item.spec.same(spec)
                            || item.image.is_none() && item.spec.use_for == spec.use_for
                    }))
            })
            .map(|spec| (spec, None))
    }
    let Some((spec, original)) = next else { return };
    let data = s.page.data.clone();
    let work = PictureWork {
        source: picture_path(&data, &spec.path),
        spec,
        data,
        original,
        pixels: Vec::new(),
    };
    match Worker::start(notify, move || read_picture(work)) {
        Ok(worker) => {
            job.running = Some(worker);
            s.pictures.busy = true
        }
        Err(_) => s.notice = t!("Could not open a picture.").into(),
    }
}
