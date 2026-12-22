use crate::*;

fn daily(at: u64) -> Thread {
    let mut t = Thread::new(1, "", Setup::default());
    t.cues.push(Cue {
        id: 2,
        prompt: Prompt {
            text: "Run".into(),
            ..Default::default()
        },
        setup: t.setup(),
        trigger: Trigger::Local(at),
        repeat: Repetition::Daily,
        ..Default::default()
    });
    t
}

#[test]
fn a_daily_cue_crosses_midnight_and_weekdays_skip_the_weekend() {
    let friday = DAY_MS;
    let midnight = cue_time("00:00", friday - 1).unwrap_or_default();
    assert_eq!(midnight, friday);
    let mut t = daily(midnight);
    assert!(t.release_cue(0, midnight, midnight, midnight).is_some());
    assert_eq!(t.cues[0].trigger, Trigger::Local(friday + DAY_MS));
    assert!(t.release_cue(0, midnight, midnight, midnight).is_none());
    assert_eq!(
        cue_day(friday + DAY_MS, Repetition::Weekdays),
        friday + 3 * DAY_MS
    );
}

#[test]
fn a_late_cue_runs_within_ten_minutes_and_a_missed_repeat_keeps_one_request() {
    let mut t = daily(DAY_MS);
    assert!(t.release_cue(0, DAY_MS, DAY_MS, DAY_MS + 599999).is_some());
    let at = occurrence(2 * DAY_MS, Repetition::Daily, 9 * DAY_MS + 600000);
    assert_eq!(at, 9 * DAY_MS);
    assert!(t.release_cue(0, at, at, at + 600000).is_none());
    assert_eq!(t.cues.len(), 2);
    assert_eq!(t.cues[0].trigger, Trigger::Local(10 * DAY_MS));
    assert_eq!(t.cues[1].trigger, Trigger::Missed(2));
}
