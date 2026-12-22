use crate::*;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
#[serde(default)]
pub struct Prompt {
    pub text: String,
    pub files: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub struct Queued {
    pub id: u64,
    pub prompt: Prompt,
    pub setup: Setup,
    #[serde(default)]
    pub cue: bool,
}

impl Prompt {
    pub fn request(&self) -> String {
        let mut out = self.text.trim().to_owned();
        for path in &self.files {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(path);
        }
        out
    }
}

impl Stage {
    pub fn submit(
        &mut self,
        thread: Option<u64>,
        prompt: Prompt,
        setup: Setup,
        now_ms: u64,
        cue: bool,
    ) -> Option<u64> {
        let text = prompt.request();
        if let Some(id) = thread.filter(|&id| self.busy(id)) {
            let i = self.find(id)?;
            if text.is_empty() || !self.available.contains(&setup.lead()) {
                return None;
            }
            let t = &self.threads[i];
            let mut ticket = now_ms.max(t.next_ticket);
            if t.next_ticket == 0 {
                for item in &t.queue {
                    if item.id >= ticket {
                        ticket = item.id.checked_add(1)?
                    }
                }
            }
            let next = ticket.checked_add(1)?;
            prompted(self, i, cue);
            self.threads[i].next_ticket = next;
            self.threads[i].queue.push(Queued {
                id: ticket,
                cue,
                prompt,
                setup,
            });
            self.saves.push(id);
            return Some(id);
        }
        let id = self.request(thread, &text, &setup, now_ms, cue)?;
        self.attach(id, prompt);
        Some(id)
    }

    fn attach(&mut self, id: u64, prompt: Prompt) {
        if let Some(plan) = self.plans.get_mut(&id) {
            if prompt.files.is_empty() {
                *plan = prompt;
                return;
            }
            *plan = prompt.clone();
        }
        if !prompt.files.is_empty()
            && let Some(job) = self.jobs.last_mut()
        {
            job.attachment = Some(prompt);
        }
    }

    pub fn send_next(&mut self, i: usize) -> bool {
        let Some(t) = self.threads.get(i) else {
            return false;
        };
        let id = t.id;
        let Some(next) = t.queue.first() else {
            return false;
        };
        if self.busy(id)
            || self.prompts.paused(id)
            || self.prompts.editing.get(&id) == Some(&next.id)
        {
            return false;
        }
        let mode = t.mode.allowed(self.allow_bypass);
        let next = self.threads[i].queue.remove(0);
        if self
            .request(Some(id), &next.prompt.request(), &next.setup, id, true)
            .is_none()
        {
            self.threads[i].queue.insert(0, next);
            return false;
        }
        self.threads[i].mode = mode;
        if let Some(job) = self.jobs.last_mut() {
            job.from_cue = next.cue
        }
        self.attach(id, next.prompt);
        true
    }

    pub fn move_prompt(&mut self, thread: u64, ticket: u64, before: Option<u64>) -> bool {
        let Some(i) = self.find(thread) else {
            return false;
        };
        if self.prompts.locked(thread, ticket) {
            return false;
        }
        let t = &mut self.threads[i];
        let Some(from) = t.queued_index(ticket) else {
            return false;
        };
        let Some(mut to) = self.prompts.destination(t, before) else {
            return false;
        };
        if to > from {
            to -= 1
        }
        if from == to {
            return false;
        }
        let item = t.queue.remove(from);
        t.queue.insert(to, item);
        self.saves.push(thread);
        true
    }

    pub fn take_prompt(&mut self, i: usize, ticket: u64) -> Option<Prompt> {
        let t = self.threads.get_mut(i)?;
        if self.prompts.locked(t.id, ticket) {
            return None;
        }
        let k = t.queued_index(ticket)?;
        self.saves.push(t.id);
        Some(t.queue.remove(k).prompt)
    }

    pub fn revise(&mut self, thread: u64, ticket: u64, prompt: Prompt) -> bool {
        let Some(i) = self.find(thread) else {
            return false;
        };
        if self.prompts.editing.get(&thread) != Some(&ticket) {
            return false;
        }
        let Some(k) = self.threads[i].queued_index(ticket) else {
            return false;
        };
        self.threads[i].queue[k].prompt = prompt;
        self.saves.push(thread);
        true
    }
}

impl QueueState {
    pub fn locked(&self, thread: u64, ticket: u64) -> bool {
        self.editing.get(&thread) == Some(&ticket) || self.sending(thread) == Some(ticket)
    }

    pub fn destination(&self, t: &Thread, before: Option<u64>) -> Option<usize> {
        let Some(id) = before else {
            return Some(t.queue.len());
        };
        let to = t.queued_index(id)?;
        if self
            .sending(t.id)
            .and_then(|id| t.queued_index(id))
            .is_some_and(|k| to <= k)
        {
            return None;
        }
        Some(to)
    }
}

impl Thread {
    pub fn queued_index(&self, ticket: u64) -> Option<usize> {
        self.queue.iter().position(|item| item.id == ticket)
    }
}
