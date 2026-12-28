use crate::*;

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ImagePrompt {
    pub prompt: Prompt,
    pub(crate) text: String,
    pub(crate) session: String,
    pub(crate) steer: String,
}

impl ImagePrompt {
    pub fn line(&self, blocks: &str) -> String {
        let (method, id) = if self.steer.is_empty() {
            ("session/prompt", "4".into())
        } else {
            ("_session/steering", encode(&self.steer))
        };
        let mut line = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"method\":\"{method}\",\"params\":{{\"sessionId\":{},\"prompt\":[",
            encode(&self.session)
        );
        if !self.text.is_empty() {
            line.push_str(&format!(
                r#"{{"type":"text","text":{}}}"#,
                encode(&self.text)
            ));
            if !blocks.is_empty() {
                line.push(',')
            }
        }
        line.push_str(blocks);
        line.push_str("]}}\n");
        line
    }

    pub fn with_images(&mut self, remaining: Vec<String>, blocks: &str) -> String {
        if blocks.is_empty() {
            return self.line("");
        }
        let original = self.prompt.request();
        self.prompt.files = remaining;
        let replacement = self.prompt.request();
        if self.text.starts_with(&original) {
            self.text.replace_range(..original.len(), &replacement)
        } else if self.text.ends_with(&original) {
            self.text
                .replace_range(self.text.len() - original.len().., &replacement)
        } else {
            return self.line("");
        }
        self.line(blocks)
    }
}

impl Player {
    pub fn image_prompt(&mut self) -> Option<ImagePrompt> {
        if self.finished || self.failed || self.encoding.is_some() || !self.outgoing.is_empty() {
            return None;
        }
        self.job.preparing.take()
    }

    pub fn images_ready(&mut self, g: &mut Stage, bytes: Vec<u8>) {
        self.encoding = None;
        if self.finished || self.failed || g.stops.contains(&self.seat.thread) {
            return;
        }
        if self.outgoing.is_empty() {
            self.outgoing = bytes
        } else {
            self.outgoing.extend(bytes)
        }
        g.handed.insert(self.seat);
        if self.job.steering {
            if let Some(k) = g.prompts.active(self.seat.thread) {
                self.job.steer_id.clone_from(&g.prompts.turns[k].request)
            } else {
                g.hear(
                    self.seat,
                    Event::Steering(Steering::Ready(self.job.session.clone())),
                )
            }
        }
    }
}
