use super::{Change, Comparison, GitError, Repository, reader};
use crate::remote::{Call, there};
use nimbeam_locale::t;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct DiffHit {
    pub file: u64,
    pub line: u64,
    pub at: u64,
}

pub(super) const PATCH_LIMIT: u64 = 1_000_000;

/// Finds an ASCII-lowercased needle in files, of which the first has the number `first`.
pub fn search_changes(
    folder: &str,
    c: &Comparison,
    needle: &str,
    first: u64,
    files: &[Change],
) -> Result<Vec<DiffHit>, GitError> {
    let here = || {
        let repo = reader(folder)?;
        let mut hits = Vec::new();
        for (k, file) in (first..).zip(files) {
            repo.search_change(c, file, k, needle, &mut hits)?
        }
        Ok(hits)
    };
    there(
        folder,
        || Call::Find(c.clone(), needle.into(), first, files.to_vec()),
        here,
    )?
}

impl Repository {
    /// The caller supplies an ASCII-lowercased needle and receives byte offsets.
    pub fn search_change(
        &self,
        c: &Comparison,
        file: &Change,
        k: u64,
        needle: &str,
        hits: &mut Vec<DiffHit>,
    ) -> Result<(), GitError> {
        if needle.is_empty() {
            return Ok(());
        }
        let root = self.at(c.root.clone());
        let args = file.arguments(c, false);
        let first = hits.len();
        let mut buf = Vec::new();
        let mut total = 0u64;
        let mut line = 0;
        let mut body = false;
        let status = root.stream(&args, "", |bytes| {
            total += bytes.len() as u64;
            let mut from = buf.len();
            buf.extend_from_slice(bytes);
            let mut start = 0;
            while let Some(i) = buf[from..].iter().position(|&b| b == b'\n') {
                let end = from + i;
                let row = &mut buf[start..end];
                body |= row.first() == Some(&b'@');
                if body && !row.is_empty() {
                    row.make_ascii_lowercase();
                    let text = String::from_utf8_lossy(row);
                    let skip = usize::from(!text.starts_with("@@") && !text.starts_with('\\'));
                    if let Some(content) = text.get(text.ceil_char_boundary(skip)..) {
                        for (at, _) in content.match_indices(needle) {
                            hits.push(DiffHit {
                                file: k,
                                line,
                                at: (at + skip) as u64,
                            });
                        }
                    }
                    line += 1;
                }
                start = end + 1;
                from = start;
            }
            buf.drain(..start);
            if buf.len() as u64 > PATCH_LIMIT {
                buf.make_ascii_lowercase();
                if String::from_utf8_lossy(&buf).contains(needle) {
                    hits.push(DiffHit {
                        file: k,
                        line,
                        at: 0,
                    });
                }
                buf.drain(..buf.len().saturating_sub(needle.len() + 3));
            }
            if total > PATCH_LIMIT && hits.len() > first {
                hits.truncate(first + 1);
                return false;
            }
            true
        })?;
        if let Some(s) = status
            && !(s.success() || file.extra && s.code() == Some(1))
        {
            return Err(GitError::new(t!(
                "Could not search {file}.",
                file = file.path
            )));
        }
        Ok(())
    }
}
