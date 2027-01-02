use crate::*;
use cpui::{Bitmap, Ui};
use nimbeam_core::{Media, is_remote, media, media_file, media_path, read_media};
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    path::Path,
};
use winc_preview::{image, svg};

/// The most a picture takes of a conversation, in points.
const HEIGHT: f32 = 360.;
/// The bytes of decoded pictures that stay while they are out of sight.
const KEPT: usize = 12 << 20;
/// The room for a picture whose size is not known yet.
const UNKNOWN: (f32, f32) = (160., 120.);

/// The thread, the text and the row of a picture.
pub type Spot = (u64, u64, usize);

#[derive(Default)]
struct Item {
    /// The size in points at which the picture is shown in full.
    size: Option<(f32, f32)>,
    bitmap: Option<Bitmap>,
    /// The width in pixels the bitmap was made for, and its bytes.
    made: u32,
    bytes: usize,
    missing: bool,
    seen: u64,
}

/// The pictures of a conversation that are decoded.
#[derive(Default)]
pub struct Shelf {
    thread: u64,
    folder: String,
    items: HashMap<Spot, Item>,
    /// The place, the folder, the link and the width in pixels of the next one to decode.
    wanted: Option<(Spot, String, String, u32)>,
    pass: u64,
    generation: u64,
}

pub enum Sight {
    Picture(Bitmap, (f32, f32)),
    /// The room to keep for a picture that is on its way.
    Loading((f32, f32)),
    Missing,
}

pub struct Decoded {
    spot: Spot,
    picture: Option<Item>,
}

fn fitted((w, h): (f32, f32), width: f32) -> (f32, f32) {
    let k = (width / w.max(1.)).min(HEIGHT / h.max(1.)).min(1.);
    ((w * k).round().max(1.), (h * k).round().max(1.))
}

impl Shelf {
    pub fn enter(&mut self, thread: u64, folder: &str, generation: u64) {
        self.thread = thread;
        if self.folder != folder {
            self.folder = folder.into()
        }
        self.pass += 1;
        self.wanted = None;
        if self.generation != generation {
            self.generation = generation;
            self.items.retain(|_, item| !item.missing)
        }
    }

    pub fn look(&mut self, id: u64, row: usize, link: &str, width: f32, scale: f32) -> Sight {
        let folder = self.folder.clone();
        self.find((self.thread, id, row), folder, link, width, scale)
    }

    /// The picture of an option of a question of the open thread.
    pub fn option(
        &mut self,
        question: (&str, usize),
        row: usize,
        link: &str,
        width: f32,
        scale: f32,
    ) -> Sight {
        let mut id = DefaultHasher::new();
        question.hash(&mut id);
        self.look(id.finish(), row, link, width, scale)
    }

    /// A file of this computer, whatever thread is open.
    pub fn local(&mut self, path: &str, width: f32, scale: f32) -> Sight {
        let mut id = DefaultHasher::new();
        path.hash(&mut id);
        self.find((0, id.finish(), 0), String::new(), path, width, scale)
    }

    /// The size of a picture that is not missing.
    pub fn size(&self, id: u64, row: usize, width: f32) -> Option<(f32, f32)> {
        match self.items.get(&(self.thread, id, row)) {
            Some(item) if item.missing => None,
            item => {
                let size = item.and_then(|item| item.size);
                Some(size.map_or(UNKNOWN, |size| fitted(size, width)))
            }
        }
    }

    fn find(&mut self, spot: Spot, folder: String, link: &str, width: f32, scale: f32) -> Sight {
        let item = self.items.entry(spot).or_default();
        item.seen = self.pass;
        if item.missing {
            return Sight::Missing;
        }
        let room = item.size.map_or(UNKNOWN, |size| fitted(size, width));
        let pixels = (room.0 * scale).ceil() as u32;
        let sharp = item.bitmap.is_some() && item.made + 2 >= pixels;
        if self.wanted.is_none() && !sharp {
            self.wanted = Some((spot, folder, link.into(), (width * scale).ceil() as u32))
        }
        match &item.bitmap {
            Some(bitmap) => Sight::Picture(bitmap.clone(), room),
            None => Sight::Loading(room),
        }
    }

