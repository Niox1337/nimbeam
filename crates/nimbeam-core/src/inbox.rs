use crate::*;

#[derive(
    Clone, Debug, PartialEq, Eq, Copy, Hash, serde::Serialize, serde::Deserialize, Default,
)]
pub enum Place {
    #[default]
    Active,
    Settled(#[serde(with = "crate::payload")] u64),
    Snoozed(#[serde(with = "crate::payload")] u64),
}

#[derive(
    Clone, Debug, PartialEq, Eq, Copy, Hash, serde::Serialize, serde::Deserialize, Default,
)]
#[serde(default)]
pub struct Inbox {
    pub place: Place,
    pub unread: Option<News>,
}

pub(crate) fn prompted(g: &mut Stage, i: usize, automatic: bool) {
    let Some(t) = g.threads.get_mut(i) else {
        return;
    };
    match t.inbox.place {
        Place::Active => return,
        Place::Settled(_) => {}
        Place::Snoozed(_) if automatic => return,
        Place::Snoozed(_) => g.news.push((t.id, News::Unread)),
    }
    t.inbox.place = Place::Active;
}
