use super::test_helper::*;
use super::*;
#[test]
fn disabling_bypass_leaves_the_running_job_alone_and_gates_the_queued_prompt() {
    let mut s = sample();
    assert!(!s.stage.allow_bypass);
    assert!(!offered_modes(&s).contains(&Mode::Bypass));
    allow_bypass(&mut s, true);
    s.update(Msg::Preference(Preference::Mode(Mode::Bypass)));
    assert_eq!(s.settings.prefs.mode, Mode::Bypass);
    s.settings.set_project(Project {
        folder: s.setup.folder.clone(),
        mode: Some(Mode::Bypass),
        ..Default::default()
    });
    s.update(Msg::Mode(ModeMsg::Next));
    assert_eq!(s.setup.mode, Mode::Auto);
    s.update(Msg::Mode(ModeMsg::Next));
    assert_eq!(s.setup.mode, Mode::ReadOnly);
    s.update(Msg::Mode(ModeMsg::Open));
    assert_eq!(s.focus, Some(Focus::Mode(Mode::ReadOnly)));
    s.update(Msg::Mode(ModeMsg::Choose(Mode::Bypass)));
    assert_eq!(
        s.stage.request(s.current, "First", &s.setup, 8, false),
        s.current
    );
    assert_eq!(
        s.stage
            .submit(s.current, prompt("Next"), s.setup.clone(), 9, false),
        s.current
    );
    let running = s.stage.jobs.pop().expect("first job");
    s.stage.live.push(running.seat);
    allow_bypass(&mut s, false);
    assert_eq!(s.settings.prefs.mode, Mode::Ask);
    assert_eq!(s.settings.projects[0].mode, Some(Mode::Ask));
    assert_eq!(current_mode(&s, false), Mode::Ask);
    assert_eq!(running.mode, Mode::Bypass);
    assert!(s.stage.stops.is_empty());
    s.stage.ended(running.seat, Outcome::Done);
    assert_eq!(s.stage.jobs[0].mode, Mode::Ask);
}
