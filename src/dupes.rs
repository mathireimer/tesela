//! Duplicate files: same length, then same first and last 64 kB, then the
//! same content (a 128-bit hash of the whole file). Runs on its own thread.

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::Hasher;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;

use crate::tree::Tree;

const EDGE: usize = 64 * 1024;

pub struct Progress {
    /// 0 comparing sizes, 1 reading starts and ends, 2 reading whole files.
    pub phase: AtomicU8,
    pub done: AtomicU64,
    pub total: AtomicU64,
    pub cancel: AtomicBool,
}

impl Progress {
    pub fn fraction(&self) -> f64 {
        let t = self.total.load(Ordering::Relaxed);
        if t == 0 {
            0.0
        } else {
            (self.done.load(Ordering::Relaxed) as f64 / t as f64).clamp(0.0, 1.0)
        }
    }
}

/// Copies of one file: same content, `len` bytes each.
#[derive(Clone, Debug)]
pub struct Group {
    pub len: u64,
    pub ids: Vec<u32>,
}

impl Group {
    /// Space freed by keeping one copy.
    pub fn wasted(&self) -> u64 {
        self.len * (self.ids.len() as u64).saturating_sub(1)
    }
}

pub struct Job {
    pub top: u32,
    pub progress: Arc<Progress>,
    pub handle: JoinHandle<Option<Vec<Group>>>,
}

/// Files below `top` of at least `min_size` (hard-linked ones are skipped:
/// their copies share the same space).
fn candidates(t: &Tree, top: u32, min_size: u64) -> Vec<(u32, PathBuf)> {
    let mut out = Vec::new();
    let mut stack = vec![top];
    while let Some(d) = stack.pop() {
        for &k in &t.children[d as usize] {
            let e = &t.entries[k as usize];
            if e.removed {
                continue;
            }
            if e.is_dir {
                stack.push(k);
            } else if e.size >= min_size && !e.hard_linked {
                out.push((k, t.path_of(k)));
            }
        }
    }
    out
}

pub fn start(t: &Tree, top: u32, min_size: u64) -> Job {
    let files = candidates(t, top, min_size);
    let progress = Arc::new(Progress {
        phase: AtomicU8::new(0),
        done: AtomicU64::new(0),
        total: AtomicU64::new(files.len() as u64),
        cancel: AtomicBool::new(false),
    });
    let p = progress.clone();
    let handle = std::thread::spawn(move || find(files, &p));
    Job { top, progress, handle }
}

/// Split each group by a key; groups left with one file are dropped.
fn split<K: std::hash::Hash + Eq>(
    groups: Vec<Vec<(u32, PathBuf)>>,
    p: &Progress,
    mut key: impl FnMut(&PathBuf) -> Option<K>,
) -> Option<Vec<Vec<(u32, PathBuf)>>> {
    let mut out = Vec::new();
    for g in groups {
        let mut by: HashMap<K, Vec<(u32, PathBuf)>> = HashMap::new();
        for (id, path) in g {
            if p.cancel.load(Ordering::Relaxed) {
                return None;
            }
            if let Some(k) = key(&path) {
                by.entry(k).or_default().push((id, path));
            }
        }
        out.extend(by.into_values().filter(|v| v.len() > 1));
    }
    Some(out)
}

/// Two hashers with different starting states: a 128-bit fingerprint.
struct Hash2(DefaultHasher, DefaultHasher);

impl Hash2 {
    fn new() -> Hash2 {
        let mut b = DefaultHasher::new();
        b.write(b"tesela");
        Hash2(DefaultHasher::new(), b)
    }
    fn write(&mut self, bytes: &[u8]) {
        self.0.write(bytes);
        self.1.write(bytes);
    }
    fn finish(&self) -> (u64, u64) {
        (self.0.finish(), self.1.finish())
    }
}

fn edges(path: &PathBuf, len: u64) -> Option<(u64, u64)> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut h = Hash2::new();
    let mut buf = vec![0u8; EDGE];
    let n = read_up_to(&mut f, &mut buf)?;
    h.write(&buf[..n]);
    if len > 2 * EDGE as u64 {
        f.seek(SeekFrom::End(-(EDGE as i64))).ok()?;
        let n = read_up_to(&mut f, &mut buf)?;
        h.write(&buf[..n]);
    }
    Some(h.finish())
}

