use crate::*;
use nimbeam_core::{Config, ConfigAction, Settings};
use std::sync::mpsc::{self, Receiver, Sender};

#[derive(Default)]
pub struct ConfigPage {
    pub check: bool,
    pub busy: bool,
    pub restore: bool,
    pub open: bool,
    pub problem: String,
}

struct ConfigWork {
    file: Config,
    base: Settings,
    local: Settings,
    action: ConfigAction,
}
pub struct ConfigJob {
    idle: Option<ConfigWork>,
    requests: Option<Sender<ConfigWork>>,
    replies: Receiver<ConfigWork>,
    pub watch: Option<ConfigWatch>,
}
impl ConfigJob {
    pub fn new(file: Config, notify: Notify) -> Self {
        let watch = watch_config(&file.path, &notify);
        let work = ConfigWork {
            base: file.settings.clone(),
            local: file.settings.clone(),
            file,
            action: ConfigAction::Read,
        };
        let (tx, rx) = mpsc::channel();
        let (done, replies) = mpsc::channel();
        let requests = std::thread::Builder::new()
            .spawn(move || {
                for task in rx {
                    if done.send(config_worker(task)).is_err() {
                        break;
                    }
                    notify()
                }
            })
            .ok()
            .map(|_| tx);
        Self {
            idle: Some(work),
            requests,
            replies,
            watch,
        }
    }
}
fn config_worker(mut work: ConfigWork) -> ConfigWork {
    work.file.sync(&work.base, &work.local, work.action);
    work
}
pub fn apply_config(s: &mut State, file: &Config) {
    if !file.changed {
        return;
    }
    s.page.config.problem = if file.blocked {
        file.notice.clone()
    } else {
        String::new()
    };
    if !file.notice.is_empty() || s.notice.starts_with("config.json:") {
        s.notice.clone_from(&file.notice)
    }
    if file.blocked || file.failed || s.save_settings {
        return;
    }
    adopt(s, &file.settings)
}
/// Puts settings that were changed outside of the settings page into use.
pub fn adopt(s: &mut State, settings: &Settings) {
    let folder = s.settings.prefs.folder != settings.prefs.folder;
    let mode = s.settings.prefs.mode != settings.prefs.mode;
    let choice = s.stage.default_choice(s.setup.conductor);
    s.find |= s.settings.custom_agents != settings.custom_agents;
    s.settings.clone_from(settings);
    s.design.refresh = true;
    s.offer();
    if s.current.is_none() {
        let next = s.stage.default_choice(s.setup.conductor);
        if choice.agent == next.agent
            && (choice.model != next.model || choice.effort != next.effort)
        {
            default_model(s)
        }
        if folder {
            let folder = s.new_folder();
            s.choose_draft(&folder)
        }
        if mode {
            s.setup.mode = s.settings.prefs.mode.allowed(false)
        }
    }
    s.setup.mode = s.setup.mode.allowed(s.stage.allow_bypass)
}
pub fn poll_config(s: &mut State, job: &mut ConfigJob, closing: bool) {
    if job.idle.is_none() {
        let result = if closing {
            job.replies.recv().ok()
        } else {
            match job.replies.try_recv() {
                Ok(work) => Some(work),
                Err(mpsc::TryRecvError::Empty) => return,
                Err(_) => None,
            }
        };
        s.page.config.busy = false;
        let Some(mut done) = result else {
            s.notice = "config.json: could not start the settings worker.".into();
            return;
        };
        apply_config(s, &done.file);
        if !done.file.blocked && !done.file.failed {
            done.base.clone_from(if s.save_settings {
                &done.local
            } else {
                &done.file.settings
            })
        }
        if !done.file.blocked || done.file.failed {
            done.action = ConfigAction::Read
        }
        job.idle = Some(done)
    }
    let event = std::mem::take(&mut s.page.config.check)
        | job.watch.as_ref().is_some_and(ConfigWatch::changed);
    if !event && !s.save_settings && !s.page.config.restore {
        return;
    }
    let Some(mut work) = job.idle.take() else {
        return;
    };
    if s.save_settings {
        work.action = ConfigAction::Save
    }
    if s.page.config.restore {
        work.action = ConfigAction::Restore
    }
    work.local.clone_from(&s.settings);
    if closing {
        s.save_settings = false;
        s.page.config.restore = false;
        let done = config_worker(work);
        apply_config(s, &done.file);
        job.idle = Some(done);
        return;
    }
    if let Some(tx) = &job.requests {
        match tx.send(work) {
            Ok(()) => {
                s.save_settings = false;
                s.page.config.restore = false;
                s.page.config.busy = true;
                return;
            }
            Err(e) => job.idle = Some(e.0),
        }
    } else {
        job.idle = Some(work)
    }
    s.notice = "config.json: could not start the settings worker.".into()
}
