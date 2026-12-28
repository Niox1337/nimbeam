//! 提交。

use super::*;

impl Git {
    /// Commit the index file `index` and keep the message as written.
    pub fn commit_with_index(
        &self,
        root: &Path,
        message: &str,
        index: &Path,
    ) -> Result<(), String> {
        self.require_trust(root)?;
        let mut command = self.command_with_hooks(root, root);
        command
            .env("GIT_INDEX_FILE", index)
            .args(["commit", "--file=-", "--cleanup=whitespace"]);
        self.finish(&mut command, message.as_bytes().to_vec(), COMMIT_TIMEOUT)
    }
}
