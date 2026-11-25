//! Keeps the map in step with the disk: macOS reports changed folders
//! (FSEvents), a helper thread lists them again and the window applies
//! the result to the tree.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use crate::tree::{list_folder, Listed};

/// What the window should do with one changed folder.
pub enum Update {
    /// New listing of the folder at these names below the scanned one
    /// (None: the folder is gone).
    Listing(Vec<String>, Option<Vec<Listed>>),
    /// Too much changed to follow: scan this folder again.
    Rescan(Vec<String>),
}

/// FSEvents flags that mean "look at everything below".
const MUST_SCAN: u32 = 0x1 | 0x2 | 0x4 | 0x20;
/// Quiet time before changes are listed, so a burst is read once.
const SETTLE: Duration = Duration::from_millis(400);

pub struct Live {
    _watcher: Watcher,
    pub updates: Receiver<Update>,
}

/// Watch `root` and send updates for every folder that changes below it.
pub fn start(root: &Path) -> Option<Live> {
    let (ev_tx, ev_rx) = channel::<Vec<(PathBuf, u32)>>();
    let watcher = Watcher::new(root, ev_tx)?;
    let (up_tx, updates) = channel::<Update>();
    let roots: Vec<PathBuf> = {
        let mut v = vec![root.to_path_buf()];
        if let Ok(c) = std::fs::canonicalize(root) {
            if c != root {
                v.push(c);
            }
        }
        v
    };
    std::thread::spawn(move || updater(roots, ev_rx, up_tx));
    Some(Live { _watcher: watcher, updates })
}

/// Names below the scanned folder, trying each spelling of its path.
fn relative(roots: &[PathBuf], p: &Path) -> Option<Vec<String>> {
    roots
        .iter()
        .find_map(|r| p.strip_prefix(r).ok().map(|rel| rel.components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect()))
}

