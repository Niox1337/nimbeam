use super::*;
use nimbeam_core::{Member, Mode, ModelItem, Theme, prompts_to};
use nimbeam_link::{Agent, Colors, Mode as Permission, Model, Named, Project, Setup};
use nimbeam_style::palettes::palette;

fn permission(mode: Mode) -> Permission {
    match mode {
        Mode::ReadOnly => Permission::ReadOnly,
        Mode::Ask => Permission::Ask,
        Mode::Auto => Permission::Auto,
        Mode::Bypass => Permission::Bypass,
    }
}

fn named(item: &ModelItem) -> Named {
    Named {
        id: item.id.clone(),
        name: crate::view::menus::effort_label(&item.name).into(),
    }
}

fn agent(s: &State, m: Member) -> Agent {
    let mut list = crate::models_of(s, m.agent);
    list.names.sort_by_key(|item| {
        !s.settings
            .favourites
            .iter()
            .any(|c| c.agent == m.agent && c.model == item.id)
    });
    let modes = vec![Permission::ReadOnly, Permission::Ask, Permission::Auto];
    Agent {
        id: m.key().to_string(),
        name: s.settings.label(m).into(),
        logo: logo(m.agent),
        modes,
        auto_edit: m.agent.auto_edit(),
        efforts: list.efforts.iter().map(named).collect(),
        models: list
            .names
            .iter()
            .map(|item| Model {
                id: item.id.clone(),
                name: crate::view::menus::model_label(m.agent, &item.name).into(),
                efforts: list.levels(&item.id).iter().map(named).collect(),
            })
            .collect(),
    }
}

pub(in crate::runtime) fn folders(s: &State) -> impl Iterator<Item = &str> {
    let mut known = HashSet::new();
    let chosen = s.phones.folders.iter();
    chosen
        .filter(|_| s.settings.prefs.phones_choose)
        .map(|(_, folder)| folder)
        .chain(s.settings.projects.iter().map(|p| &p.folder))
        .map(String::as_str)
        .chain([&*s.settings.prefs.folder, &*s.page.last_folder])
        .chain(s.stage.threads.iter().map(Thread::home))
        .filter(move |f| !f.is_empty() && known.insert(*f))
        .take(RECENT)
}

/// The agents that could run if the user wanted them.
pub(super) fn spare(s: &State) -> impl Iterator<Item = nimbeam_core::Agent> {
    let all = s.settings.ensemble().into_iter();
    all.filter(|&a| {
        let mut members = s.settings.members(a).into_iter();
        s.usable(a)
            && !s.settings.uses(a)
            && members.any(|m| s.stage.signed.get(&m.key()) != Some(&false))
    })
}

pub(super) fn spare_id(agent: nimbeam_core::Agent) -> String {
    Member { agent, account: 0 }.key().to_string()
}

pub(in crate::runtime) fn workflows(s: &State) -> impl Iterator<Item = &str> {
    s.settings
        .workflows
        .iter()
        .filter(|w| w.problem().is_none())
        .map(|w| w.name.as_str())
        .filter(|name| !name.is_empty())
}

fn member(s: &State, id: &str) -> Option<Member> {
    s.stage
        .available
        .iter()
        .copied()
        .find(|&m| m.key().to_string() == id && s.stage.can_run(m, ""))
}

pub(super) fn setup(s: &State, t: &Thread) -> Setup {
    Setup {
        folder: t.home().into(),
        agent: t.lead().key().to_string(),
        model: t.model.clone(),
        effort: t.effort.clone(),
        mode: permission(t.mode.allowed(s.stage.allow_bypass)),
        orchestra: t.orchestra,
        workflow: s.phones.workflows.get(&t.id).cloned().unwrap_or_default(),
    }
}

fn defaults(s: &State, folder: &str, usual: Option<Member>, agents: &[Agent]) -> Setup {
    let project = s.settings.project(folder);
    let mode = project
        .and_then(|p| p.mode)
        .unwrap_or(s.settings.prefs.mode)
        .allowed(false);
    let mut setup = Setup {
        folder: folder.into(),
        mode: permission(mode),
        ..Setup::default()
    };
    let own = project.and_then(nimbeam_core::Project::member);
    if own.is_some_and(|m| !s.stage.can_run(m, folder)) {
        return setup;
    }
    let Some(m) = own.or(project
        .and_then(|p| p.agent)
        .and_then(|a| {
            usual.filter(|m| m.agent == a).or_else(|| {
                s.stage
                    .available
                    .iter()
                    .copied()
                    .find(|&m| m.agent == a && s.stage.can_run(m, folder))
            })
        })
        .or(usual))
    else {
        return setup;
    };
    setup.agent = m.key().to_string();
    setup.mode = permission(mode);
    let choice = s.stage.default_choice(m.agent);
    if let Some(a) = agents.iter().find(|a| a.id == setup.agent) {
        if a.models.iter().any(|model| model.id == choice.model) {
            setup.model = choice.model
        }
        if supports(a, &setup.model, &choice.effort) {
            setup.effort = choice.effort
        }
    }
    setup
}

fn supports(a: &Agent, model: &str, effort: &str) -> bool {
    let levels = if model.is_empty() {
        &a.efforts
    } else if let Some(item) = a.models.iter().find(|item| item.id == model) {
        &item.efforts
    } else {
        return false;
    };
    effort.is_empty() || levels.iter().any(|level| level.id == effort)
}

#[derive(Default)]
pub(super) struct Catalogue {
    pub offer: Arc<Offer>,
    due: u64,
    probes: HashMap<String, bool>,
    requested: HashSet<nimbeam_core::Agent>,
    reading: Option<Worker<Vec<(String, bool)>>>,
}

impl Catalogue {
    pub fn hurry(&mut self) {
        self.due = 0
    }