    fn keep(&mut self, news: Decoded) {
        let item = self.items.entry(news.spot).or_default();
        match news.picture {
            Some(new) => {
                let seen = item.seen;
                *item = Item { seen, ..new }
            }
            None => {
                item.missing = item.bitmap.is_none();
                item.made = u32::MAX - 2
            }
        }
        let mut total: usize = self.items.values().map(|i| i.bytes).sum();
        let mut old: Vec<_> = self.items.values_mut().collect();
        old.retain(|i| i.bitmap.is_some() && i.seen < self.pass);
        old.sort_by_key(|i| i.seen);
        for item in old {
            if total <= KEPT {
                break;
            }
            total -= std::mem::take(&mut item.bytes);
            item.bitmap = None
        }
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
fn frame(_: &str) -> Option<Item> {
    None
}
#[cfg(any(target_os = "macos", windows))]
fn frame(path: &str) -> Option<Item> {
    unsafe extern "C" {
        fn nimbeam_frame(
            path: *const std::ffi::c_char,
            w: *mut i32,
            h: *mut i32,
            out: *mut u8,
        ) -> i32;
    }
    let path = std::ffi::CString::new(path).ok()?;
    let (mut w, mut h) = (1280, 720);
    let mut pixels = vec![0; w as usize * h as usize * 4];
    // SAFETY: The path ends with a zero byte and the buffer holds the largest frame allowed.
    if unsafe { nimbeam_frame(path.as_ptr(), &mut w, &mut h, pixels.as_mut_ptr()) } == 0 {
        return None;
    }
    let bytes = w as usize * h as usize * 4;
    pixels.truncate(bytes);
    pixels.shrink_to_fit();
    Some(Item {
        size: Some((w as f32, h as f32)),
        bitmap: Some(Bitmap::from_rgba(w as u32, h as u32, pixels)?),
        made: u32::MAX - 2,
        bytes,
        ..Item::default()
    })
}

fn decode(folder: &str, link: &str, width: u32, scale: f32) -> Option<Item> {
    if media(link) == Some(Media::Video) {
        return frame(&media_path(folder, link).filter(|path| !is_remote(path))?);
    }
    let data = image::decode_data_url(link);
    let path = data.is_none().then(|| media_path(folder, link)).flatten();
    let (vector, bytes) = match data {
        Some(data) => data,
        None => {
            let path = path.as_deref()?;
            (image::is_svg(Path::new(path)), read_media(path)?)
        }
    };
    let picture = if vector {
        svg::load(std::str::from_utf8(&bytes).ok()?, None, None).ok()?
    } else {
        image::load_bytes(&bytes).ok()?
    };
    if !picture.missing().is_empty() {
        return None;
    }
    let density = picture.density.max(1) as f32;
    let size = (
        picture.width as f32 / density,
        picture.height as f32 / density,
    );
    let (w, h) = fitted(size, width as f32 / scale);
    let own = |shown: f32, all: u32| {
        let pixels = (shown * scale).round().max(1.) as u32;
        if vector { pixels } else { pixels.min(all) }
    };
    let pixels = picture.render(own(w, picture.width), own(h, picture.height));
    let bytes = pixels.rgba.len();
    let bitmap = Bitmap::from_rgba(pixels.width, pixels.height, pixels.rgba)?;
    Some(Item {
        size: Some(size),
        bitmap: Some(bitmap),
        made: (w * scale).ceil() as u32,
        bytes,
        ..Item::default()
    })
}

fn exported(folder: &str, link: &str) -> Option<Export> {
    let file = if link.starts_with("data:") {
        media_file(folder, link)
    } else {
        media_path(folder, link)
    }?;
    Some(Export {
        name: folder_name(&file).into(),
        bytes: read_media(&file)?,
    })
}

/// Reads the media to save, one after the other.
pub fn save_media(s: &mut State, job: &mut Option<Worker<Option<Export>>>, notify: &Notify) {
    if s.export.is_some() {
        return;
    }
    if let Some(worker) = job {
        match worker.result() {
            Ok(Some(file)) => s.export = Some(file),
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            _ => s.update(Msg::Activity(ActivityMsg::MediaError)),
        }
        *job = None
    }
    if let Some((folder, link)) = s.save_media.take() {
        match Worker::start(notify, move || exported(&folder, &link)) {
            Ok(worker) => *job = Some(worker),
            Err(_) => s.update(Msg::Activity(ActivityMsg::MediaError)),
        }
    }
}

/// Decodes the pictures in sight one after the other.
pub fn media_work(
    shelf: &mut Shelf,
    job: &mut Option<Worker<Decoded>>,
    ui: &mut Ui<'_>,
    notify: &Notify,
) {
    if let Some(worker) = job {
        match worker.result() {
            Ok(news) => {
                shelf.keep(news);
                ui.request_repaint()
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(_) => {}
        }
        *job = None
    }
    let Some((spot, folder, link, width)) = shelf.wanted.take() else {
        return;
    };
    let scale = ui.scale_factor();
    let task = move || Decoded {
        spot,
        picture: decode(&folder, &link, width, scale),
    };
    *job = Worker::start(notify, task).ok()
}
