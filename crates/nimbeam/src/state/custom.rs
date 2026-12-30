use crate::*;
use nimbeam_core::{CustomAgent, split_command};
use nimbeam_locale::t;

pub enum CustomMsg {
    Add,
    Edit(u64),
    Name(String),
    Command(String),
    ChooseIcon,
    RemoveIcon,
    Save,
    Remove(u64),
}

/// The added agent in the popup. The number 0 stands for a new one.
#[derive(Default)]
pub struct CustomState {
    pub edit: Option<CustomAgent>,
}

impl CustomState {
    pub fn command_problem(agent: &CustomAgent) -> &'static str {
        if split_command(&agent.command).is_none() {
            t!("This command is not valid")
        } else {
            ""
        }
    }
}

pub fn update_custom(s: &mut State, msg: CustomMsg) {
    match msg {
        CustomMsg::Add => {
            s.custom.edit = Some(CustomAgent::default());
            s.focus(Focus::Menu("agent name"))
        }
        CustomMsg::Edit(id) => {
            let all = &s.settings.custom_agents;
            s.custom.edit = all.iter().find(|a| a.id == id).cloned();
            s.focus(Focus::Menu("agent name"))
        }
        CustomMsg::Name(text) => {
            if let Some(edit) = &mut s.custom.edit {
                edit.name = text
            }
        }
        CustomMsg::Command(text) => {
            if let Some(edit) = &mut s.custom.edit {
                edit.command = text
            }
        }
        CustomMsg::ChooseIcon => s.pictures.choose = true,
        CustomMsg::RemoveIcon => {
            if let Some(edit) = &mut s.custom.edit {
                edit.icon.clear()
            }
        }
        CustomMsg::Save => {
            let Some(mut edit) = s.custom.edit.take() else {
                return;
            };
            edit.name = edit.name.trim().into();
            edit.command = edit.command.trim().into();
            let problems = [
                (edit.name_problem(&s.settings.custom_agents), "agent name"),
                (CustomState::command_problem(&edit), "agent command"),
            ];
            if let Some((_, field)) = problems.into_iter().find(|(text, _)| !text.is_empty()) {
                s.custom.edit = Some(edit);
                return s.focus(Focus::Menu(field));
            }
            let all = &mut s.settings.custom_agents;
            if let Some(old) = all.iter_mut().find(|a| a.id == edit.id) {
                *old = edit
            } else {
                edit.id = s.settings.new_id(s.now_ms);
                s.settings.turn(edit.agent(), true);
                s.settings.custom_agents.push(edit)
            }
            changed(s)
        }
        CustomMsg::Remove(id) => {
            s.settings.remove_custom(id);
            changed(s)
        }
    }
}

fn changed(s: &mut State) {
    s.save_settings = true;
    s.find = true;
    s.offer()
}
