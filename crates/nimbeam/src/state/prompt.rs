use super::*;
pub const QUEUE_H: f32 = 26.;
pub fn scroll_queue(s: &mut State, view: Rect, offset: f32, dragging: bool, now: u64) -> f32 {
    let reveal = s.sending.reveal.take();
    let drag = s.sending.drag.take();
    let Some(i) = s.at() else { return offset };
    let t = &s.stage.threads[i];
    let start = t.cues.len() as f32 * QUEUE_H;
    let end = (start + t.queue.len() as f32 * QUEUE_H - view.h).max(0.);
    if let Some(k) = reveal.and_then(|id| t.queued_index(id)) {
        let y = start + k as f32 * QUEUE_H - offset;
        return (offset
            + if y < 0. {
                y
            } else {
                (y + QUEUE_H - view.h).max(0.)
            })
        .clamp(0., end);
    }
    let Some(mut d) = drag else { return offset };
    if !s.front
        || t.id != d.thread
        || !dragging
        || t.queued_index(d.ticket).is_none()
        || s.stage.prompts.locked(t.id, d.ticket)
    {
        return offset;
    }
    d.viewport = view;
    let up = d.y < view.y && offset > start;
    let down = d.y >= view.bottom() && offset < end;
    let mut next = offset;
    if !d.moved || !up && !down {
        d.scroll_ns = 0
    } else if now >= d.scroll_ns {
        next = if up {
            (offset - QUEUE_H).max(start)
        } else {
            (offset + QUEUE_H).min(end)
        };
        let more = if up { next > start } else { next < end };
        d.scroll_ns = if offset != next && more {
            now.saturating_add(40_000_000)
        } else {
            0
        }
    }
    d.top = view.y + start - next;
    if next != offset {
        d.aim(t)
    }
    s.sending.drag = Some(d);
    next
}
