//! 读取历史：提交的内容与文件、公共祖先，以及某个版本中的文件内容。

use super::*;

impl Git {
    /// 提交 `ancestor` 是否为 `descendant` 的祖先（或同一个提交）；查询失败时视为不是。
    pub fn is_ancestor(&self, root: &Path, ancestor: &str, descendant: &str) -> bool {
        let mut command = self.command(root);
        command.args(["merge-base", "--is-ancestor", ancestor, descendant]);
        self.run(&mut command, SHOW_TIMEOUT).is_ok()
    }

    /// 返回 `a`、`b` 两个提交的分叉点（最近的公共祖先）。
    pub fn merge_base(&self, root: &Path, a: &str, b: &str) -> Result<String, String> {
        let mut command = self.command(root);
        command.args(["merge-base", a, b]);
        let stdout = self
            .run(&mut command, SHOW_TIMEOUT)
            .map_err(|_| t!("No fork point between the two branches was found").to_owned())?;
        Ok(String::from_utf8_lossy(&stdout).trim().to_owned())
    }

    /// 空树的对象号。不写死：SHA-1 和 SHA-256 的仓库里空树的对象号不同。
    pub fn empty_tree(&self, root: &Path) -> Result<String, String> {
        let mut command = self.command(root);
        command.args(["hash-object", "-t", "tree", "--stdin"]);
        let stdout = self.run(&mut command, SHOW_TIMEOUT)?;
        let oid = String::from_utf8_lossy(&stdout).trim().to_owned();
        if oid.is_empty() {
            return Err(t!("git hash-object returned no object id").to_owned());
        }
        Ok(oid)
    }
}
