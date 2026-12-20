use super::*;
/// 返回把 `old` 改成 `new` 的逐行修改，按位置从后往前排列。
///
/// 两段文本相同时结果为空。从后往前排列使 [`crate::editing::edit::Transaction`] 依次应用时，
/// 靠前的位置不受靠后的修改影响。
pub fn line_changes(old: &str, new: &str) -> Vec<Change> {
    let (a, b) = (lines(old), lines(new));
    let mut changes = Vec::new();
    let mut line = 0;
    let mut start = 0;
    for (ra, rb) in hunks(&a, &b) {
        start += a[line..ra.start]
            .iter()
            .map(|l| l.chars().count())
            .sum::<usize>();
        let removed = a[ra.clone()].concat();
        let removed_chars = removed.chars().count();
        changes.push(Change {
            start,
            removed,
            inserted: b[rb].concat(),
        });
        start += removed_chars;
        line = ra.end;
    }

    changes.reverse();
    changes
}

/// 返回 `positions` 中每个位置在应用 `changes`（[`line_changes`] 的结果）之后的位置。
///
/// 返回值与 `positions` 一一对应。位于未修改行的位置按之前增减的字符数平移；位于被修改行的
/// 位置先按去掉空白后相同的行对应，再按之前的非空白字符个数定位：格式化几乎只改动空白，光标
/// 因此仍停在同一个词的同一处。落在同一段改动内的多个位置（选区两端、窗口首行）共用一次计算。
///
/// # Panics
///
/// `changes` 中某一处的 `start` 加上 `removed` 的字符数超出 `usize` 的范围时 panic。
pub fn map_positions(changes: &[Change], positions: &[usize]) -> Vec<usize> {
    let mut mapped: Vec<Option<usize>> = vec![None; positions.len()];
    let mut delta = 0isize;

    for change in changes.iter().rev() {
        let removed = change.removed.chars().count();
        let end = change.start + removed;
        let mut alignment = None;
        for (pos, out) in positions.iter().zip(&mut mapped) {
            if out.is_some() || *pos >= end {
                continue;
            }
            *out = Some(if *pos < change.start {
                pos.saturating_add_signed(delta)
            } else {
                let alignment = alignment
                    .get_or_insert_with(|| Alignment::new(&change.removed, &change.inserted));
                change.start.saturating_add_signed(delta) + alignment.map(pos - change.start)
            });
        }
        delta += change.inserted.chars().count() as isize - removed as isize;
    }

    positions
        .iter()
        .zip(mapped)
        .map(|(pos, out)| out.unwrap_or_else(|| pos.saturating_add_signed(delta)))
        .collect()
}

/// 一段改动内新旧两侧的对应关系：去掉空白后相同的行一一对应，不同的行合成小段整体对应。
struct Alignment<'a> {
    /// 旧文本的各行，含换行符。
    old: Vec<&'a str>,
    /// 新文本的各行，含换行符。
    new: Vec<&'a str>,
    /// 新旧两侧不同的行区间。
    ///
    /// 末尾补一个空区间，使最后一个区间之后的相同行与前面的相同行走同一套处理逻辑。
    hunks: Vec<Hunk>,
}

impl<'a> Alignment<'a> {
    fn new(old: &'a str, new: &'a str) -> Self {
        let (old, new) = (lines(old), lines(new));
        // 只比较去掉空白后的内容，并用其 64 位 FNV-1a 哈希代替字符串：整篇重排时这一段可能是
        // 整个文件，用哈希可避免为每行分配字符串。哈希碰撞的后果只是光标位置略有偏差。
        let squash = |lines: &[&str]| -> Vec<u64> {
            lines
                .iter()
                .map(|l| fnv(l.bytes().filter(|b| !b.is_ascii_whitespace())))
                .collect()
        };
        let mut hunks = diff(&squash(&old), &squash(&new))
            .unwrap_or_else(|| vec![(0..old.len(), 0..new.len())]);
        hunks.push((old.len()..old.len(), new.len()..new.len()));
        Alignment { old, new, hunks }
    }

