use crate::{test_dir::TempDir, *};
use std::{fs, io};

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
