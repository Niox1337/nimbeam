use super::*;
use nimbeam_core::{RoadmapRow, is_remote};
use nimbeam_link::{Chat, ProjectChange, ProjectInfo, RoadmapItem};

pub(in crate::runtime) fn list(s: &State) -> Vec<ProjectInfo> {
    s.project_chats()
        .into_iter()
        .map(|(folder, chats)| {
            let project = s.settings.project(&folder);
            ProjectInfo {
                name: project_name(&s.settings, &folder).into(),
                remote: is_remote(&folder),
                description: project.map(|p| p.description.clone()).unwrap_or_default(),
                roadmap: project
                    .into_iter()
                    .flat_map(|p| &p.roadmap)
                    .map(|r| RoadmapItem {
                        text: r.text.clone(),
                        done: r.done,
                    })
                    .collect(),
                chats: chats
                    .into_iter()
                    .map(|i| {
                        let t = &s.stage.threads[i];
                        Chat {
                            thread: t.id,
                            title: t.title.clone(),
                        }
                    })
                    .collect(),
                folder,
            }
        })
        .collect()
}

pub(super) fn visible(s: &State, folder: &str) -> bool {
    !folder.is_empty()
        && folder.len() <= MESSAGE
        && !s.settings.project_hidden(folder)
        && (s.settings.project(folder).is_some()
            || s.stage.threads.iter().any(|t| t.home() == folder))
}

pub(super) fn edit(s: &mut State, folder: &str, change: ProjectChange) -> Result<(), Outcome> {
    use ProjectChange::*;
    if !visible(s, folder) {
        return Err(Outcome::Changed);
    }
    let project = s.settings.project(folder);
    let rows = project.map_or(&[][..], |p| p.roadmap.as_slice());
    let page = &s.project.page;
    let check = |text: &str| {
        if text.trim().is_empty() || text.len() > MESSAGE {
            return Err(refused(COMPUTER));
        }
        if rows.iter().any(|r| r.text == text.trim()) {
            return Err(Outcome::Changed);
        }
        Ok(())
    };
    match &change {
        Description { before, text } => {
            if before.len() > MESSAGE || text.len() > MESSAGE {
                return Err(refused(COMPUTER));
            }
            if project.map_or("", |p| &p.description) != before
                || page.editing(folder, None).is_some()
            {
                return Err(Outcome::Changed);
            }
            crate::project_mut(&mut s.settings, folder)
                .description
                .clone_from(text)
        }
        Add(text) => {
            check(text)?;
            if rows.len() >= 512 {
                return Err(refused(COMPUTER));
            }
            crate::project_mut(&mut s.settings, folder)
                .roadmap
                .push(RoadmapRow {
                    text: text.trim().into(),
                    done: false,
                })
        }
        Tick(row) | Remove(row) | Rename { row, .. } => {
            if row.text.len() > MESSAGE || page.editing(folder, Some(&row.text)).is_some() {
                return Err(Outcome::Changed);
            }
            let mut matches = rows.iter().enumerate().filter(|(_, r)| r.text == row.text);
            let (i, old) = matches.next().ok_or(Outcome::Changed)?;
            if matches.next().is_some() || old.done != row.done {
                return Err(Outcome::Changed);
            }
            if let Rename { text, .. } = &change {
                check(text)?;
            }
            let rows = &mut crate::project_mut(&mut s.settings, folder).roadmap;
            match change {
                Tick(_) => rows[i].done = !rows[i].done,
                Rename { text, .. } => rows[i].text = text.trim().into(),
                Remove(_) => {
                    rows.remove(i);
                }
                _ => unreachable!(),
            }
        }
        Select => unreachable!(),
    }
    s.save_settings = true;
    Ok(())
}
