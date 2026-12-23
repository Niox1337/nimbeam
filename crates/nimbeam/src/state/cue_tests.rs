use super::test_helper::*;
use super::*;
#[test]
fn a_cue_is_consumed_on_disk_before_dispatch_and_cannot_run_twice() -> Result {
    let temp = TempDir::new()?;
    let dir = &temp.timeline();
    let mut s = sample();
    s.now_ms = 100000000;
    s.composer.show("Check");
    s.composer.add_files(["/a b".into()]);
    s.update(Msg::Cue(CueMsg::Open));
    assert_eq!(s.focus, Some(Focus::Menu("time")));
    s.update(Msg::Dismiss);
    assert!(!s.cue.open && s.stage.stops.is_empty());
    s.update(Msg::Cue(CueMsg::Open));
    s.update(Msg::Cue(CueMsg::Choose(CueChoice::Hour)));
    assert!(cue_work(&mut s, dir) && s.composer.files.is_empty() && s.stage.jobs.is_empty());
    s.stage.threads = load(dir);
    run_cues(&mut s, dir, 0);
    assert_eq!(s.cue.due_ns, 3600000000000);
    assert!(s.stage.jobs.is_empty());
    s.now_ms += 3600000;
    assert!(run_cues(&mut s, dir, 1));
    assert_eq!(s.stage.jobs.len(), 1);
    assert!(s.stage.jobs[0].prompt.ends_with("Check\n/a b"));
    s.stage.jobs.clear();
    s.stage.threads = load(dir);
    run_cues(&mut s, dir, 2);
    s.stage.threads[0].read_entries(dir)?;
    assert_eq!(s.stage.threads[0].entries.len(), 2);
    assert!(s.stage.jobs.is_empty() && s.cue.due_ns == 0);
    Ok(())
}
