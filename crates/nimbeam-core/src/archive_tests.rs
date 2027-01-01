use crate::{test_dir::TempDir, *};
use std::{
    fs, io,
    time::{Duration, SystemTime},
};

#[test]
fn archive_and_restore_never_replace_a_thread_with_the_same_id() -> io::Result<()> {
    let temp = TempDir::new()?;
    let dir = &temp.timeline();
    let mut t = Thread::new(7, "First", Setup::default());
    t.push(EntryKind::Prompt, Agent::Claude, "First");
    save(dir, &t)?;
    archive(dir, 7)?;
    t.title = "Second".into();
    t.entries[0].text = "Second".into();
    save(dir, &t)?;
    assert!(archive(dir, 7).is_err());
    assert!(restore_archived(dir, 7).is_err());
    let (threads, skipped) = archived(dir);
    assert!(!skipped);
    assert_eq!(threads[0].title, "First");
    assert_eq!(load(dir)[0].title, "Second");
    delete_archived(dir, 7)?;
    archive(dir, 7)?;
    restore_archived(dir, 7)?;
    assert_eq!(load(dir)[0].title, "Second");
    Ok(())
}

#[test]
fn other_users_cannot_open_the_folders_of_the_threads() -> io::Result<()> {
    let temp = TempDir::new()?;
    let dir = &temp.timeline();
    fs::create_dir_all(dir)?;
    let path = format!("{dir}/1.json");
    fs::write(&path, "{}")?;
    protect_threads(dir)?;
    #[cfg(unix)]
    for folder in [dir, &format!("{}/archive", temp.0)] {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(folder)?.permissions().mode() & 0o777, 0o700);
    }
    assert_eq!(fs::read_to_string(path)?, "{}");
    Ok(())
}

#[test]
fn packed_threads_come_back_whole_and_expire_only_by_their_own_age() -> io::Result<()> {
    let temp = TempDir::new()?;
    let dir = &temp.timeline();
    for id in [1, 2, 3] {
        let mut t = Thread::new(id, "Test", Setup::default());
        t.push(EntryKind::Prompt, Agent::Claude, "Text ".repeat(1000));
        save(dir, &t)?;
    }
    let whole = fs::read(format!("{dir}/1.json"))?;
    let day = Duration::from_secs(86400);
    let old = SystemTime::now() - day * 40;
    for id in [1, 2] {
        let file = fs::File::options()
            .write(true)
            .open(format!("{dir}/{id}.json"))?;
        file.set_modified(old)?;
        assert!(unchanged_for(dir, id, day * 30));
        archive(dir, id)?;
    }
    assert!(!unchanged_for(dir, 3, day * 30));
    // An archived thread that is not packed yet has no age.
    assert_eq!(delete_expired(dir, day, |_| true), (vec![], 0));
    pack_archive(dir);
    assert_eq!(delete_expired(dir, day, |_| true), (vec![], 0));
    let (threads, skipped) = archived(dir);
    assert!(!skipped && threads.len() == 2 && in_archive(dir, 1));
    let packed = format!("{}/archive/1.json.zst", temp.0);
    assert!(fs::metadata(&packed)?.len() < whole.len() as u64 / 10);

    restore_archived(dir, 1)?;
    assert_eq!(fs::read(format!("{dir}/1.json"))?, whole);
    assert!(!in_archive(dir, 1) && !unchanged_for(dir, 1, day));

    let packed = format!("{}/archive/2.json.zst", temp.0);
    let file = fs::File::options().write(true).open(packed)?;
    file.set_modified(old)?;
    assert_eq!(delete_expired(dir, day * 30, |id| id != 2), (vec![], 0));
    assert_eq!(
        delete_expired(dir, day * 30, |_| true),
        (vec![(2, String::new())], 0)
    );
    assert!(!in_archive(dir, 2) && load(dir).len() == 2);
    Ok(())
}
