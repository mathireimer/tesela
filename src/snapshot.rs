//! Snapshots: every scan is saved in a compact file so a later scan of the
//! same folder can say what grew, what is new and what disappeared.

use std::collections::HashMap;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use crate::tree::{Tree, NONE, ROOT};

const MAGIC: &[u8; 8] = b"MDSNAP01";
/// Snapshots kept per folder; the oldest are removed past this.
const KEEP: usize = 20;

/// How an item changed since the snapshot (index into CHANGE_COLORS).
pub const NEW: u8 = 0;
pub const GREW: u8 = 1;
pub const SAME: u8 = 2;
pub const SHRANK: u8 = 3;

/// A saved scan: just names, sizes and the folder structure.
pub struct Snapshot {
    pub root: PathBuf,
    pub scan_time: f64,
    pub physical: bool,
    pub parent: Vec<u32>,
    pub name: Vec<String>,
    pub size: Vec<u64>,
    pub is_dir: Vec<bool>,
}

/// What the snapshot list shows, read from the file header only.
#[derive(Clone, Debug)]
pub struct SnapMeta {
    pub file: PathBuf,
    pub scan_time: f64,
    pub total: u64,
}

fn store_root() -> Option<PathBuf> {
    Some(crate::util::data_dir()?.join("instantaneas"))
}

/// One folder of snapshots per scanned path.
fn folder_for(root: &Path) -> Option<PathBuf> {
    let key = crate::colors::str_hash(&root.to_string_lossy());
    Some(store_root()?.join(format!("{:016x}", key)))
}

impl Snapshot {
    pub fn from_tree(t: &Tree) -> Snapshot {
        // Items below a removed one are left out too. Parents always have
        // smaller ids than their children, so one pass is enough.
        let n = t.entries.len();
        let mut new_id = vec![NONE; n];
        let mut s = Snapshot {
            root: t.info.root_path.clone(),
            scan_time: t.info.scan_time,
            physical: t.info.physical,
            parent: Vec::with_capacity(n),
            name: Vec::with_capacity(n),
            size: Vec::with_capacity(n),
            is_dir: Vec::with_capacity(n),
        };
        for (i, e) in t.entries.iter().enumerate() {
            if e.removed {
                continue;
            }
            let p = if i as u32 == ROOT {
                NONE
            } else {
                let p = new_id[e.parent as usize];
                if p == NONE {
                    continue;
                }
                p
            };
            new_id[i] = s.name.len() as u32;
            s.parent.push(p);
            s.name.push(e.name.clone());
            s.size.push(e.size);
            s.is_dir.push(e.is_dir);
        }
        s
    }

    pub fn total(&self) -> u64 {
        self.size.first().copied().unwrap_or(0)
    }

    pub fn write_to(&self, w: &mut impl Write) -> std::io::Result<()> {
        w.write_all(MAGIC)?;
        let root = self.root.to_string_lossy();
        w.write_all(&(root.len() as u32).to_le_bytes())?;
        w.write_all(root.as_bytes())?;
        w.write_all(&self.scan_time.to_le_bytes())?;
        w.write_all(&[self.physical as u8])?;
        w.write_all(&self.total().to_le_bytes())?;
        w.write_all(&(self.name.len() as u32).to_le_bytes())?;
        for i in 0..self.name.len() {
            w.write_all(&self.parent[i].to_le_bytes())?;
            w.write_all(&[self.is_dir[i] as u8])?;
            w.write_all(&self.size[i].to_le_bytes())?;
            let b = self.name[i].as_bytes();
            let len = b.len().min(u16::MAX as usize);
            w.write_all(&(len as u16).to_le_bytes())?;
            w.write_all(&b[..len])?;
        }
        Ok(())
    }

