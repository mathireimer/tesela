//! Forgotten files: big files nobody has opened or changed in a long time.

use crate::tree::Tree;

/// Sizes and ages the panel offers.
pub const MIN_SIZES: &[(u64, &str)] =
    &[(50 * 1024 * 1024, "50 MB"), (100 * 1024 * 1024, "100 MB"), (500 * 1024 * 1024, "500 MB"), (1024 * 1024 * 1024, "1 GB")];
pub const AGES: &[(u32, &str)] = &[(182, "6 meses"), (365, "1 año"), (730, "2 años"), (1825, "5 años")];

/// How many files the list keeps.
const LIMIT: usize = 300;

/// When a file was last used: the newer of last opened and last changed
/// (macOS does not always update "last opened", so a change counts too).
pub fn last_use(t: &Tree, id: u32) -> f64 {
    let e = &t.entries[id as usize];
    e.accessed.max(e.modified)
}

/// Files below `top` of at least `min_size` unused for `days`, biggest
/// first, and their total size (over all of them, not just the listed ones).
pub fn find(t: &Tree, top: u32, min_size: u64, days: u32, now: f64) -> (Vec<u32>, u64, usize) {
    let cutoff = now - days as f64 * 86_400.0;
    let mut out = Vec::new();
    let mut total = 0u64;
    let mut stack = vec![top];
    while let Some(d) = stack.pop() {
        for &k in &t.children[d as usize] {
            let e = &t.entries[k as usize];
            if e.removed {
                continue;
            }
            if e.is_dir {
                stack.push(k);
                continue;
            }
            let used = last_use(t, k);
            if e.size >= min_size && used > 0.0 && used < cutoff {
                total += e.size;
                out.push(k);
            }
        }
    }
    let count = out.len();
    out.sort_by(|a, b| t.entries[*b as usize].size.cmp(&t.entries[*a as usize].size));
    out.truncate(LIMIT);
    (out, total, count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_big_files_only() {
        let t = Tree::demo();
        let now = t.info.scan_time;
        let (list, total, count) = find(&t, crate::tree::ROOT, 50 * 1024 * 1024, 365, now);
        assert!(!list.is_empty());
        assert_eq!(count, list.len());
        assert_eq!(total, list.iter().map(|&i| t.entries[i as usize].size).sum::<u64>());
        for w in list.windows(2) {
            assert!(t.entries[w[0] as usize].size >= t.entries[w[1] as usize].size);
        }
        for &i in &list {
            assert!(last_use(&t, i) < now - 365.0 * 86_400.0);
        }
        // Nothing is older than "now minus 100 years ago".
        assert!(find(&t, crate::tree::ROOT, 1, 36_500, now).0.is_empty());
    }
}