fn updater(roots: Vec<PathBuf>, events: Receiver<Vec<(PathBuf, u32)>>, out: Sender<Update>) {
    // Changed folder → whether everything below must be scanned.
    let mut pending: HashMap<PathBuf, bool> = HashMap::new();
    let mut last = Instant::now();
    loop {
        match events.recv_timeout(Duration::from_millis(100)) {
            Ok(batch) => {
                for (p, flags) in batch {
                    let deep = flags & MUST_SCAN != 0;
                    *pending.entry(p).or_insert(false) |= deep;
                }
                last = Instant::now();
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if pending.is_empty() || last.elapsed() < SETTLE {
            continue;
        }
        let mut list: Vec<(PathBuf, bool)> = pending.drain().collect();
        // Parents first, so new folders exist before their insides.
        list.sort_by_key(|(p, _)| p.components().count());
        for (p, deep) in list {
            let Some(rel) = relative(&roots, &p) else { continue };
            let u = if deep { Update::Rescan(rel) } else { Update::Listing(rel, list_folder(&p)) };
            if out.send(u).is_err() {
                return;
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod fsevents {
    use std::ffi::{c_void, CStr, CString};
    use std::os::raw::c_char;
    use std::path::{Path, PathBuf};
    use std::sync::mpsc::Sender;

    type Events = Sender<Vec<(PathBuf, u32)>>;
    type Callback = extern "C" fn(*const c_void, *mut c_void, usize, *mut c_void, *const u32, *const u64);

    #[repr(C)]
    struct Context {
        version: isize,
        info: *mut c_void,
        retain: *const c_void,
        release: *const c_void,
        copy_description: *const c_void,
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        static kCFTypeArrayCallBacks: [usize; 5];
        fn CFStringCreateWithCString(alloc: *const c_void, s: *const c_char, encoding: u32) -> *const c_void;
        fn CFArrayCreate(alloc: *const c_void, values: *const *const c_void, n: isize, cb: *const c_void) -> *const c_void;
        fn CFRelease(r: *const c_void);
    }

    #[link(name = "CoreServices", kind = "framework")]
    extern "C" {
        fn FSEventStreamCreate(
            alloc: *const c_void,
            cb: Callback,
            ctx: *const Context,
            paths: *const c_void,
            since: u64,
            latency: f64,
            flags: u32,
        ) -> *mut c_void;
        fn FSEventStreamSetDispatchQueue(stream: *mut c_void, queue: *mut c_void);
        fn FSEventStreamStart(stream: *mut c_void) -> u8;
        fn FSEventStreamStop(stream: *mut c_void);
        fn FSEventStreamInvalidate(stream: *mut c_void);
        fn FSEventStreamRelease(stream: *mut c_void);
    }

    extern "C" {
        fn dispatch_queue_create(label: *const c_char, attr: *const c_void) -> *mut c_void;
        fn dispatch_release(obj: *mut c_void);
        fn dispatch_sync_f(queue: *mut c_void, ctx: *mut c_void, work: extern "C" fn(*mut c_void));
    }

    extern "C" fn nothing(_: *mut c_void) {}

    const UTF8: u32 = 0x0800_0100;
    const SINCE_NOW: u64 = u64::MAX;
    const NO_DEFER: u32 = 0x2;

    extern "C" fn on_events(_s: *const c_void, info: *mut c_void, n: usize, paths: *mut c_void, flags: *const u32, _ids: *const u64) {
        // Called on our own serial queue only.
        let tx = unsafe { &*(info as *const Events) };
        let paths = paths as *const *const c_char;
        let mut v = Vec::with_capacity(n);
        for i in 0..n {
            let p = unsafe { CStr::from_ptr(*paths.add(i)) }.to_string_lossy().to_string();
            let f = unsafe { *flags.add(i) };
            let p = p.trim_end_matches('/');
            v.push((PathBuf::from(if p.is_empty() { "/" } else { p }), f));
        }
        let _ = tx.send(v);
    }

    pub struct Watcher {
        stream: *mut c_void,
        queue: *mut c_void,
        info: *mut Events,
    }

    // The stream is only touched again in Drop.
    unsafe impl Send for Watcher {}

    impl Watcher {
        pub fn new(root: &Path, tx: Events) -> Option<Watcher> {
            let c = CString::new(root.to_string_lossy().as_bytes()).ok()?;
            let label = CString::new("tesela.vigia").ok()?;
            let info = Box::into_raw(Box::new(tx));
            unsafe {
                let s = CFStringCreateWithCString(std::ptr::null(), c.as_ptr(), UTF8);
                if s.is_null() {
                    drop(Box::from_raw(info));
                    return None;
                }
                let arr = CFArrayCreate(std::ptr::null(), &s, 1, kCFTypeArrayCallBacks.as_ptr() as *const c_void);
                CFRelease(s);
                let ctx = Context {
                    version: 0,
                    info: info as *mut c_void,
                    retain: std::ptr::null(),
                    release: std::ptr::null(),
                    copy_description: std::ptr::null(),
                };
                let stream = FSEventStreamCreate(std::ptr::null(), on_events, &ctx, arr, SINCE_NOW, 0.5, NO_DEFER);
                CFRelease(arr);
                if stream.is_null() {
                    drop(Box::from_raw(info));
                    return None;
                }
                let queue = dispatch_queue_create(label.as_ptr(), std::ptr::null());
                FSEventStreamSetDispatchQueue(stream, queue);
                if FSEventStreamStart(stream) == 0 {
                    FSEventStreamInvalidate(stream);
                    FSEventStreamRelease(stream);
                    dispatch_release(queue);
                    drop(Box::from_raw(info));
                    return None;
                }
                Some(Watcher { stream, queue, info })
            }
        }
    }

    impl Drop for Watcher {
        fn drop(&mut self) {
            unsafe {
                FSEventStreamStop(self.stream);
                FSEventStreamInvalidate(self.stream);
                FSEventStreamRelease(self.stream);
                // A callback may already be queued: let it finish before
                // the sender it reads is freed.
                dispatch_sync_f(self.queue, std::ptr::null_mut(), nothing);
                dispatch_release(self.queue);
                drop(Box::from_raw(self.info));
            }
        }
    }
}

#[cfg(target_os = "macos")]
use fsevents::Watcher;

/// Other systems: no live updates (the map is refreshed with "Reescanear").
#[cfg(not(target_os = "macos"))]
struct Watcher;

#[cfg(not(target_os = "macos"))]
impl Watcher {
    fn new(_root: &Path, _tx: Sender<Vec<(PathBuf, u32)>>) -> Option<Watcher> {
        None
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn a_new_file_is_reported() {
        let dir = std::env::temp_dir().join("tesela-vigia");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let live = start(&dir).expect("watcher");
        std::thread::sleep(Duration::from_millis(300));
        std::fs::write(dir.join("sub/nuevo.txt"), b"hola").unwrap();
        let t = Instant::now();
        loop {
            match live.updates.recv_timeout(Duration::from_millis(200)) {
                Ok(Update::Listing(rel, Some(l))) => {
                    if rel == vec!["sub".to_string()] && l.iter().any(|i| i.name == "nuevo.txt") {
                        break;
                    }
                }
                Ok(_) => {}
                Err(_) => {}
            }
            assert!(t.elapsed() < Duration::from_secs(5), "no event within 5 s");
        }
    }
}
