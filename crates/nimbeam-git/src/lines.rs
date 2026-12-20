/// 文件的行尾风格。
///
/// 读入时检测，新插入的换行使用同一风格，保存时原样写回。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineEnding {
    /// LF（`\n`），Unix 风格。
    #[default]
    Lf,
    /// CRLF（`\r\n`），Windows 风格。
    CrLf,
    /// CR（`\r`），经典 Mac OS 风格。
    Cr,
}

impl LineEnding {
    /// 返回行尾对应的字符串（`\n`、`\r\n` 或 `\r`）。
    pub fn as_str(self) -> &'static str {
        match self {
            LineEnding::Lf => "\n",
            LineEnding::CrLf => "\r\n",
            LineEnding::Cr => "\r",
        }
    }

    /// 统计字符串前 1000 个换行符（`\r\n`、`\r`、`\n`），返回出现次数最多的一种。
    ///
    /// 直接扫描 `text.as_bytes()`，无需构造 [`Rope`]。没有换行符时返回 `LF`。
    pub fn detect_str(text: &str) -> LineEnding {
        let (mut lf, mut crlf, mut cr) = (0usize, 0usize, 0usize);
        let bytes = text.as_bytes();
        let mut i = 0;

        while i < bytes.len() && lf + crlf + cr < 1000 {
            match bytes[i] {
                b'\r' => {
                    if bytes.get(i + 1) == Some(&b'\n') {
                        crlf += 1;
                        i += 1;
                    } else {
                        cr += 1;
                    }
                }
                b'\n' => lf += 1,
                _ => {}
            }
            i += 1;
        }

        pick_ending(lf, crlf, cr)
    }
}

/// 根据各类换行符的计数选出多数行尾风格；没有换行符或平局时偏向 `LF`。
fn pick_ending(lf: usize, crlf: usize, cr: usize) -> LineEnding {
    if crlf > lf && crlf >= cr {
        LineEnding::CrLf
    } else if cr > lf && cr > crlf {
        LineEnding::Cr
    } else {
        LineEnding::Lf
    }
}
