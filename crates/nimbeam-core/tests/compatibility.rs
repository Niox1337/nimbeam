#[path = "../src/test_dir.rs"]
mod test_dir;
use nimbeam_core::*;
use serde_json::Value;
use std::{fs, io};

#[test]
fn saved_files_round_trip() -> io::Result<()> {
    let temp = test_dir::TempDir::new()?;
    let dir = &temp.timeline();
    protect_threads(dir)?;
    let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
    for path in ["timeline/77.json", "archive/88.json"] {
        let t: Thread = serde_json::from_slice(&fs::read(format!("{fixtures}/{path}"))?)?;
        save(dir, &t)?;
        if path.starts_with("archive/") {
            archive(dir, t.id)?;
        }
    }
    let drafts = load_drafts(&format!("{fixtures}/timeline"))?;
    save_drafts(dir, &drafts)?;
    fs::copy(
        format!("{fixtures}/config.json"),
        format!("{}/config.json", temp.0),
    )?;
    let mut c = load_config(&temp.0, &[]);
    assert_eq!(c.notice, "");
    let settings = c.settings.clone();
    let destination = test_dir::TempDir::new()?;
    let mut fresh = load_config(&destination.0, &[]);
    let base = fresh.settings.clone();
    fresh.sync(&base, &settings, ConfigAction::Save);
    assert_eq!(fresh.notice, "");
    c.sync(&settings, &settings, ConfigAction::Save);
    assert_eq!(c.notice, "");
    for path in [
        "timeline/77.json",
        "archive/88.json",
        "drafts.json",
        "config.json",
    ] {
        let mut expected: Value = serde_json::from_slice(&fs::read(format!("{fixtures}/{path}"))?)?;
        let entries = expected.get_mut("entries").and_then(Value::as_array_mut);
        for entry in entries.into_iter().flatten() {
            let fields = entry.as_object_mut().expect("entry");
            fields.retain(|k, v| !(v.is_null() || *v == 0 && k != "parent" || *v == false))
        }
        let actual: Value = serde_json::from_slice(&fs::read(format!("{}/{path}", temp.0))?)?;
        assert_eq!(actual, expected, "{path}");
        if path == "config.json" {
            assert_eq!(
                serde_json::from_slice::<Value>(&fs::read(&fresh.path)?)?,
                expected
            );
        }
    }
    let (threads, skipped) = load_with_report(dir);
    assert!(!skipped.any() && threads[0].entries.len() == 3);
    let (mut archived, skipped) = archived(dir);
    assert!(!skipped && archived[0].entries.is_empty());
    archived[0].read_entries(&format!("{}/archive", temp.0))?;
    assert_eq!(archived[0].entries, threads[0].entries);
    Ok(())
}
