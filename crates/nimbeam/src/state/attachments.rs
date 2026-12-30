use super::*;
impl Composer {
    pub fn add_files(&mut self, paths: impl IntoIterator<Item = String>) {
        for path in paths {
            if !self.files.contains(&path) {
                self.files.push(path)
            }
        }
        self.changed()
    }
}
pub fn store_image(dir: &str, png: &[u8], stamp: u64) -> io::Result<String> {
    let folder = format!("{dir}/../attachments");
    fs::create_dir_all(dir)?;
    fs::create_dir_all(&folder)?;
    let mut n = stamp;
    loop {
        let path = format!("{folder}/{n}.png");
        match atomic_file(&path, png, false) {
            Ok(()) => {
                return fs::canonicalize(path)?
                    .into_os_string()
                    .into_string()
                    .map_err(|_| io::ErrorKind::InvalidData.into());
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => n = n.checked_add(1).ok_or(e)?,
            Err(e) => return Err(e),
        }
    }
}
pub enum Attachment {
    Files(Vec<String>),
    Png(Vec<u8>),
    Text(String),
    FilesFailed,
    Cancel,
}
pub fn attach_files(s: &mut State, dir: &str, input: Attachment) {
    let choose = take(&mut s.composer.attach);
    s.composer.paste = false;
    match input {
        Attachment::Files(paths) if !paths.is_empty() => {
            let mut absolute = vec![];
            for path in paths {
                if std::path::Path::new(&path).is_absolute() {
                    absolute.push(path)
                } else if let Some(file) = fs::canonicalize(&path)
                    .ok()
                    .and_then(|p| p.into_os_string().into_string().ok())
                {
                    absolute.push(file)
                } else {
                    s.notice = t!("Could not attach {path}.", path)
                }
            }
            s.composer.add_files(absolute)
        }
        Attachment::FilesFailed => s.notice = t!("Could not read the files.").into(),
        Attachment::Png(png) if !choose => match store_image(dir, &png, s.now_ms) {
            Ok(path) => s.composer.add_files([path]),
            Err(_) => s.notice = t!("The pasted image could not be saved.").into(),
        },
        Attachment::Text(text) if !choose && !text.is_empty() => {
            s.composer.insert(&text);
            s.match_commands()
        }
        _ => {}
    }
}
