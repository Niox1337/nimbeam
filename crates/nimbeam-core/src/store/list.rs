use crate::*;
use serde::de::{
    Deserialize, Deserializer, MapAccess, SeqAccess, Visitor, value::MapAccessDeserializer,
};
use std::{io, path::Path};

pub(crate) fn read_listed(path: &Path, archive: bool, bytes: &mut Vec<u8>) -> io::Result<Thread> {
    if !path.metadata()?.is_file() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    read_stored(path, bytes)?;
    let t = summary(bytes)?;
    if !archive && (!t.queue.is_empty() || t.run.is_some()) {
        let mut open: Thread = serde_json::from_slice(bytes)?;
        open.source.clear();
        open.away = None;
        *open.history_stamp.0.lock().unwrap() = Some(blake3::hash(bytes));
        open.close_reply();
        return Ok(open);
    }
    Ok(Thread {
        id: t.id,
        title: t.title,
        folder: t.folder,
        conductor: t.conductor,
        account: t.account,
        orchestra: t.orchestra,
        mode: t.mode,
        model: t.model,
        effort: t.effort,
        pinned: t.pinned,
        inbox: t.inbox,
        contexts: t.contexts,
        others: t.others,
        sessions: t.sessions,
        seen: t.seen,
        fork: t.fork,
        origin: t.origin,
        phase: t.phase,
        run: t.run,
        failed_at: t.failed_at,
        entries: vec![],
        away: Some(t.entries.0),
        source: String::new(),
        history_stamp: HistoryStamp::default(),
        score: t.score,
        policy: t.policy,
        workflow: t.workflow,
        lanes: t.lanes,
        plan: t.plan,
        queue: t.queue,
        next_ticket: t.next_ticket,
        cues: t.cues,
        last_checkpoint: t.last_checkpoint,
        accepted: t.accepted,
        worktree: t.worktree,
        pull: t.pull,
        told: t.told,
        results: t.results,
    })
}

// Validate the text as a string without retaining it in the list.
struct SkipText;
impl<'de> Visitor<'de> for SkipText {
    type Value = Self;
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("entry text")
    }

    fn visit_str<E: serde::de::Error>(self, _: &str) -> Result<Self, E> {
        Ok(Self)
    }
}

impl<'de> Deserialize<'de> for SkipText {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_str(Self)
    }
}

pub(super) struct Closed(EntrySummary);
impl<'de> Visitor<'de> for Closed {
    type Value = Self;
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("conversation entries")
    }

    fn visit_seq<A: SeqAccess<'de>>(mut self, mut seq: A) -> Result<Self, A::Error> {
        while let Some(Object(e)) = seq.next_element::<Object<Entry<SkipText>>>()? {
            self.0.record(&e);
        }
        Ok(self)
    }
}

impl<'de> Deserialize<'de> for Closed {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_seq(Self(EntrySummary::default()))
    }
}

// Stored records have named fields and cannot be positional arrays.
struct Object<T>(T);
impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Fields<T>(std::marker::PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for Fields<T> {
            type Value = Object<T>;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an object")
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                T::deserialize(MapAccessDeserializer::new(map)).map(Object)
            }
        }
        d.deserialize_map(Fields(std::marker::PhantomData))
    }
}

pub(super) fn summary(bytes: &[u8]) -> io::Result<Thread<Closed>> {
    let text = std::str::from_utf8(bytes).map_err(|_| io::ErrorKind::InvalidData)?;
    Ok(serde_json::from_str::<Object<Thread<Closed>>>(text)?.0)
}

pub(super) fn entries(bytes: &[u8], id: u64, count: u64) -> io::Result<Vec<Entry>> {
    let text = std::str::from_utf8(bytes).map_err(|_| io::ErrorKind::InvalidData)?;
    let Object(t) = serde_json::from_str::<Object<Thread<Vec<Object<Entry>>>>>(text)?;
    if t.id != id || (t.entries.len() as u64) < count {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(t.entries.into_iter().map(|Object(e)| e).collect())
}

pub(super) fn history_count(bytes: &[u8], id: u64) -> io::Result<u64> {
    let t = summary(bytes)?;
    if t.id != id {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(t.entries.0.count)
}
