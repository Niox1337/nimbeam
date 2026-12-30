use crate::*;
use nimbeam_core::{
    LANGUAGES, Language, ServiceCall, Translating, Wake, read_language, save_language, translate,
    translated,
};
use nimbeam_locale::Catalogue;
use std::{io::ErrorKind, mem::take, sync::OnceLock};

/// The language of the system. Tests are in English.
pub fn system_language() -> &'static str {
    static ID: OnceLock<&str> = OnceLock::new();
    ID.get_or_init(|| match cfg!(test) {
        true => "en",
        false => nimbeam_locale::system_language(&cpui::preferred_languages()),
    })
}

/// The language in use. Its file is read again when it changes.
#[derive(Default)]
pub struct LanguageWork {
    id: String,
    watch: Option<ConfigWatch>,
}

impl LanguageWork {
    pub fn poll(&mut self, s: &mut State, notify: &Notify) {
        let id = match s.settings.prefs.language.as_str() {
            "" => system_language(),
            id => id,
        };
        let other = self.id != *id;
        if other {
            self.id = id.into();
            let _ = std::fs::create_dir_all(format!("{}/locales", s.page.data));
            let file = nimbeam_core::language_file(&s.page.data, id);
            self.watch = watch_config(&file, notify)
        }
        if !other && !self.watch.as_ref().is_some_and(ConfigWatch::changed) {
            return;
        }
        if let Some(problem) = nimbeam_core::use_language(&s.page.data, id) {
            s.notice = problem
        }
        s.reading.files.generation += 1;
        notify()
    }
}

fn keep_language(s: &mut State, id: &str, language: &Language) -> std::io::Result<()> {
    save_language(&s.page.data, id, language)?;
    s.page.languages.retain(|(known, _)| known != id);
    s.page.languages.push((id.into(), language.name.clone()));
    s.page.languages.sort_by(|a, b| a.1.cmp(&b.1));
    Ok(())
}

/// Saves the texts of an agent, or begins the translation of a whole language.
pub fn change_language(
    s: &mut State,
    notify: &Notify,
    thread: u64,
    change: &serde_json::Value,
    call: ServiceCall,
) {
    if change.as_object().is_some_and(|topics| topics.len() > 1) {
        return call.reply("Nothing was changed: change languages on their own.", true);
    }
    let work = match translate(&s.page.data, &change[LANGUAGES]) {
        Ok(work) => work,
        Err(why) => return call.reply(&why, true),
    };
    if s.translations.iter().any(|(_, t, _)| t.id == work.id) {
        return call.reply("This language is being translated now.", true);
    }
    if let Err(e) = keep_language(s, &work.id, &work.language) {
        return call.reply(&format!("The language could not be saved: {e}."), true);
    }
    if !work.whole {
        return call.reply(&translated(&work), false);
    }
    if s.settings.prefs.language != work.id {
        s.settings.prefs.language.clone_from(&work.id);
        s.save_settings = true
    }
    let texts = work.language.missing(&Catalogue::new());
    let run = Translating::new(&work, thread, texts);
    s.translations.push((work, run, call));
    notify()
}

/// Lets agents translate. Returns the next deadline.
pub fn translate_languages(s: &mut State, now_ns: u64, wake: &Wake) -> Option<u64> {
    let mut all = take(&mut s.translations);
    all.retain(|(.., call)| !call.gone());
    for (mut work, mut run, call) in all {
        let ended = run.poll(&mut s.stage, &s.models.cached, now_ns, wake);
        // The file may have changed since the last part.
        let saved = if ended && !run.done.is_empty() {
            read_language(&s.page.data, &work.id).and_then(|language| {
                work.language = language;
                work.language.take(&run.done);
                keep_language(s, &work.id, &work.language)
            })
        } else {
            Ok(())
        };
        if ended && saved.is_ok() {
            run.done.clear()
        }
        match saved {
            Err(e) if run.over() || e.kind() == ErrorKind::NotFound => {
                call.reply(&format!("The language could not be saved: {e}."), true)
            }
            _ if run.over() => call.reply(&translated(&work), false),
            _ => s.translations.push((work, run, call)),
        }
    }
    s.translations
        .iter()
        .filter_map(|(_, run, _)| run.until())
        .min()
}
