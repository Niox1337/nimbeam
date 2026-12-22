use super::sign_in::prepare_codex_account_in;
use crate::test_dir::TempDir;
use std::{fs, io, path::Path};

#[test]
fn only_a_newly_created_codex_account_gets_keyring_storage() -> io::Result<()> {
    let temp = TempDir::new()?;
    let root = Path::new(&temp.0).join("accounts");
    fs::create_dir_all(root.join("2"))?;
    for id in [0, 2, 3] {
        prepare_codex_account_in(&temp.0, id)?
    }
    assert!(!root.join("0").exists() && !root.join("2/config.toml").exists());
    let path = root.join("3/config.toml");
    assert_eq!(
        fs::read_to_string(&path)?,
        "cli_auth_credentials_store = \"keyring\"\n"
    );
    fs::write(&path, "existing")?;
    prepare_codex_account_in(&temp.0, 3)?;
    assert_eq!(fs::read_to_string(path)?, "existing");
    Ok(())
}
