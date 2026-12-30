use super::*;
#[derive(Default)]
pub struct ModeMenu {
    pub open: bool,
}
pub enum ModeMsg {
    Open,
    Next,
    Choose(Mode),
}
pub fn offered_modes(s: &State, defaults: bool) -> Vec<Mode> {
    let mut modes = vec![Mode::ReadOnly, Mode::Ask];
    if defaults || s.stage.has_auto(s.setup.conductor) {
        modes.push(Mode::Auto)
    }
    if !defaults && s.stage.allow_bypass {
        modes.push(Mode::Bypass)
    }
    modes
}
pub fn current_mode(s: &State, defaults: bool) -> Mode {
    if defaults {
        return s.settings.prefs.mode.allowed(false);
    }
    s.stage.effective_mode(s.setup.mode, s.setup.conductor)
}
pub fn update_mode(s: &mut State, action: ModeMsg) {
    if s.in_settings {
        return;
    }
    let current = current_mode(s, false);
    let mode = match action {
        ModeMsg::Open => {
            s.permissions.open = true;
            s.focus(Focus::Mode(current));
            return;
        }
        ModeMsg::Next => match current {
            Mode::ReadOnly => Mode::Ask,
            Mode::Ask if s.stage.has_auto(s.setup.conductor) => Mode::Auto,
            _ => Mode::ReadOnly,
        },
        ModeMsg::Choose(pick) => {
            if !offered_modes(s, false).contains(&pick) {
                return;
            }
            pick
        }
    };
    s.permissions.open = false;
    s.setup.mode = mode;
    if let Some(i) = s.at() {
        let t = &mut s.stage.threads[i];
        s.stage.reported.remove(&t.id);
        t.mode = mode;
        s.stage.saves.push(t.id)
    } else if s.composer.has_prompt() {
        s.composer.drafts.dirty = true
    }
    s.focus(Focus::Composer)
}
pub fn allow_bypass(s: &mut State, on: bool) {
    s.settings.prefs.allow_bypass = on;
    s.stage.allow_bypass = on;
    let bypassed = |t: &nimbeam_core::Thread| t.mode == Mode::Bypass && s.stage.busy(t.id);
    if !on && s.stage.threads.iter().any(bypassed) {
        s.notice = t!("Running agents keep Bypass until they finish.").into()
    }
    if !on && s.setup.mode == Mode::Bypass {
        s.setup.mode = Mode::Ask;
        if s.current.is_none() {
            s.composer.drafts.dirty = true
        }
    }
    s.save_settings = true
}
pub fn plan_results(s: &mut State) {
    for (id, prompt, error) in take(&mut s.stage.plan_results) {
        if s.current == Some(id) {
            if error.is_empty() {
                if s.composer.field == prompt.text && s.composer.files == prompt.files {
                    s.composer.clear()
                }
            } else {
                s.notice = error;
                if !s.composer.has_prompt() {
                    s.composer.show(prompt.text);
                    s.composer.files = prompt.files
                }
            }
        } else if error.is_empty() {
            s.composer
                .drafts
                .saved
                .retain(|d| d.thread != Some(id) || d.prompt != prompt)
        } else if !s.composer.drafts.saved.iter().any(|d| d.thread == Some(id)) {
            s.composer.drafts.saved.push(SavedPrompt {
                thread: Some(id),
                prompt,
                ..Default::default()
            })
        }
        s.composer.drafts.dirty = true
    }
}