    pub fn read_from(r: &mut impl Read) -> std::io::Result<Snapshot> {
        let (root, scan_time, physical, _total) = read_header(r)?;
        let count = read_u32(r)? as usize;
        let mut s = Snapshot {
            root,
            scan_time,
            physical,
            parent: Vec::with_capacity(count),
            name: Vec::with_capacity(count),
            size: Vec::with_capacity(count),
            is_dir: Vec::with_capacity(count),
        };
        for _ in 0..count {
            s.parent.push(read_u32(r)?);
            let mut flag = [0u8; 1];
            r.read_exact(&mut flag)?;
            s.is_dir.push(flag[0] & 1 == 1);
            s.size.push(read_u64(r)?);
            let mut l = [0u8; 2];
            r.read_exact(&mut l)?;
            let mut b = vec![0u8; u16::from_le_bytes(l) as usize];
            r.read_exact(&mut b)?;
            s.name.push(String::from_utf8_lossy(&b).into_owned());
        }
        Ok(s)
    }

    pub fn load(file: &Path) -> Option<Snapshot> {
        let f = std::fs::File::open(file).ok()?;
        Snapshot::read_from(&mut BufReader::new(f)).ok()
    }
}

fn read_u32(r: &mut impl Read) -> std::io::Result<u32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}

fn read_u64(r: &mut impl Read) -> std::io::Result<u64> {
    let mut b = [0u8; 8];
    r.read_exact(&mut b)?;
    Ok(u64::from_le_bytes(b))
}

fn read_header(r: &mut impl Read) -> std::io::Result<(PathBuf, f64, bool, u64)> {
    let mut m = [0u8; 8];
    r.read_exact(&mut m)?;
    if &m != MAGIC {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "no es una instantánea"));
    }
    let len = read_u32(r)? as usize;
    let mut b = vec![0u8; len];
    r.read_exact(&mut b)?;
    let root = PathBuf::from(String::from_utf8_lossy(&b).into_owned());
    let scan_time = f64::from_le_bytes(read_u64(r)?.to_le_bytes());
    let mut p = [0u8; 1];
    r.read_exact(&mut p)?;
    let total = read_u64(r)?;
    Ok((root, scan_time, p[0] == 1, total))
}

/// Save a finished scan next to the earlier ones of the same folder.
pub fn save(t: &Tree) -> std::io::Result<()> {
    if t.info.demo {
        return Ok(());
    }
    let Some(dir) = folder_for(&t.info.root_path) else { return Ok(()) };
    std::fs::create_dir_all(&dir)?;
    let file = dir.join(format!("{}.snap", t.info.scan_time as u64));
    let tmp = dir.join(".escribiendo.tmp");
    {
        let mut w = BufWriter::new(std::fs::File::create(&tmp)?);
        Snapshot::from_tree(t).write_to(&mut w)?;
        w.flush()?;
    }
    std::fs::rename(&tmp, &file)?;
    // Drop the oldest ones.
    let list = list(&t.info.root_path);
    if list.len() > KEEP {
        for m in &list[KEEP..] {
            let _ = std::fs::remove_file(&m.file);
        }
    }
    Ok(())
}

/// Saved snapshots of `root`, newest first.
pub fn list(root: &Path) -> Vec<SnapMeta> {
    let Some(dir) = folder_for(root) else { return Vec::new() };
    let Ok(rd) = std::fs::read_dir(&dir) else { return Vec::new() };
    let mut out = Vec::new();
    for de in rd.flatten() {
        let p = de.path();
        if p.extension().map(|e| e != "snap").unwrap_or(true) {
            continue;
        }
        let Ok(f) = std::fs::File::open(&p) else { continue };
        if let Ok((r, scan_time, _, total)) = read_header(&mut BufReader::new(f)) {
            if r == root {
                out.push(SnapMeta { file: p, scan_time, total });
            }
        }
    }
    out.sort_by(|a, b| b.scan_time.partial_cmp(&a.scan_time).unwrap_or(std::cmp::Ordering::Equal));
    out
}

/// Something that was in the snapshot and is not there any more.
pub struct Gone {
    pub path: String,
    pub size: u64,
    pub is_dir: bool,
}