    /// 返回旧侧第 `offset` 个字符在新侧对应的位置（字符偏移，相对本段开头）。
    fn map(&self, offset: usize) -> usize {
        let (a, b) = (&self.old, &self.new);
        let chars = |lines: &[&str]| lines.iter().map(|l| l.chars().count()).sum::<usize>();
        let (mut ai, mut bi) = (0, 0);
        let (mut a_off, mut b_off) = (0, 0);
        for (ra, rb) in &self.hunks {
            for (old_line, new_line) in a[ai..ra.start].iter().zip(&b[bi..rb.start]) {
                let len = old_line.chars().count();
                if offset < a_off + len {
                    return b_off + by_content(old_line.chars(), new_line.chars(), offset - a_off);
                }
                a_off += len;
                b_off += new_line.chars().count();
            }

            let (old_part, new_part) = (&a[ra.clone()], &b[rb.clone()]);
            let len = chars(old_part);
            if offset < a_off + len {
                let (old, new) = (old_part.iter(), new_part.iter());
                let (old, new) = (old.flat_map(|l| l.chars()), new.flat_map(|l| l.chars()));
                return b_off + by_content(old, new, offset - a_off);
            }
            a_off += len;
            b_off += chars(new_part);
            (ai, bi) = (ra.end, rb.end);
        }

        b_off
    }
}

/// 返回 `old` 中第 `offset` 个字符在 `new` 中的对应位置，按该位置之前的非空白字符个数对应。
///
/// 紧邻字符的位置跟随该字符：位于词尾、行尾时停在对应字符之后，位于字符之前时停在对应字符
/// 之前。两侧都是空白时，同一行内的位置停在前一个字符之后；空行上的位置从上一个字符之后数过
/// 同样多个换行，目标行有字符时停在该字符之前，是空行时停在行首。
///
/// 两侧都按字符逐个读取，不收集成数组，因为一段改动可能是整个文件。
fn by_content(
    old: impl IntoIterator<Item = char>,
    new: impl IntoIterator<Item = char>,
    offset: usize,
) -> usize {
    let mut old = old.into_iter();
    // `offset` 之前的非空白字符数，最后一个非空白字符之后的换行数（`\r\n` 计为一个）。
    let (mut count, mut breaks) = (0, 0);
    let (mut any, mut after_word, mut cr) = (false, false, false);
    for c in old.by_ref().take(offset) {
        after_word = !c.is_whitespace();
        match c {
            '\n' => {
                breaks += 1;
                cr = false;
            }
            c if c.is_whitespace() => {
                breaks += usize::from(cr);
                cr = c == '\r';
            }
            _ => {
                (count, breaks, any, cr) = (count + 1, 0, true, false);
            }
        }
    }
    breaks += usize::from(cr);
    let before_word = old.next().is_some_and(|c| !c.is_whitespace());

    let mut new = new.into_iter().peekable();
    let (mut i, mut seen) = (0, 0);
    // 读过的最后两个字符：`new` 的非空白字符不够时，停在末尾的换行符之前。
    let mut tail = ['\0'; 2];
    while seen < count {
        let Some(c) = new.next() else {
            return match tail {
                ['\r', '\n'] => i - 2,
                [_, '\n' | '\r'] => i - 1,
                _ => i,
            };
        };
        seen += usize::from(!c.is_whitespace());
        i += 1;
        tail = [tail[1], c];
    }
    if after_word || (!before_word && any && breaks == 0) {
        return i;
    }
    if before_word {
        while new.peek().is_some_and(|c| c.is_whitespace()) {
            new.next();
            i += 1;
        }
        return i;
    }

    let mut remaining = breaks;
    while remaining > 0 {
        match new.peek() {
            None => break,
            Some('\r') => {
                new.next();
                i += 1;
                if new.next_if_eq(&'\n').is_some() {
                    i += 1;
                }
                remaining -= 1;
            }
            Some('\n') => {
                new.next();
                i += 1;
                remaining -= 1;
            }
            Some(c) if c.is_whitespace() => {
                new.next();
                i += 1;
            }
            // 新文本中的空行比旧文本少：停在下一个非空白字符之前。
            Some(_) => return i,
        }
    }
    let line_start = i;
    while new
        .peek()
        .is_some_and(|c| c.is_whitespace() && !matches!(c, '\n' | '\r'))
    {
        new.next();
        i += 1;
    }
    if new.peek().is_some_and(|c| !c.is_whitespace()) {
        i
    } else {
        line_start
    }
}
