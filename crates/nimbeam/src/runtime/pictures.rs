use crate::*;
use cpui::{Bitmap, FileDialog, FileDialogOutcome, Ui};
use nimbeam_core::{ENSEMBLE, Pictures};
use std::{
    fs,
    io::Write,
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
#[derive(Clone, PartialEq)]
pub struct PictureSpec {
    pub use_for: PictureUse,
    pub path: String,
    pub w: u64,
    pub h: u64,
    pub fit: u32,
    pub scale: f32,
    pub blur: u32,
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
fn picture_extensions() -> &'static [&'static str] {
    if cfg!(target_os = "macos") {
        &["png", "jpg", "jpeg", "webp", "heic"]
    } else {
        &["png", "jpg", "jpeg", "webp"]
    }
}
fn copy_picture(data: &str, path: &str, bytes: &[u8]) -> Option<String> {
    if data.is_empty() {
        return None;
    }
    let ext = Path::new(path).extension()?.to_str()?.to_ascii_lowercase();
    if !picture_extensions().contains(&ext.as_str()) {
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
    if file.write_all(bytes).and_then(|_| file.sync_all()).is_err() {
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
    };
    render(bytes, &spec).is_some()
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
        let Some(relative) = copy_picture(&work.data, &work.source, &bytes) else {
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
                out.push(PictureSpec {
                    use_for: PictureUse::Agent(agent),
                    path: path.clone(),
                    w: 48,
                    h: 48,
                    fit: 0,
                    scale: 1.,
                    blur: 0,
                })
            }
        }
    }
    out
}
pub fn finish_picture(s: &mut State, work: PictureWork, scale: f32) {
    let use_for = work.spec.use_for;
    if let (Some(old), PictureUse::Background(dark)) = (work.original, use_for) {
        if work.pixels.is_empty() {
            s.notice = "Could not import the picture.".into();
            return;
        }
        let p = &mut s.settings.pictures;
        let path = if dark {
            &mut p.background_dark
        } else {
            &mut p.background
        };
        if old != *path {
            return;
        }
        path.clone_from(&work.spec.path);
        s.save_settings = true
    }
    if !wanted_pictures(s, scale).contains(&work.spec) {
        return;
    }
    let image = Bitmap::from_rgba(work.spec.w as u32, work.spec.h as u32, work.pixels);
    s.pictures
        .loaded
        .retain(|item| item.spec.use_for != use_for);
    if image.is_none() {
        s.notice = "Could not open a picture.".into()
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
    let size = ((w - s.picture_side()).max(1.), h.max(1.));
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
            Err(_) => s.notice = "Could not open a picture.".into(),
        }
        job.running = None;
        s.pictures.busy = false
    }
    if std::mem::take(&mut s.pictures.choose)
        && let Some(dark) = s.pictures.edit
    {
        job.picking = Some(background_spec(&s.settings.pictures, dark, size, scale));
        ui.show_file_dialog(
            "pictures",
            FileDialog::open_file()
                .title("Choose")
                .filter("Pictures", picture_extensions()),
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
                s.notice = "Could not open the picture picker.".into()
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
        Err(_) => s.notice = "Could not open a picture.".into(),
    }
}
