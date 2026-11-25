//! The scanned folder tree and how each folder's contents are balanced
//! into a binary tree for the map layout (see docs/MECHANICS.md, "Balancing").

use std::collections::{HashMap, HashSet};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const NONE: u32 = u32::MAX;

/// One node of a folder's balanced layout tree.
#[derive(Clone, Debug)]
pub enum Node {
    /// A file, or a sub-folder.
    Leaf(u32),
    /// Two halves; `first` is the smaller one and is placed at the
    /// right (wide area) or bottom (tall area).
    Pair(Box<Node>, Box<Node>, u64),
}

impl Node {
    pub fn size(&self, entries: &[Entry]) -> u64 {
        match self {
            Node::Leaf(i) => entries[*i as usize].size,
            Node::Pair(_, _, s) => *s,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub size: u64,
    pub parent: u32,
    pub is_dir: bool,
    pub is_package: bool,
    pub hard_linked: bool,
    pub created: f64,
    pub modified: f64,
    pub accessed: f64,
    /// Folders only: balanced tree of the files directly inside.
    pub files: Option<Box<Node>>,
    /// Folders only: balanced tree of the sub-folders.
    pub dirs: Option<Box<Node>>,
    /// Folders only: total size of the files directly inside.
    pub files_size: u64,
    /// Folders only: number of files below (recursive).
    pub num_files: u64,
    pub removed: bool,
}

impl Entry {
    fn new(name: String, parent: u32, is_dir: bool) -> Self {
        Entry {
            name,
            size: 0,
            parent,
            is_dir,
            is_package: false,
            hard_linked: false,
            created: 0.0,
            modified: 0.0,
            accessed: 0.0,
            files: None,
            dirs: None,
            files_size: 0,
            num_files: 0,
            removed: false,
        }
    }

    pub fn extension(&self) -> String {
        match self.name.rfind('.') {
            Some(p) if p > 0 && p + 1 < self.name.len() => self.name[p + 1..].to_lowercase(),
            _ => String::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ScanInfo {
    pub root_path: PathBuf,
    pub scan_time: f64,
    pub physical: bool,
    pub volume_name: String,
    pub volume_size: u64,
    pub free_space: u64,
    pub freed_space: u64,
    pub deleted_files: u64,
    pub demo: bool,
    /// Folders left out because they stopped responding during the scan.
    pub skipped: Vec<PathBuf>,
    /// Device of the scanned folder (0 when unknown).
    pub dev: u64,
}

pub struct Tree {
    pub entries: Vec<Entry>,
    /// Children of each folder, kept so a folder can be re-balanced.
    pub children: Vec<Vec<u32>>,
    pub info: ScanInfo,
    /// Change class of each entry against an earlier scan, once compared.
    pub change: Option<Vec<u8>>,
}

pub const ROOT: u32 = 0;

const PACKAGE_EXTENSIONS: &[&str] = &[
    "app",
    "bundle",
    "framework",
    "plugin",
    "kext",
    "pkg",
    "mpkg",
    "photoslibrary",
    "xcodeproj",
    "xcworkspace",
    "playground",
    "rtfd",
    "pages",
    "numbers",
    "key",
    "logicx",
    "band",
    "fcpbundle",
    "imovielibrary",
    "musiclibrary",
    "tvlibrary",
    "lrlibrary",
    "scptd",
    "prefpane",
    "qlgenerator",
    "mdimporter",
    "saver",
    "wdgt",
    "appex",
    "xpc",
    "dsym",
    "docset",
    "sparsebundle",
    "photolibrary",
    "aplibrary",
    "theater",
    "lproj-bundle",
];

pub struct Progress {
    pub folders: AtomicU64,
    pub files: AtomicU64,
    pub cancel: AtomicBool,
    pub current: Mutex<String>,
    /// Bytes found so far.
    pub bytes: AtomicU64,
    /// Estimated share of the scan already done (an f64 stored as bits).
    done_bits: AtomicU64,
    /// The folder being read and since when, while it takes long.
    waiting: Mutex<Option<(String, Instant)>>,
    /// Set by the window: give up on the folder that stopped responding.
    pub skip: AtomicBool,
    /// Set by the window: keep waiting for it (ask again after a new wait).
    pub keep_waiting: AtomicBool,
    /// Whether to publish partial trees for the live map.
    pub live: AtomicBool,
    /// The latest partial tree, taken by the window.
    pub partial: Mutex<Option<Tree>>,
}

/// How long a folder may take before the person is asked to skip it.
pub const STUCK_AFTER: Duration = Duration::from_secs(10);

impl Progress {
    pub fn new() -> Arc<Self> {
        Arc::new(Progress {
            folders: AtomicU64::new(0),
            files: AtomicU64::new(0),
            cancel: AtomicBool::new(false),
            current: Mutex::new(String::new()),
            bytes: AtomicU64::new(0),
            done_bits: AtomicU64::new(0f64.to_bits()),
            waiting: Mutex::new(None),
            skip: AtomicBool::new(false),
            keep_waiting: AtomicBool::new(false),
            live: AtomicBool::new(false),
            partial: Mutex::new(None),
        })
    }

    /// The folder that has not answered for at least STUCK_AFTER, and for
    /// how many seconds.
    pub fn stuck(&self) -> Option<(String, u64)> {
        let w = self.waiting.lock().ok()?;
        let (path, since) = w.as_ref()?;
        let e = since.elapsed();
        (e >= STUCK_AFTER).then(|| (path.clone(), e.as_secs()))
    }

    /// 0.0 ..= 1.0. Each folder owns a share of its parent's share, split
    /// evenly between its sub-folders; a folder with no sub-folders adds its
    /// whole share when read. So the bar only moves forward and ends at 100 %.
    pub fn fraction(&self) -> f64 {
        f64::from_bits(self.done_bits.load(Ordering::Relaxed)).clamp(0.0, 1.0)
    }

    fn add_done(&self, w: f64) {
        let cur = f64::from_bits(self.done_bits.load(Ordering::Relaxed));
        self.done_bits.store((cur + w).to_bits(), Ordering::Relaxed);
    }
}

fn time_of(t: std::io::Result<std::time::SystemTime>) -> f64 {
    t.ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

fn now_secs() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

pub fn volume_stats(path: &Path) -> (u64, u64) {
    use std::ffi::CString;
    let c = match CString::new(path.as_os_str().to_string_lossy().as_bytes()) {
        Ok(c) => c,
        Err(_) => return (0, 0),
    };
    unsafe {
        let mut s: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(c.as_ptr(), &mut s) == 0 {
            let frsize = s.f_frsize as u64;
            (s.f_blocks as u64 * frsize, s.f_bavail as u64 * frsize)
        } else {
            (0, 0)
        }
    }
}

/// Scan a folder on disk. Returns None when cancelled.
pub fn scan(root: &Path, physical: bool, progress: &Progress) -> Option<Tree> {
    scan_with(root, physical, progress, list_folder, worker_count())
}

/// Folders read at the same time: one per core, between 2 and 8.
fn worker_count() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(2, 8)
}

/// Reads one folder's listing (swapped out in tests).
pub type Lister = fn(&Path) -> Option<Vec<Listed>>;

struct Job {
    id: u32,
    path: PathBuf,
}

struct Done {
    id: u32,
    listing: Option<Vec<Listed>>,
}

/// Several helper threads read folders; this thread builds the tree from
/// their answers, so ids stay "parent before child". A folder that does not
/// answer for 10 s is offered for skipping; the others carry on meanwhile.
pub fn scan_with(root: &Path, physical: bool, progress: &Progress, lister: Lister, workers: usize) -> Option<Tree> {
    let root_meta = std::fs::symlink_metadata(root).ok()?;
    let root_dev = root_meta.dev();
    let mut entries: Vec<Entry> = Vec::new();
    let mut children: Vec<Vec<u32>> = Vec::new();
    let root_name = root.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| root.to_string_lossy().to_string());
    let mut r = Entry::new(root_name, NONE, true);
    r.created = time_of(root_meta.created());
    r.modified = time_of(root_meta.modified());
    r.accessed = time_of(root_meta.accessed());
    entries.push(r);
    children.push(Vec::new());
    let mut seen_links: HashSet<(u64, u64)> = HashSet::new();
    let mut skipped: Vec<PathBuf> = Vec::new();
    let (vol_size, free) = volume_stats(root);
    let info = |skipped: Vec<PathBuf>| ScanInfo {
        root_path: root.to_path_buf(),
        scan_time: now_secs(),
        physical,
        volume_name: volume_name_for(root),
        volume_size: vol_size,
        free_space: free,
        freed_space: 0,
        deleted_files: 0,
        demo: false,
        skipped,
        dev: root_dev,
    };

    let (job_tx, job_rx) = channel::<Job>();
    let job_rx = Arc::new(Mutex::new(job_rx));
    let (done_tx, done_rx) = channel::<Done>();
    let spawn_worker = || {
        let rx = job_rx.clone();
        let tx = done_tx.clone();
        std::thread::spawn(move || loop {
            let job = match rx.lock() {
                Ok(r) => r.recv(),
                Err(_) => return,
            };
            let Ok(job) = job else { return };
            let listing = lister(&job.path);
            if tx.send(Done { id: job.id, listing }).is_err() {
                return;
            }
        });
    };
    for _ in 0..workers.max(1) {
        spawn_worker();
    }

    // Folders asked for and not answered: path, share of the bar, since when.
    let mut in_flight: HashMap<u32, (PathBuf, f64, Instant)> = HashMap::new();
    let mut given_up: HashSet<u32> = HashSet::new();
    let mut shown: Option<u32> = None;
    let mut last_publish = Instant::now();
    let _ = job_tx.send(Job { id: ROOT, path: root.to_path_buf() });
    in_flight.insert(ROOT, (root.to_path_buf(), 1.0, Instant::now()));

    while !in_flight.is_empty() {
        if progress.cancel.load(Ordering::Relaxed) {
            return None;
        }
        let first = match done_rx.recv_timeout(Duration::from_millis(100)) {
            Ok(d) => Some(d),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        // Take every answer already waiting.
        let mut batch: Vec<Done> = first.into_iter().collect();
        while let Ok(d) = done_rx.try_recv() {
            batch.push(d);
        }
        for d in batch {
            if given_up.remove(&d.id) {
                continue;
            }
            let Some((dir_path, weight, _)) = in_flight.remove(&d.id) else { continue };
            if shown == Some(d.id) {
                shown = None;
                if let Ok(mut w) = progress.waiting.lock() {
                    *w = None;
                }
            }
            progress.folders.fetch_add(1, Ordering::Relaxed);
            if let Ok(mut cur) = progress.current.lock() {
                *cur = dir_path.to_string_lossy().to_string();
            }
            let Some(listing) = d.listing else {
                progress.add_done(weight);
                continue;
            };
            let mut subdirs: Vec<(u32, PathBuf)> = Vec::new();
            for it in listing {
                if it.is_dir {
                    if it.dev != root_dev {
                        continue; // stay on the scanned volume
                    }
                    let mut e = Entry::new(it.name.clone(), d.id, true);
                    e.is_package = PACKAGE_EXTENSIONS.contains(&e.extension().as_str());
                    e.created = it.created;
                    e.modified = it.modified;
                    e.accessed = it.accessed;
                    let id = entries.len() as u32;
                    entries.push(e);
                    children.push(Vec::new());
                    children[d.id as usize].push(id);
                    subdirs.push((id, dir_path.join(&it.name)));
                } else {
                    if it.nlink > 1 && !seen_links.insert((it.dev, it.ino)) {
                        continue; // count each hard-linked file once
                    }
                    let e = file_entry(it, d.id, physical);
                    progress.bytes.fetch_add(e.size, Ordering::Relaxed);
                    let id = entries.len() as u32;
                    entries.push(e);
                    children.push(Vec::new());
                    children[d.id as usize].push(id);
                    progress.files.fetch_add(1, Ordering::Relaxed);
                }
            }
            if subdirs.is_empty() {
                progress.add_done(weight);
            } else {
                let share = weight / subdirs.len() as f64;
                for (id, path) in subdirs {
                    in_flight.insert(id, (path.clone(), share, Instant::now()));
                    let _ = job_tx.send(Job { id, path });
                }
            }
        }

        // The oldest unanswered folder: show it after a second, so the
        // window can ask about it once it has waited long enough.
        let oldest = in_flight.iter().min_by_key(|(_, (_, _, t))| *t).map(|(id, (p, _, t))| (*id, p.clone(), *t));
        if let Some((id, path, since)) = &oldest {
            if since.elapsed() >= Duration::from_secs(1) && shown != Some(*id) {
                // Only once all helpers could be busy with stuck folders is
                // one shown; a single slow folder among many is normal.
                shown = Some(*id);
                progress.skip.store(false, Ordering::Relaxed);
                progress.keep_waiting.store(false, Ordering::Relaxed);
                if let Ok(mut w) = progress.waiting.lock() {
                    *w = Some((path.to_string_lossy().to_string(), *since));
                }
            }
        }
        if let Some(id) = shown {
            if progress.skip.swap(false, Ordering::Relaxed) {
                if let Some((path, weight, _)) = in_flight.remove(&id) {
                    skipped.push(path);
                    progress.add_done(weight);
                    given_up.insert(id);
                    // The stuck helper is left behind; a fresh one replaces it.
                    spawn_worker();
                }
                shown = None;
                if let Ok(mut w) = progress.waiting.lock() {
                    *w = None;
                }
            } else if progress.keep_waiting.swap(false, Ordering::Relaxed) {
                if let Some(v) = in_flight.get_mut(&id) {
                    v.2 = Instant::now();
                    if let Ok(mut w) = progress.waiting.lock() {
                        *w = Some((v.0.to_string_lossy().to_string(), v.2));
                    }
                }
            }
        }

        // A copy of what is known so far, for the live map. Larger trees
        // are copied less often so the copying never dominates.
        let every = Duration::from_millis(300 + (entries.len() / 400) as u64);
        if progress.live.load(Ordering::Relaxed) && last_publish.elapsed() >= every && !in_flight.is_empty() {
            let mut t = Tree { entries: entries.clone(), children: children.clone(), info: info(Vec::new()), change: None };
            t.finish();
            if let Ok(mut p) = progress.partial.lock() {
                *p = Some(t);
            }
            last_publish = Instant::now();
        }
    }
    drop(job_tx);
    let mut tree = Tree { entries, children, info: info(skipped), change: None };
    tree.finish();
    Some(tree)
}

fn file_entry(it: Listed, parent: u32, physical: bool) -> Entry {
    let mut e = Entry::new(it.name, parent, false);
    e.size = if physical { it.blocks * 512 } else { it.len };
    e.hard_linked = it.nlink > 1;
    e.created = it.created;
    e.modified = it.modified;
    e.accessed = it.accessed;
    e
}

fn volume_name_for(root: &Path) -> String {
    let s = root.to_string_lossy();
    if let Some(rest) = s.strip_prefix("/Volumes/") {
        rest.split('/').next().unwrap_or("").to_string()
    } else {
        "Disco del sistema".to_string()
    }
}

impl Tree {
    /// Compute folder sizes bottom-up and balance every folder.
    pub fn finish(&mut self) {
        // Children always have larger ids than their parent, so a reverse
        // pass visits every child before its parent.
        for i in (0..self.entries.len()).rev() {
            if self.entries[i].is_dir {
                self.rebalance(i as u32);
            }
        }
    }

    /// Recompute one folder's size and balanced trees from its children.
    pub fn rebalance(&mut self, dir: u32) {
        let kids: Vec<u32> = self.children[dir as usize].iter().copied().filter(|k| !self.entries[*k as usize].removed).collect();
        let mut files: Vec<u32> = Vec::new();
        let mut dirs: Vec<u32> = Vec::new();
        let mut files_size = 0u64;
        let mut dirs_size = 0u64;
        let mut num_files = 0u64;
        for k in kids {
            let e = &self.entries[k as usize];
            if e.is_dir {
                dirs_size += e.size;
                num_files += e.num_files;
                dirs.push(k);
            } else {
                files_size += e.size;
                num_files += 1;
                files.push(k);
            }
        }
        let f = balance(&files, &self.entries);
        let d = balance(&dirs, &self.entries);
        let e = &mut self.entries[dir as usize];
        e.files = f.map(Box::new);
        e.dirs = d.map(Box::new);
        e.files_size = files_size;
        e.size = files_size + dirs_size;
        e.num_files = num_files;
    }

    /// After removing an item: refresh sizes of every ancestor.
    pub fn remove(&mut self, id: u32) -> u64 {
        let size = self.entries[id as usize].size;
        let files = if self.entries[id as usize].is_dir { self.entries[id as usize].num_files } else { 1 };
        self.entries[id as usize].removed = true;
        let mut p = self.entries[id as usize].parent;
        while p != NONE {
            self.rebalance(p);
            p = self.entries[p as usize].parent;
        }
        self.info.freed_space += size;
        self.info.deleted_files += files;
        size
    }

    pub fn path_of(&self, id: u32) -> PathBuf {
        let mut names = Vec::new();
        let mut cur = id;
        while cur != ROOT && cur != NONE {
            names.push(self.entries[cur as usize].name.clone());
            cur = self.entries[cur as usize].parent;
        }
        let mut p = self.info.root_path.clone();
        for n in names.iter().rev() {
            p.push(n);
        }
        p
    }

    /// Path relative to `from` (an ancestor), as "a/b/c".
    pub fn relative_path(&self, id: u32, from: u32) -> String {
        let mut names = Vec::new();
        let mut cur = id;
        while cur != from && cur != NONE {
            names.push(self.entries[cur as usize].name.as_str());
            cur = self.entries[cur as usize].parent;
        }
        names.reverse();
        names.join("/")
    }

    /// Ancestors from `top` down to `id` (both included).
    pub fn chain(&self, top: u32, id: u32) -> Vec<u32> {
        let mut v = Vec::new();
        let mut cur = id;
        while cur != NONE {
            v.push(cur);
            if cur == top {
                break;
            }
            cur = self.entries[cur as usize].parent;
        }
        v.reverse();
        v
    }

    pub fn is_ancestor(&self, anc: u32, id: u32) -> bool {
        let mut cur = id;
        while cur != NONE {
            if cur == anc {
                return true;
            }
            cur = self.entries[cur as usize].parent;
        }
        false
    }

    /// The `n` largest files below `top`, biggest first.
    pub fn largest_files(&self, top: u32, n: usize) -> Vec<u32> {
        use std::cmp::Reverse;
        use std::collections::BinaryHeap;
        let mut heap: BinaryHeap<Reverse<(u64, u32)>> = BinaryHeap::new();
        let mut stack = vec![top];
        while let Some(d) = stack.pop() {
            for &k in &self.children[d as usize] {
                let e = &self.entries[k as usize];
                if e.removed {
                    continue;
                }
                if e.is_dir {
                    stack.push(k);
                } else if heap.len() < n {
                    heap.push(Reverse((e.size, k)));
                } else if let Some(Reverse((smallest, _))) = heap.peek() {
                    if e.size > *smallest {
                        heap.pop();
                        heap.push(Reverse((e.size, k)));
                    }
                }
            }
        }
        let mut v: Vec<(u64, u32)> = heap.into_iter().map(|Reverse(x)| x).collect();
        v.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        v.into_iter().map(|(_, k)| k).collect()
    }

    /// Deepest folder level below `dir` (0 when it holds only files).
    pub fn max_depth(&self, dir: u32) -> u32 {
        let mut best = 0;
        for &k in &self.children[dir as usize] {
            let e = &self.entries[k as usize];
            if e.is_dir && !e.removed {
                best = best.max(1 + self.max_depth(k));
            }
        }
        best
    }

    /// A made-up folder tree, used for the screenshot check so no personal
    /// files are ever shown.
    pub fn demo() -> Tree {
        let mut seed: u64 = 0x2545F4914F6CDD1D;
        let mut rnd = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let mut entries = vec![Entry::new("Ejemplo".into(), NONE, true)];
        let mut children: Vec<Vec<u32>> = vec![Vec::new()];
        let exts = ["mp3", "jpg", "mov", "pdf", "txt", "zip", "png", "m4a", "doc", "dat"];
        let top = [("Música", 5, 2), ("Fotos", 4, 2), ("Películas", 2, 1), ("Documentos", 4, 2), ("Proyectos", 3, 3), ("Descargas", 1, 1)];
        let base_time = 1_600_000_000.0;
        fn add(entries: &mut Vec<Entry>, children: &mut Vec<Vec<u32>>, parent: u32, name: String, is_dir: bool) -> u32 {
            let id = entries.len() as u32;
            entries.push(Entry::new(name, parent, is_dir));
            children.push(Vec::new());
            children[parent as usize].push(id);
            id
        }
        for (ti, (name, subs, depth)) in top.iter().enumerate() {
            let d = add(&mut entries, &mut children, ROOT, name.to_string(), true);
            let mut queue = vec![(d, *depth)];
            while let Some((dir, lvl)) = queue.pop() {
                let nfiles = 6 + (rnd() % 30) as usize;
                for f in 0..nfiles {
                    let ext = exts[(ti * 3 + (rnd() % 4) as usize) % exts.len()];
                    let id = add(&mut entries, &mut children, dir, format!("archivo {} {}.{}", lvl, f + 1, ext), false);
                    let r = rnd();
                    let big = if r % 9 == 0 { 40 } else { 1 };
                    let e = &mut entries[id as usize];
                    e.size = ((r >> 8) % 4_000_000 + 20_000) * big;
                    e.modified = base_time + ((r >> 20) % 100_000_000) as f64;
                    e.created = e.modified - 1000.0;
                    e.accessed = e.modified + 1000.0;
                }
                if lvl > 0 {
                    for s in 0..(*subs).max(1) {
                        let sd = add(&mut entries, &mut children, dir, format!("{} {}", name, s + 1), true);
                        queue.push((sd, lvl - 1));
                    }
                }
            }
        }
        // Some build output, so the cleanup list has something to show.
        if let Some(proj) = children[ROOT as usize].iter().copied().find(|&k| entries[k as usize].name == "Proyectos") {
            let file = |entries: &mut Vec<Entry>, children: &mut Vec<Vec<u32>>, dir: u32, name: String, size: u64| {
                let id = add(entries, children, dir, name, false);
                let e = &mut entries[id as usize];
                e.size = size;
                e.modified = base_time + 90_000_000.0;
                e.created = e.modified;
                e.accessed = e.modified;
            };
            let web = add(&mut entries, &mut children, proj, "web".into(), true);
            file(&mut entries, &mut children, web, "package.json".into(), 2_000);
            let nm = add(&mut entries, &mut children, web, "node_modules".into(), true);
            for k in 0..40 {
                let r = rnd();
                file(&mut entries, &mut children, nm, format!("paquete-{}.js", k), (r >> 8) % 3_000_000 + 400_000);
            }
            let motor = add(&mut entries, &mut children, proj, "motor".into(), true);
            file(&mut entries, &mut children, motor, "Cargo.toml".into(), 900);
            let target = add(&mut entries, &mut children, motor, "target".into(), true);
            for k in 0..25 {
                let r = rnd();
                file(&mut entries, &mut children, target, format!("objeto-{}.rlib", k), (r >> 8) % 6_000_000 + 1_000_000);
            }
            let notas = add(&mut entries, &mut children, proj, "notas".into(), true);
            let plain = add(&mut entries, &mut children, notas, "target".into(), true);
            file(&mut entries, &mut children, plain, "objetivos.txt".into(), 40_000);
        }
        let mut t = Tree {
            entries,
            children,
            info: ScanInfo {
                root_path: PathBuf::from("/Ejemplo"),
                scan_time: base_time + 110_000_000.0,
                physical: true,
                volume_name: "Disco de ejemplo".into(),
                volume_size: 0,
                free_space: 0,
                freed_space: 0,
                deleted_files: 0,
                demo: true,
                skipped: Vec::new(),
                dev: 0,
            },
            change: None,
        };
        t.finish();
        t.info.volume_size = t.entries[0].size * 3;
        t.info.free_space = t.entries[0].size;
        t
    }
}

/// Combine items two at a time, always taking the two smallest, so the
/// result is a balanced binary tree (docs/MECHANICS.md, TreeBalancer
/// 0x100005808). The smaller of each pair becomes `first`.
pub fn balance(items: &[u32], entries: &[Entry]) -> Option<Node> {
    if items.is_empty() {
        return None;
    }
    let mut leaves: Vec<u32> = items.to_vec();
    leaves.sort_by_key(|i| entries[*i as usize].size);
    let mut li = 0usize;
    let mut pairs: std::collections::VecDeque<Node> = std::collections::VecDeque::new();
    let take = |li: &mut usize, pairs: &mut std::collections::VecDeque<Node>| -> Node {
        let leaf_size = leaves.get(*li).map(|i| entries[*i as usize].size);
        let pair_size = pairs.front().map(|n| n.size(entries));
        match (leaf_size, pair_size) {
            (Some(a), Some(b)) => {
                if a <= b {
                    *li += 1;
                    Node::Leaf(leaves[*li - 1])
                } else {
                    pairs.pop_front().unwrap()
                }
            }
            (Some(_), None) => {
                *li += 1;
                Node::Leaf(leaves[*li - 1])
            }
            (None, Some(_)) => pairs.pop_front().unwrap(),
            (None, None) => unreachable!(),
        }
    };
    let total = leaves.len();
    let mut remaining = total;
    while remaining > 1 {
        let a = take(&mut li, &mut pairs);
        let b = take(&mut li, &mut pairs);
        let s = a.size(entries) + b.size(entries);
        pairs.push_back(Node::Pair(Box::new(a), Box::new(b), s));
        remaining -= 1;
    }
    Some(take(&mut li, &mut pairs))
}

/// What the scan needs to know about one item in a folder.
pub struct Listed {
    pub name: String,
    pub is_dir: bool,
    dev: u64,
    ino: u64,
    nlink: u64,
    blocks: u64,
    len: u64,
    created: f64,
    modified: f64,
    accessed: f64,
}

pub fn list_folder(dir: &Path) -> Option<Vec<Listed>> {
    let rd = std::fs::read_dir(dir).ok()?;
    let mut out = Vec::new();
    for de in rd.flatten() {
        let Ok(meta) = de.metadata() else { continue };
        out.push(Listed {
            name: de.file_name().to_string_lossy().to_string(),
            is_dir: meta.file_type().is_dir(),
            dev: meta.dev(),
            ino: meta.ino(),
            nlink: meta.nlink(),
            blocks: meta.blocks(),
            len: meta.len(),
            created: time_of(meta.created()),
            modified: time_of(meta.modified()),
            accessed: time_of(meta.accessed()),
        });
    }
    Some(out)
}

impl Tree {
    /// The entry at `rel` (names below the scanned folder), if it is there.
    pub fn find_rel(&self, rel: &[String]) -> Option<u32> {
        let mut cur = ROOT;
        for name in rel {
            cur = self.children[cur as usize]
                .iter()
                .copied()
                .find(|&k| !self.entries[k as usize].removed && &self.entries[k as usize].name == name)?;
        }
        Some(cur)
    }

    fn rebalance_up(&mut self, mut dir: u32) {
        while dir != NONE {
            self.rebalance(dir);
            dir = self.entries[dir as usize].parent;
        }
    }

    /// Take an item out because it is gone from disk (not freed by the app).
    pub fn drop_entry(&mut self, id: u32) {
        if id == ROOT {
            return;
        }
        self.entries[id as usize].removed = true;
        let p = self.entries[id as usize].parent;
        self.rebalance_up(p);
    }

    /// Put a freshly scanned folder under `parent`; returns its new id.
    pub fn graft(&mut self, parent: u32, sub: Tree) -> u32 {
        let offset = self.entries.len() as u32;
        let n = sub.entries.len();
        for (i, mut e) in sub.entries.into_iter().enumerate() {
            e.parent = if i == 0 { parent } else { e.parent + offset };
            e.files = None;
            e.dirs = None;
            self.entries.push(e);
        }
        for kids in sub.children {
            self.children.push(kids.into_iter().map(|k| k + offset).collect());
        }
        self.children[parent as usize].push(offset);
        for i in (offset as usize..offset as usize + n).rev() {
            if self.entries[i].is_dir {
                self.rebalance(i as u32);
            }
        }
        self.rebalance_up(parent);
        offset
    }

    /// Bring one folder's direct contents in line with a fresh listing.
    /// Files are updated in place; returns the names of sub-folders that
    /// are new and still need a scan of their own.
    pub fn refresh_dir(&mut self, dir: u32, listing: Vec<Listed>) -> Vec<String> {
        let physical = self.info.physical;
        let mut by_name: HashMap<String, u32> = HashMap::new();
        for &k in &self.children[dir as usize] {
            let e = &self.entries[k as usize];
            if !e.removed {
                by_name.insert(e.name.clone(), k);
            }
        }
        let mut new_dirs = Vec::new();
        for it in listing {
            let existing = by_name.remove(&it.name);
            match existing {
                Some(k) if self.entries[k as usize].is_dir == it.is_dir => {
                    let e = &mut self.entries[k as usize];
                    if !it.is_dir {
                        e.size = if physical { it.blocks * 512 } else { it.len };
                    }
                    e.modified = it.modified;
                    e.accessed = it.accessed;
                }
                other => {
                    if let Some(k) = other {
                        self.entries[k as usize].removed = true;
                    }
                    if it.is_dir {
                        if self.info.dev == 0 || it.dev == self.info.dev {
                            new_dirs.push(it.name);
                        }
                    } else {
                        let e = file_entry(it, dir, physical);
                        let id = self.entries.len() as u32;
                        self.entries.push(e);
                        self.children.push(Vec::new());
                        self.children[dir as usize].push(id);
                    }
                }
            }
        }
        // What is left was not in the listing: gone from disk.
        for (_, k) in by_name {
            self.entries[k as usize].removed = true;
        }
        self.rebalance_up(dir);
        new_dirs
    }
}

#[cfg(test)]
mod scan_tests {
    use super::*;

    /// Lists normally, except a folder called "nube" never answers.
    fn frozen_cloud(dir: &Path) -> Option<Vec<Listed>> {
        if dir.file_name().map(|n| n == "nube").unwrap_or(false) {
            std::thread::sleep(Duration::from_secs(3600));
        }
        list_folder(dir)
    }

    #[test]
    fn skipping_a_frozen_folder_moves_on() {
        let dir = std::env::temp_dir().join("tesela-nube");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("nube")).unwrap();
        std::fs::create_dir_all(dir.join("otra/sub")).unwrap();
        std::fs::write(dir.join("otra/sub/a.bin"), vec![1u8; 5000]).unwrap();
        let progress = Progress::new();
        let p2 = progress.clone();
        // The person presses "Omitir carpeta" once it is shown.
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(200));
            if p2.waiting.lock().map(|w| w.is_some()).unwrap_or(false) {
                p2.skip.store(true, Ordering::Relaxed);
                return;
            }
        });
        let t0 = Instant::now();
        let t = scan_with(&dir, false, &progress, frozen_cloud, 2).unwrap();
        assert!(t0.elapsed() < Duration::from_secs(6));
        assert_eq!(t.info.skipped.len(), 1);
        assert_eq!(t.entries[0].size, 5000);
        assert!((progress.fraction() - 1.0).abs() < 1e-9);
    }

    #[test]
    fn parallel_scan_matches_files_on_disk() {
        let dir = std::env::temp_dir().join("tesela-paralelo");
        let _ = std::fs::remove_dir_all(&dir);
        let mut total = 0u64;
        for a in 0..6 {
            for b in 0..5 {
                let d = dir.join(format!("a{}/b{}", a, b));
                std::fs::create_dir_all(&d).unwrap();
                for f in 0..4 {
                    let n = 1000 + a * 100 + b * 10 + f;
                    std::fs::write(d.join(format!("f{}", f)), vec![0u8; n]).unwrap();
                    total += n as u64;
                }
            }
        }
        let t = scan_with(&dir, false, &Progress::new(), list_folder, 8).unwrap();
        assert_eq!(t.entries[0].size, total);
        assert_eq!(t.entries[0].num_files, 120);
        for (i, e) in t.entries.iter().enumerate().skip(1) {
            assert!((e.parent as usize) < i, "parent before child");
        }
    }

    #[test]
    fn refresh_and_graft_follow_the_disk() {
        let dir = std::env::temp_dir().join("tesela-refresco");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("x")).unwrap();
        std::fs::write(dir.join("x/a"), vec![0u8; 1000]).unwrap();
        std::fs::write(dir.join("x/b"), vec![0u8; 2000]).unwrap();
        let mut t = scan(&dir, false, &Progress::new()).unwrap();
        assert_eq!(t.entries[0].size, 3000);
        std::fs::remove_file(dir.join("x/a")).unwrap();
        std::fs::write(dir.join("x/b"), vec![0u8; 5000]).unwrap();
        std::fs::create_dir_all(dir.join("x/nueva")).unwrap();
        std::fs::write(dir.join("x/nueva/c"), vec![0u8; 700]).unwrap();
        let x = t.find_rel(&["x".to_string()]).unwrap();
        let new_dirs = t.refresh_dir(x, list_folder(&dir.join("x")).unwrap());
        assert_eq!(new_dirs, vec!["nueva".to_string()]);
        assert_eq!(t.entries[0].size, 5000);
        let sub = scan(&dir.join("x/nueva"), false, &Progress::new()).unwrap();
        t.graft(x, sub);
        assert_eq!(t.entries[0].size, 5700);
        let c = t.find_rel(&["x".into(), "nueva".into(), "c".into()]).unwrap();
        assert_eq!(t.relative_path(c, ROOT), "x/nueva/c");
    }
}