/// The comparison of the tree in memory with a snapshot.
pub struct Diff {
    pub base_time: f64,
    pub base_total: u64,
    pub now_total: u64,
    /// Change class per tree entry (NEW, GREW, SAME, SHRANK).
    pub class: Vec<u8>,
    /// Size change per tree entry (new items count their whole size).
    pub delta: Vec<i64>,
    pub new_files: u64,
    pub new_bytes: u64,
    pub gone_bytes: u64,
    pub gone_count: u64,
    /// The biggest things that disappeared (outermost item only).
    pub gone: Vec<Gone>,
    /// Files that are new or grew the most.
    pub grew_files: Vec<u32>,
    /// Folders whose growth is not explained by a single sub-folder.
    pub grew_dirs: Vec<u32>,
}

const LIST_LEN: usize = 30;

impl Diff {
    pub fn between(base: &Snapshot, t: &Tree) -> Diff {
        let n = t.entries.len();
        // (parent in snapshot, name) → snapshot index.
        let mut index: HashMap<(u32, &str), u32> = HashMap::with_capacity(base.name.len());
        for i in 0..base.name.len() {
            index.insert((base.parent[i], base.name[i].as_str()), i as u32);
        }
        let mut in_base = vec![NONE; n];
        let mut seen = vec![false; base.name.len()];
        let mut class = vec![SAME; n];
        let mut delta = vec![0i64; n];
        let (mut new_files, mut new_bytes) = (0u64, 0u64);
        // Items below a deleted one are gone too.
        let mut alive = vec![false; n];
        for (i, e) in t.entries.iter().enumerate() {
            alive[i] = !e.removed && (i as u32 == ROOT || alive[e.parent as usize]);
            if !alive[i] {
                continue;
            }
            let s = if i as u32 == ROOT {
                if base.name.is_empty() {
                    NONE
                } else {
                    0
                }
            } else {
                let ps = in_base[e.parent as usize];
                if ps == NONE {
                    NONE
                } else {
                    index.get(&(ps, e.name.as_str())).copied().unwrap_or(NONE)
                }
            };
            // A file that became a folder (or back) counts as new.
            let s = if s != NONE && base.is_dir[s as usize] != e.is_dir { NONE } else { s };
            in_base[i] = s;
            if s == NONE {
                class[i] = NEW;
                delta[i] = e.size as i64;
                // Count only the outermost new item.
                let parent_new = i as u32 != ROOT && in_base[e.parent as usize] == NONE;
                if !e.is_dir {
                    new_files += 1;
                }
                if !parent_new {
                    new_bytes += e.size;
                }
            } else {
                seen[s as usize] = true;
                let d = e.size as i64 - base.size[s as usize] as i64;
                delta[i] = d;
                // Changes under 1 % (and under 64 kB) read as "the same".
                let small = d.unsigned_abs() < 65_536 || d.unsigned_abs() * 100 < e.size.max(1);
                class[i] = if small {
                    SAME
                } else if d > 0 {
                    GREW
                } else {
                    SHRANK
                };
            }
        }
        // Gone: in the snapshot, not matched, with a matched parent.
        let mut gone: Vec<(u64, u32)> = Vec::new();
        let (mut gone_bytes, mut gone_count) = (0u64, 0u64);
        for i in 0..base.name.len() {
            if seen[i] || i == 0 {
                continue;
            }
            let p = base.parent[i];
            if p != NONE && seen[p as usize] {
                gone_bytes += base.size[i];
                gone_count += 1;
                gone.push((base.size[i], i as u32));
            }
        }
        gone.sort_by_key(|g| std::cmp::Reverse(g.0));
        gone.truncate(LIST_LEN);
        let gone = gone
            .into_iter()
            .map(|(size, i)| {
                let mut names = Vec::new();
                let mut cur = i;
                while cur != 0 && cur != NONE {
                    names.push(base.name[cur as usize].as_str());
                    cur = base.parent[cur as usize];
                }
                names.reverse();
                Gone { path: names.join("/"), size, is_dir: base.is_dir[i as usize] }
            })
            .collect();

        // Files that grew most.
        let mut files: Vec<u32> = (0..n as u32)
            .filter(|&i| {
                let e = &t.entries[i as usize];
                !e.is_dir && alive[i as usize] && delta[i as usize] > 0 && class[i as usize] != SAME
            })
            .collect();
        files.sort_by(|a, b| delta[*b as usize].cmp(&delta[*a as usize]));
        files.truncate(LIST_LEN);

        // Folders: skip one when a single sub-folder holds 80 % of its growth.
        let mut best_child = vec![0i64; n];
        for i in (1..n).rev() {
            let e = &t.entries[i];
            if !alive[i] || !e.is_dir {
                continue;
            }
            let p = e.parent as usize;
            best_child[p] = best_child[p].max(delta[i]);
        }
        let mut dirs: Vec<u32> = (0..n as u32)
            .filter(|&i| {
                let e = &t.entries[i as usize];
                let d = delta[i as usize];
                i != ROOT && e.is_dir && alive[i as usize] && d > 0 && class[i as usize] != SAME && best_child[i as usize] * 10 < d * 8
            })
            .collect();
        dirs.sort_by(|a, b| delta[*b as usize].cmp(&delta[*a as usize]));
        dirs.truncate(LIST_LEN);

        Diff {
            base_time: base.scan_time,
            base_total: base.total(),
            now_total: t.entries[0].size,
            class,
            delta,
            new_files,
            new_bytes,
            gone_bytes,
            gone_count,
            gone,
            grew_files: files,
            grew_dirs: dirs,
        }
    }
}

