use crate::*;
use cpui::{Font, FontKind, FontSet, FontSpec, FontStack, FontSystem};
use nimbeam_core::Appearance;
use nimbeam_locale::t;
use std::{fs, path::Path};

pub struct Design {
    pub themes: Vec<Swatch>,
    pub families: Vec<String>,
    pub first: usize,
    pub field: String,
    pub refresh: bool,
    pub busy: bool,
    pub bind: bool,
    pub previous: Appearance,
    pub points: u64,
    pub dark: bool,
    pub still: bool,
    pub revision: u64,
    pub faces: Faces,
}
impl Default for Design {
    fn default() -> Self {
        Self {
            themes: Vec::new(),
            families: Vec::new(),
            first: 0,
            field: String::new(),
            refresh: true,
            busy: false,
            bind: false,
            previous: Appearance::default(),
            points: 14,
            dark: false,
            still: false,
            revision: 0,
            faces: Faces::default(),
        }
    }
}
pub struct Faces {
    pub fonts: FontSet,
    pub text: FontKind,
    pub advance: f32,
}
impl Default for Faces {
    fn default() -> Self {
        Self {
            fonts: FontSet::default(),
            text: FontKind::Ui,
            advance: 8.,
        }
    }
}
#[derive(Default)]
pub struct Catalogue {
    pub themes: Vec<Swatch>,
    pub families: Option<Vec<String>>,
    pub fonts: Option<Appearance>,
    pub invalid: Vec<String>,
    faces: Option<Faces>,
}
pub fn installed_families() -> Vec<String> {
    unsafe extern "C" {
        fn nimbeam_font_families(out: *mut u8, cap: usize) -> u64;
    }
    let mut bytes = vec![0; 524288];
    // SAFETY: The font enumerator writes at most the capacity of this owned slice.
    let n = unsafe { nimbeam_font_families(bytes.as_mut_ptr(), bytes.len()) } as usize;
    bytes.truncate(n);
    let Ok(names) = String::from_utf8(bytes) else {
        return Vec::new();
    };
    let mut list: Vec<_> = names
        .lines()
        .filter(|n| {
            n.split('\t')
                .all(|name| !name.is_empty() && name.len() <= 256)
        })
        .map(str::to_owned)
        .collect();
    list.sort_unstable();
    list.dedup();
    #[cfg(windows)]
    let _ = add_aliases(&mut list);
    list
}
/// Adds the names of each family in other languages, separated by tabs.
#[cfg(windows)]
fn add_aliases(list: &mut [String]) -> ::windows::core::Result<()> {
    use ::windows::Win32::Graphics::{DirectWrite::*, Gdi::LOGFONTW};
    // SAFETY: Creates the shared factory, the returned interfaces count their references.
    let gdi = unsafe {
        DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED)?.GetGdiInterop()?
    };
    let names = |family: &str| -> ::windows::core::Result<Vec<String>> {
        let mut font = LOGFONTW::default();
        for (to, from) in font.lfFaceName[..31].iter_mut().zip(family.encode_utf16()) {
            *to = from
        }
        let (mut strings, mut exists) = (None, Default::default());
        // SAFETY: The structure is filled in and its name ends with zero, the outputs are locals.
        unsafe {
            gdi.CreateFontFromLOGFONT(&font)?.GetInformationalStrings(
                DWRITE_INFORMATIONAL_STRING_WIN32_FAMILY_NAMES,
                &mut strings,
                &mut exists,
            )?
        }
        let Some(strings) = strings else {
            return Ok(Vec::new());
        };
        // SAFETY: Each index is below the count and each buffer has room for the final zero.
        unsafe {
            (0..strings.GetCount())
                .map(|i| {
                    let mut text = vec![0; strings.GetStringLength(i)? as usize + 1];
                    strings.GetString(i, &mut text)?;
                    text.pop();
                    Ok(String::from_utf16_lossy(&text))
                })
                .collect()
        }
    };
    for line in list {
        let mut known = vec![line.clone()];
        for name in names(line).unwrap_or_default() {
            if !name.is_empty() && !name.contains(char::is_control) && !known.contains(&name) {
                known.push(name)
            }
        }
        *line = known.join("\t")
    }
    Ok(())
}
fn font_path(spec: &str) -> bool {
    spec.contains('/') || cfg!(windows) && spec.contains('\\')
}
fn bind_face(name: &str, missing: &mut Vec<String>) -> Option<FontSpec> {
    if name.is_empty() {
        return None;
    }
    let spec = if font_path(name) {
        FontSpec::Path(name.into())
    } else {
        FontSpec::Name(name.into())
    };
    if name.len() > 4096
        || name.contains('\0')
        || font_path(name)
            && bounded(Path::new(name), 67_108_864, false).is_none_or(|v| v.len() < 12)
        || spec.check().is_err()
    {
        let short = name[..name.floor_char_boundary(160)].to_owned();
        if !missing.contains(&short) {
            missing.push(short)
        }
        None
    } else {
        Some(spec)
    }
}
fn register_fonts(a: &Appearance, missing: &mut Vec<String>) -> Faces {
    let mut f = Faces::default();
    if let Some(spec) = bind_face(&a.interface_font, missing) {
        f.fonts.ui.insert(0, spec)
    }
    if let Some(spec) = bind_face(&a.text_font, missing) {
        f.text = f.fonts.add(FontStack::proportional(vec![spec]))
    }
    if let Some(spec) = bind_face(&a.code_font, missing) {
        f.fonts.mono.insert(0, spec);
        if let Ok(fonts) = FontSystem::new(&f.fonts) {
            f.advance = fonts.measure(Font::mono(12.), "M").clamp(4., 24.)
        }
    }
    f
}
pub fn collect_design(dir: &str, list: bool, fonts: Option<Appearance>) -> Catalogue {
    let mut result = Catalogue {
        fonts,
        ..Catalogue::default()
    };
    if let Some(a) = &result.fonts {
        result.faces = Some(register_fonts(a, &mut result.invalid))
    }
    if list {
        result.families = Some(installed_families())
    }
    if let Ok(files) = fs::read_dir(dir) {
        for item in files.flatten() {
            if !item.file_type().is_ok_and(|t| t.is_file()) {
                continue;
            }
            let Ok(filename) = item.file_name().into_string() else {
                continue;
            };
            let Some(name) = filename.strip_suffix(".json") else {
                continue;
            };
            if name.is_empty() || THEMES.iter().any(|t| t.name == name) {
                continue;
            }
            if let Some(bytes) = bounded(&item.path(), 65536, true)
                && let Ok(text) = std::str::from_utf8(&bytes)
                && let Some(t) = theme_file(name, text)
            {
                result.themes.push(t)
            }
        }
    }
    result.themes.sort_by(|a, b| a.name.cmp(&b.name));
    result
}
fn same_fonts(a: &Appearance, b: &Appearance) -> bool {
    a.interface_font == b.interface_font && a.text_font == b.text_font && a.code_font == b.code_font
}
pub fn chosen_fonts(s: &State) -> Appearance {
    let mut a = s.settings.appearance.clone();
    for spec in [&mut a.interface_font, &mut a.text_font, &mut a.code_font] {
        if font_path(spec) {
            *spec = picture_path(&s.page.data, spec)
        }
    }
    a
}
/// The themes and colors of an appearance that do not exist.
pub fn unknown_names(s: &State, a: &Appearance) -> Vec<String> {
    let mut out = Vec::new();
    for name in [&a.light_theme, &a.dark_theme] {
        if !THEMES
            .iter()
            .chain(&s.design.themes)
            .any(|t| t.name == *name)
            && !out.contains(name)
        {
            out.push(name.clone())
        }
    }
    for map in [&a.colors.light, &a.colors.dark] {
        for (name, value) in map {
            if (!COLOR_NAMES.contains(&name.as_str()) || hex_color(value).is_none())
                && !out.contains(name)
            {
                out.push(name.clone())
            }
        }
    }
    out
}
fn update_design(s: &mut State) {
    s.design.previous.clone_from(&s.settings.appearance);
    s.design.points = s.points();
    s.design.dark = s.is_dark();
    s.design.still = s.reduced();
    s.design.revision = s.design.revision.wrapping_add(1)
}
pub fn apply_design(
    s: &mut State,
    running: &mut Option<Worker<Catalogue>>,
    notify: &Notify,
) -> bool {
    let changed = s.design.previous != s.settings.appearance
        || s.design.points != s.points()
        || s.design.dark != s.is_dark()
        || s.design.still != s.reduced();
    if !same_fonts(&s.design.previous, &s.settings.appearance) {
        s.design.bind = true
    }
    if let Some(worker) = running {
        match worker.result() {
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                if changed {
                    s.design.refresh = true;
                    update_design(s)
                }
                return changed;
            }
            Err(_) => s.notice = t!("Could not load appearance.").into(),
            Ok(result) => {
                s.design.themes = result.themes;
                if let Some(list) = result.families {
                    s.design.families = list
                }
                if let (Some(a), Some(faces)) = (result.fonts, result.faces)
                    && same_fonts(&a, &chosen_fonts(s))
                {
                    s.design.faces = faces;
                    if !result.invalid.is_empty() {
                        s.notice = t!(
                            "Font unavailable: {fonts}",
                            fonts = result.invalid.join(", ")
                        )
                    }
                }
                let unknown = unknown_names(s, &s.settings.appearance);
                if !unknown.is_empty() && s.notice.is_empty() {
                    s.notice = format!(
                        "config.json: {}",
                        t!("unknown {names}", names = unknown.join(", "))
                    )
                }
            }
        }
        *running = None;
        s.design.busy = false
    } else if !changed && !s.design.refresh && !s.design.bind {
        return false;
    }
    if !s.save_settings && s.design.previous != s.settings.appearance {
        s.design.refresh = true
    }
    update_design(s);
    if s.design.refresh || s.design.bind {
        let dir = format!("{}/themes", s.page.data);
        let list = s.design.refresh && s.in_settings && s.page.section == Section::Appearance;
        let fonts = s.design.bind.then(|| chosen_fonts(s));
        s.design.refresh = false;
        s.design.bind = false;
        match Worker::start(notify, move || collect_design(&dir, list, fonts)) {
            Ok(worker) => {
                s.design.busy = true;
                *running = Some(worker)
            }
            Err(_) => s.notice = t!("Could not load appearance.").into(),
        }
    }
    true
}
pub fn accent_hex(s: &State) -> String {
    let value = s.palette(s.is_dark()).rgba[9];
    if value & 255 == 255 {
        format!("#{:06x}", value >> 8)
    } else {
        format!("#{value:08x}")
    }
}
pub fn set_appearance(s: &mut State, setting: Setting, value: String) {
    let dark = s.is_dark();
    let a = &mut s.settings.appearance;
    match setting {
        Setting::LightTheme => a.light_theme = value,
        Setting::DarkTheme => a.dark_theme = value,
        Setting::InterfaceFont => a.interface_font = value,
        Setting::TextFont => a.text_font = value,
        Setting::CodeFont => a.code_font = value,
        Setting::Accent => {
            let colours = if dark {
                &mut a.colors.dark
            } else {
                &mut a.colors.light
            };
            if value.is_empty() {
                colours.remove("accent");
            } else if hex_color(&value).is_some() {
                colours.insert("accent".into(), value);
            }
        }
        _ => {}
    }
}
unsafe extern "C" {
    fn nimbeam_dark() -> u32;
    fn nimbeam_still() -> u32;
    #[cfg(unix)]
    fn nimbeam_appearance_fd() -> i32;
}
pub fn system_appearance(s: &mut State) {
    // SAFETY: The desktop thread reads the system preferences without passing pointers.
    (s.dark, s.still) = unsafe { (nimbeam_dark() != 0, nimbeam_still() != 0) }
}
#[cfg(unix)]
pub struct AppearanceWatch {
    stop: std::os::unix::net::UnixStream,
    pending: std::sync::Arc<std::sync::atomic::AtomicBool>,
}
#[cfg(unix)]
impl AppearanceWatch {
    pub fn refresh(&self, s: &mut State) -> bool {
        if !self
            .pending
            .swap(false, std::sync::atomic::Ordering::AcqRel)
        {
            return false;
        }
        system_appearance(s);
        let _ = std::io::Write::write_all(&mut &self.stop, &[1]);
        true
    }
}
#[cfg(unix)]
pub fn watch_appearance(notify: Notify) -> Option<AppearanceWatch> {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    let pending = Arc::new(AtomicBool::new(false));
    let wake = pending.clone();
    use std::os::{fd::AsRawFd, unix::net::UnixStream};
    // SAFETY: The desktop owns the notification descriptor for the process lifetime.
    let fd = unsafe { nimbeam_appearance_fd() };
    if fd < 0 {
        return None;
    }
    let (stop, read) = UnixStream::pair().ok()?;
    std::thread::Builder::new()
        .spawn(move || {
            let mut fds = [fd, read.as_raw_fd()].map(|fd| libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            });
            loop {
                // SAFETY: Both descriptors are valid and the array stays live throughout the wait.
                let n = unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) };
                if n < 0
                    && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted
                {
                    continue;
                }
                if n <= 0 || fds[1].revents != 0 {
                    break;
                }
                wake.store(true, Ordering::Release);
                notify();
                let mut ack = [0; 1];
                if !matches!(std::io::Read::read(&mut &read, &mut ack), Ok(1)) {
                    break;
                }
            }
        })
        .ok()?;
    Some(AppearanceWatch { stop, pending })
}
