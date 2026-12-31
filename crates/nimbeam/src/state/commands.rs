use super::*;
impl State {
    pub fn match_commands(&mut self) {
        let c = &mut self.composer;
        c.mentions.commands.clear();
        c.mentions.templates.clear();
        if c.mentions.start.is_some() || !c.selection.is_empty() || !c.field.starts_with('/') {
            return;
        }
        let Some(raw) = c.field.get(1..c.selection.end) else {
            return;
        };
        let query = folded_text(raw);
        if query.chars().any(char::is_whitespace) {
            return;
        }
        if let Some(list) = self
            .stage
            .commands
            .lists
            .iter()
            .find(|l| l.matches(self.setup.conductor, &self.setup.folder))
        {
            for item in &list.items {
                if !query.is_empty() && match_at(&item.name, &query).is_none() {
                    continue;
                }
                if item.name == raw {
                    c.mentions.selected = c.mentions.commands.len()
                }
                c.mentions.commands.push(item.clone())
            }
        }
        if self.current.is_some() && (query.is_empty() || match_at(BTW, &query).is_some()) {
            c.mentions.commands.retain(|item| item.name != BTW);
            c.mentions.commands.push(Slash {
                name: BTW.into(),
                description: t!("Ask on the side").into(),
                ..Default::default()
            })
        }
        let commands = c.mentions.commands.len();
        let named = c.mentions.commands.iter().any(|item| item.name == raw);
        for t in &self.settings.templates {
            if !query.is_empty() && match_at(&t.name, &query).is_none() {
                continue;
            }
            if t.name == raw && !named {
                c.mentions.selected = commands + c.mentions.templates.len()
            }
            c.mentions.templates.push(t.clone())
        }
    }
    pub fn mentioning(&self) -> bool {
        self.composer.mentions.slash()
            || self.composer.mentions.start.is_some() && !self.setup.folder.is_empty()
    }
}
pub fn keep_commands(s: &mut State, dir: &str) {
    let updates = take(&mut s.stage.command_lists);
    let refresh = s.composer.mentions.slash()
        && updates
            .iter()
            .any(|l| l.matches(s.setup.conductor, &s.setup.folder));
    if !s.stage.commands.keep(dir, updates) {
        s.notice = t!("Commands could not be saved.").into()
    }
    if refresh {
        s.composer.dismiss();
        s.match_commands()
    }
}