/// A made-up earlier scan of the demo folder: some files were smaller,
/// some did not exist yet, some were bigger, and a few were deleted since.
pub fn demo_base(t: &Tree) -> Snapshot {
    let mut s = Snapshot::from_tree(t);
    s.scan_time = t.info.scan_time - 30.0 * 86_400.0;
    let n = s.name.len();
    let mut file_no = 0usize;
    for i in 1..n {
        if s.is_dir[i] {
            continue;
        }
        file_no += 1;
        if file_no.is_multiple_of(11) {
            s.name[i] = format!("{} (antiguo)", s.name[i]); // now "new", and the old one "gone"
        } else if file_no.is_multiple_of(7) {
            s.size[i] /= 4; // grew since
        } else if file_no.is_multiple_of(13) {
            s.size[i] *= 3; // shrank since
        }
    }
    // Folder sizes again, bottom-up.
    for i in 0..n {
        if s.is_dir[i] {
            s.size[i] = 0;
        }
    }
    for i in (1..n).rev() {
        let p = s.parent[i] as usize;
        s.size[p] += s.size[i];
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_diff() {
        let t = Tree::demo();
        let s = Snapshot::from_tree(&t);
        let mut buf = Vec::new();
        s.write_to(&mut buf).unwrap();
        let back = Snapshot::read_from(&mut buf.as_slice()).unwrap();
        assert_eq!(back.name.len(), s.name.len());
        assert_eq!(back.total(), t.entries[0].size);
        // Same tree: nothing changed.
        let d = Diff::between(&back, &t);
        assert_eq!(d.new_files, 0);
        assert_eq!(d.gone_count, 0);
        assert!(d.class.iter().all(|&c| c == SAME));
        // The made-up earlier scan shows growth, new and gone files.
        let d = Diff::between(&demo_base(&t), &t);
        assert!(d.new_files > 0);
        assert!(d.gone_count > 0);
        assert!(!d.grew_files.is_empty());
        assert!(!d.grew_dirs.is_empty());
        assert_eq!(d.delta[0], t.entries[0].size as i64 - demo_base(&t).total() as i64);
    }
}
