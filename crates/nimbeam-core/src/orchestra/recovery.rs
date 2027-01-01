use super::stage::queue;
use crate::*;
use nimbeam_locale::mark;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum RunMark {
    Turn(#[serde(with = "crate::payload")] Phase),
    Compact(#[serde(with = "crate::payload")] Setup),
}

pub(crate) fn run_mark(job: &Job, phase: Phase) -> RunMark {
    if job.compact {
        RunMark::Compact(Setup {
            conductor: job.seat.agent,
            account: job.seat.account,
            mode: Mode::ReadOnly,
            model: job.model.clone(),
            effort: job.effort.clone(),
            ..Default::default()
        })
    } else if job.seat.part.is_some() {
        RunMark::Turn(Phase::Playing)
    } else {
        RunMark::Turn(phase)
    }
}

impl Stage {
    pub fn resume_run(&mut self, i: usize) -> bool {
        let Some(t) = self.threads.get(i) else {
            return false;
        };
        let id = t.id;
        if t.away.is_some() || self.busy(id) {
            return false;
        }
        let phase = match &t.run {
            Some(RunMark::Compact(setup)) if self.can_run(setup.lead(), t.home()) => {
                let setup = setup.clone();
                self.compact(i, &setup);
                return self.busy(id);
            }
            Some(RunMark::Turn(phase @ (Phase::Planning | Phase::Idle)))
                if self.can_run(t.lead(), t.home()) =>
            {
                *phase
            }
            _ => return false,
        };
        let agent = t.conductor;
        let text =
            "Check what was already done before the interruption and finish the last request.";
        let text = if phase == Phase::Planning {
            self.brief(text, t.home())
        } else {
            text.into()
        };
        self.threads[i].phase = phase;
        queue(self, i, &text);
        self.threads[i].push(
            EntryKind::Step,
            agent,
            mark!("Continued after interruption"),
        );
        true
    }
}
