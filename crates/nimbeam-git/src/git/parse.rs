//! 解析 `git` 的输出：状态、分支、提交的文件，以及出错时给用户看的说明。
//!
//! 各命令的输出格式见各函数的文档；本模块不启动进程，输入由 [`Git`] 的方法取回。

use super::*;

/// 从 `git` 的输出里挑出失败的原因，用作给用户的说明。
///
/// 优先取 `error:`、`fatal:`、`! [rejected]`、`CONFLICT` 开头的行，没有这样的行时取第一行
/// 非空的内容。这一行以冒号结尾时，`git` 在其后列出相关的文件（每行一个，以制表符缩进，与
/// 语言无关）：最多 [`LISTED_FILES`] 个文件名接在冒号后面，其余写成省略号。进度改写的行只看
/// 最后的内容（见 [`settled`]）。
pub(crate) fn failure(output: &[u8]) -> String {
    let text = settled(&String::from_utf8_lossy(output).replace('\0', ""));
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let explains = |l: &&str| {
        let l = l.trim();
        l.starts_with("error:")
            || l.starts_with("fatal:")
            || l.starts_with("! [")
            || l.starts_with("CONFLICT")
    };
    let Some(at) = lines
        .iter()
        .position(explains)
        .or((!lines.is_empty()).then_some(0))
    else {
        return t!("Git failed").to_owned();
    };
    let line = lines[at]
        .trim()
        .trim_start_matches("fatal: ")
        .trim_start_matches("error: ");
    if !line.ends_with([':', '：']) {
        return line.to_owned();
    }
    let files: Vec<&str> = lines[at + 1..]
        .iter()
        .take_while(|l| l.starts_with('\t'))
        .map(|l| l.trim())
        .collect();
    let mut shown = files
        .iter()
        .take(LISTED_FILES)
        .copied()
        .collect::<Vec<_>>()
        .join(", ");
    if files.len() > LISTED_FILES {
        shown.push_str(", ...");
    }
    if shown.is_empty() {
        return line.to_owned();
    }
    let gap = if line.ends_with('：') { "" } else { " " };
    format!("{line}{gap}{shown}")
}

/// [`failure`] 的说明中最多列出的文件数（个）。
const LISTED_FILES: usize = 3;

/// 返回 `text` 中各行最终显示的内容：进度（`--progress`）以回车反复改写同一行，每行只保留回车
/// 分隔的最后一段非空内容。
fn settled(text: &str) -> String {
    let lines = text.lines().map(|line| {
        (line.rsplit('\r'))
            .find(|part| !part.trim().is_empty())
            .unwrap_or_default()
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// 返回运行 `git` 失败的原因说明，用于展示给用户。
pub(crate) fn describe(error: &RunError) -> String {
    match error {
        RunError::Spawn(e) => t!("Couldn't run Git ({e})", e),
        RunError::Timeout => t!("git Timed out").into(),
        RunError::TooLarge => t!("git Too much output").into(),
    }
}