fn whole(path: &PathBuf, p: &Progress) -> Option<(u64, u64)> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut h = Hash2::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        if p.cancel.load(Ordering::Relaxed) {
            return None;
        }
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        h.write(&buf[..n]);
        p.done.fetch_add(n as u64, Ordering::Relaxed);
    }
    Some(h.finish())
}

fn read_up_to(f: &mut std::fs::File, buf: &mut [u8]) -> Option<usize> {
    let mut got = 0;
    while got < buf.len() {
        let n = f.read(&mut buf[got..]).ok()?;
        if n == 0 {
            break;
        }
        got += n;
    }
    Some(got)
}

/// Groups of identical files, the ones that waste most first.
fn find(files: Vec<(u32, PathBuf)>, p: &Progress) -> Option<Vec<Group>> {
    // 1. Real length on disk (the tree may hold block sizes).
    let mut lens: HashMap<u32, u64> = HashMap::new();
    let all = vec![files];
    let by_len = split(all, p, |path| {
        p.done.fetch_add(1, Ordering::Relaxed);
        let len = std::fs::symlink_metadata(path).ok().filter(|m| m.is_file())?.len();
        (len > 0).then_some(len)
    })?;
    for g in &by_len {
        let len = std::fs::symlink_metadata(&g[0].1).map(|m| m.len()).unwrap_or(0);
        for (id, _) in g {
            lens.insert(*id, len);
        }
    }
    // 2. First and last 64 kB.
    p.phase.store(1, Ordering::Relaxed);
    p.done.store(0, Ordering::Relaxed);
    p.total.store(by_len.iter().map(|g| g.len() as u64).sum(), Ordering::Relaxed);
    let by_edges = split(by_len, p, |path| {
        p.done.fetch_add(1, Ordering::Relaxed);
        let len = std::fs::symlink_metadata(path).ok()?.len();
        edges(path, len).map(|h| (len, h))
    })?;
    // 3. Whole content (files up to 128 kB were read whole already).
    p.phase.store(2, Ordering::Relaxed);
    p.done.store(0, Ordering::Relaxed);
    let to_read: u64 =
        by_edges.iter().flat_map(|g| g.iter()).map(|(id, _)| lens.get(id).copied().unwrap_or(0)).filter(|&l| l > 2 * EDGE as u64).sum();
    p.total.store(to_read.max(1), Ordering::Relaxed);
    let by_content = split(by_edges, p, |path| {
        let len = std::fs::symlink_metadata(path).ok()?.len();
        if len <= 2 * EDGE as u64 {
            Some((0, 0))
        } else {
            whole(path, p)
        }
    })?;
    let mut groups: Vec<Group> = by_content
        .into_iter()
        .map(|g| {
            let len = lens.get(&g[0].0).copied().unwrap_or(0);
            let mut ids: Vec<u32> = g.into_iter().map(|(id, _)| id).collect();
            ids.sort();
            Group { len, ids }
        })
        .collect();
    groups.sort_by(|a, b| b.wasted().cmp(&a.wasted()).then(a.ids[0].cmp(&b.ids[0])));
    p.done.store(p.total.load(Ordering::Relaxed), Ordering::Relaxed);
    Some(groups)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree;

    #[test]
    fn finds_identical_files_only() {
        let dir = std::env::temp_dir().join("tesela-duplicados");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("a/b")).unwrap();
        let big: Vec<u8> = (0..400_000u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(dir.join("uno.bin"), &big).unwrap();
        std::fs::write(dir.join("a/copia.bin"), &big).unwrap();
        std::fs::write(dir.join("a/b/otra copia.bin"), &big).unwrap();
        // Same length, same start and end, different middle.
        let mut almost = big.clone();
        almost[200_000] ^= 0xFF;
        std::fs::write(dir.join("casi.bin"), &almost).unwrap();
        std::fs::write(dir.join("pequeño.txt"), b"hola").unwrap();
        let t = tree::scan(&dir, false, &tree::Progress::new()).unwrap();
        let job = start(&t, tree::ROOT, 1);
        let groups = job.handle.join().unwrap().unwrap();
        assert_eq!(groups.len(), 1, "{:?}", groups);
        assert_eq!(groups[0].ids.len(), 3);
        assert_eq!(groups[0].len, 400_000);
        assert_eq!(groups[0].wasted(), 800_000);
        let names: Vec<&str> = groups[0].ids.iter().map(|&i| t.entries[i as usize].name.as_str()).collect();
        assert!(!names.contains(&"casi.bin"));
    }
}