    pub fn refresh(&mut self, s: &mut State, now: u64, notify: &Notify) -> u64 {
        if let Some(worker) = &self.reading
            && let Some(result) = finished(worker)
        {
            self.reading = None;
            self.probes.extend(result.unwrap_or_default());
            self.due = 0;
        }
        if now < self.due {
            return self.due;
        }
        self.due = now + 2_000_000_000;
        let mut members: Vec<_> = s
            .stage
            .available
            .iter()
            .copied()
            .filter(|&m| s.stage.can_run(m, ""))
            .collect();
        members.sort_by_cached_key(|&m| std::cmp::Reverse(prompts_to(&s.stage.threads, m)));
        if !s.finding && !s.models.searching && s.models.wanted.is_none() {
            s.models.wanted = members.iter().map(|m| m.agent).find(|a| {
                s.installed.contains(a) && crate::unlisted(s, *a) && self.requested.insert(*a)
            });
        }
        let agents: Vec<_> = members.iter().map(|&m| agent(s, m)).collect();
        let usual = |folder: &str| {
            let mut all = members.iter().copied();
            all.find(|&m| s.stage.can_run(m, folder))
        };
        let mut check = vec![];
        let projects: Vec<_> = folders(s)
            .map(|folder| {
                let copies = if crate::is_cut_off(folder) {
                    self.probes.remove(folder);
                    false
                } else if folder == s.git.folder && !s.git.busy() {
                    s.git.tracked
                } else if let Some(&tracked) = self.probes.get(folder) {
                    tracked
                } else {
                    check.push(folder.to_owned());
                    false
                };
                Project {
                    folder: folder.into(),
                    name: project_name(&s.settings, folder).into(),
                    copies,
                    setup: defaults(s, folder, usual(folder), &agents),
                    absent: members
                        .iter()
                        .filter(|m| !s.stage.reaches(m.agent, folder))
                        .map(|m| m.key().to_string())
                        .collect(),
                    pinned: s.stage.pins.contains_key(folder),
                }
            })
            .collect();
        self.probes
            .retain(|f, _| projects.iter().any(|p| p.folder == *f));
        if self.reading.is_none() && !check.is_empty() {
            self.reading = Worker::start(notify, move || {
                check
                    .into_iter()
                    .map(|f| {
                        let tracked = matches!(
                            changes::git(&f, nimbeam_core::GitWork::Probe, None),
                            Ok(nimbeam_core::GitReply::Folder(true))
                        );
                        (f, tracked)
                    })
                    .collect()
            })
            .ok()
        }
        let next = Offer {
            agents,
            projects,
            workflows: workflows(s).map(String::from).collect(),
            spare: s.settings.prefs.phones_choose.then(|| {
                spare(s)
                    .map(|a| Agent {
                        id: spare_id(a),
                        name: a.label().into(),
                        logo: logo(a),
                        ..Agent::default()
                    })
                    .collect()
            }),
            language: nimbeam_locale::stamp(),
            colors: colors(s),
        };
        if *self.offer != next {
            self.offer = Arc::new(next)
        }
        self.due
    }
}

fn colors(s: &State) -> Colors {
    let own = |dark| {
        let own = s.palette(dark).rgba.into_iter();
        let usual = palette("", dark, &[]).rgba;
        let changed = COLOR_NAMES.into_iter().zip(own).zip(usual);
        changed
            .filter(|((_, own), usual)| own != usual)
            .map(|((name, own), _)| (name.into(), format!("#{own:08x}")))
            .collect()
    };
    Colors {
        always_dark: match s.settings.prefs.theme {
            Theme::System => None,
            Theme::Light => Some(false),
            Theme::Dark => Some(true),
        },
        light: own(false),
        dark: own(true),
    }
}

pub(super) fn validate(
    s: &State,
    offer: &Offer,
    input: &Setup,
    existing: Option<&Thread>,
    copy: bool,
) -> Result<nimbeam_core::Setup, Outcome> {
    let invalid = || refused(mark!("Choose an available setup."));
    let Some(project) = offer.projects.iter().find(|p| p.folder == input.folder) else {
        return Err(invalid());
    };
    if crate::is_cut_off(&input.folder) {
        return Err(refused(HOST));
    }
    if !folders(s).any(|f| f == input.folder)
        || copy && !project.copies
        || existing.is_some_and(|t| t.home() != input.folder)
        || project.absent.contains(&input.agent)
    {
        return Err(invalid());
    }
    let m = member(s, &input.agent).ok_or_else(invalid)?;
    let listed = offer
        .agents
        .iter()
        .find(|a| a.id == input.agent)
        .ok_or_else(invalid)?;
    let current = agent(s, m);
    if ![listed, &current].iter().all(|a| {
        supports(a, &input.model, &input.effort)
            && (a.modes.contains(&input.mode)
                || input.mode == Permission::Bypass
                    && s.stage.allow_bypass
                    && existing.is_some_and(|t| t.mode == Mode::Bypass))
    }) {
        return Err(invalid());
    }
    if !input.workflow.is_empty()
        && (input.orchestra
            || !offer.workflows.contains(&input.workflow)
            || !workflows(s).any(|n| n == input.workflow))
    {
        return Err(invalid());
    }
    Ok(nimbeam_core::Setup {
        conductor: m.agent,
        account: m.account,
        model: input.model.clone(),
        effort: input.effort.clone(),
        mode: match input.mode {
            Permission::ReadOnly => Mode::ReadOnly,
            Permission::Ask => Mode::Ask,
            Permission::Auto => Mode::Auto,
            Permission::Bypass => Mode::Bypass,
        },
        folder: existing.map_or(&input.folder, |t| &t.folder).clone(),
        workflow: input.workflow.clone(),
        orchestra: input.orchestra,
    })
}
