/// 一处修改：在 `start` 处删除 `removed`，再插入 `inserted`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// 修改的起点（位置，从 0 起的 `char` 偏移）。
    pub start: usize,
    /// 被删除的文本。
    pub removed: String,
    /// 插入的文本。
    pub inserted: String,
}
