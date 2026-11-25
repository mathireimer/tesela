//! Laying the tree out as nested rectangles and painting them
//! (docs/MECHANICS.md, "Layout" and "Shading").

use crate::colors::{self, Mapping, MappingContext, Painted};
use crate::tree::{Node, Tree, NONE};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct R {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl R {
    pub fn contains(&self, px: f64, py: f64) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
    /// Pixel bounds as the original rounds them: floor(v + 0.5).
    pub fn pixels(&self) -> (i64, i64, i64, i64) {
        let r = |v: f64| (v + 0.5).floor() as i64;
        (r(self.x), r(self.y), r(self.x + self.w), r(self.y + self.h))
    }
    fn visible(&self) -> bool {
        let (x0, y0, x1, y1) = self.pixels();
        x1 - x0 > 0 && y1 - y0 > 0
    }
    /// Split off `ratio` of the longer side for the first item: the right
    /// part when wider than tall, else the bottom part
    /// (TreeLayoutBuilder layoutItemTree 0x100005b10, NSMaxXEdge/NSMinYEdge).
    fn split(&self, ratio: f64) -> (R, R) {
        if self.w > self.h {
            let fw = self.w * ratio;
            (R { x: self.x + self.w - fw, y: self.y, w: fw, h: self.h }, R { x: self.x, y: self.y, w: self.w - fw, h: self.h })
        } else {
            let fh = self.h * ratio;
            (R { x: self.x, y: self.y + self.h - fh, w: self.w, h: fh }, R { x: self.x, y: self.y, w: self.w, h: self.h - fh })
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DrawItems {
    Files,
    PackagesAndFiles,
    Folders,
}

pub const DRAW_ITEMS: &[(DrawItems, &str)] =
    &[(DrawItems::Files, "Archivos"), (DrawItems::PackagesAndFiles, "Paquetes y archivos"), (DrawItems::Folders, "Paquetes y carpetas")];

#[derive(Clone, Debug)]
pub struct Settings {
    pub mapping: Mapping,
    pub palette: usize,
    pub gradient: f32,
    pub draw_items: DrawItems,
    /// None = unlimited.
    pub display_depth: Option<u32>,
    pub show_entire_volume: bool,
}

/// What one drawn block stands for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Block {
    /// A file, or a folder or package drawn as one block.
    Entry(u32),
    /// All files directly inside this folder, drawn as one block.
    Group(u32),
    MiscUsed,
    FreeSpace,
    FreedSpace,
}

#[derive(Clone, Copy)]
enum Item<'a> {
    Node(&'a Node),
    Entry(u32),
    Group(u32),
    Contents(u32),
    Misc(u64),
    Free(u64),
    Freed(u64),
    MiscAndFreed,
    Volume,
    ScanAndMisc,
}

/// Where we are while walking down: folder, its level and top folder.
#[derive(Clone, Copy)]
struct Place {
    folder: u32,
    depth: u32,
    top: u32,
}

pub struct Walker<'a> {
    pub tree: &'a Tree,
    pub visible: u32,
    pub s: &'a Settings,
}

pub enum Visit {
    Leaf(Block, R, Option<(u32, u32, u32)>),
    /// A folder whose contents are being laid out in this rectangle.
    Folder(u32, R),
}

impl<'a> Walker<'a> {
    fn volume_mode(&self) -> bool {
        self.s.show_entire_volume && self.visible == crate::tree::ROOT && self.tree.info.volume_size > 0
    }

    fn misc_used(&self) -> u64 {
        let i = &self.tree.info;
        i.volume_size.saturating_sub(i.free_space).saturating_sub(self.tree.entries[0].size).saturating_sub(i.freed_space)
    }

    fn size_of(&self, it: Item) -> u64 {
        let e = &self.tree.entries;
        match it {
            Item::Node(n) => n.size(e),
            Item::Entry(i) | Item::Contents(i) => e[i as usize].size,
            Item::Group(i) => e[i as usize].files_size,
            Item::Misc(s) | Item::Free(s) | Item::Freed(s) => s,
            Item::MiscAndFreed => self.misc_used() + self.tree.info.freed_space,
            Item::Volume => e[0].size + self.misc_used() + self.tree.info.freed_space + self.tree.info.free_space,
            Item::ScanAndMisc => e[0].size + self.misc_used() + self.tree.info.freed_space,
        }
    }

    fn draws_as_block(&self, id: u32, depth: u32) -> bool {
        let e = &self.tree.entries[id as usize];
        if !e.is_dir {
            return true;
        }
        if e.is_package && self.s.draw_items != DrawItems::Files {
            return true;
        }
        if let Some(limit) = self.s.display_depth {
            if depth >= limit {
                return true;
            }
        }
        false
    }

    pub fn root_rect_walk(&self, bounds: R, f: &mut dyn FnMut(&Visit) -> bool) {
        let start = if self.volume_mode() { Item::Volume } else { Item::Contents(self.visible) };
        let place = Place { folder: self.visible, depth: 0, top: NONE };
        if (self.visible != crate::tree::ROOT || !self.volume_mode()) && !f(&Visit::Folder(self.visible, bounds)) {
            return;
        }
        self.walk(start, bounds, place, f);
    }

    /// Walk the layout. `f` returns false to skip descending.
    fn walk(&self, it: Item, r: R, p: Place, f: &mut dyn FnMut(&Visit) -> bool) {
        if !r.visible() {
            return;
        }
        let tree = self.tree;
        match it {
            Item::Volume => {
                let a = Item::ScanAndMisc;
                let b = Item::Free(tree.info.free_space);
                self.pair(b, a, r, p, f);
            }
            Item::ScanAndMisc => {
                let a = Item::Contents(crate::tree::ROOT);
                let b = Item::MiscAndFreed;
                // The scanned folder itself is announced so the path can be drawn.
                self.pair_with(b, a, r, p, f, true);
            }
            Item::Misc(_) => {
                f(&Visit::Leaf(Block::MiscUsed, r, None));
            }
            Item::Free(_) => {
                f(&Visit::Leaf(Block::FreeSpace, r, None));
            }
            Item::Freed(_) => {
                f(&Visit::Leaf(Block::FreedSpace, r, None));
            }
            Item::MiscAndFreed => {
                let a = Item::Freed(tree.info.freed_space);
                let b = Item::Misc(self.misc_used());
                self.pair(a, b, r, p, f);
            }
            Item::Node(n) => match n {
                Node::Leaf(i) => self.walk(Item::Entry(*i), r, p, f),
                Node::Pair(a, b, _) => self.pair(Item::Node(a), Item::Node(b), r, p, f),
            },
            Item::Entry(id) => {
                let e = &tree.entries[id as usize];
                if !e.is_dir {
                    f(&Visit::Leaf(Block::Entry(id), r, Some((p.folder, p.depth, p.top))));
                    return;
                }
                let depth = p.depth + 1;
                let top = if p.top == NONE { id } else { p.top };
                if self.draws_as_block(id, depth) {
                    f(&Visit::Leaf(Block::Entry(id), r, Some((p.folder, p.depth, top))));
                    return;
                }
                if !f(&Visit::Folder(id, r)) {
                    return;
                }
                self.walk(Item::Contents(id), r, Place { folder: id, depth, top }, f);
            }
            Item::Group(id) => {
                f(&Visit::Leaf(Block::Group(id), r, Some((id, p.depth, p.top))));
            }
            Item::Contents(id) => {
                let e = &tree.entries[id as usize];
                let files: Option<Item> = if self.s.draw_items == DrawItems::Folders {
                    if e.files.is_some() {
                        Some(Item::Group(id))
                    } else {
                        None
                    }
                } else {
                    e.files.as_deref().map(Item::Node)
                };
                let dirs: Option<Item> = e.dirs.as_deref().map(Item::Node);
                match (files, dirs) {
                    (Some(a), Some(b)) => self.pair(a, b, r, p, f),
                    (Some(a), None) => self.walk(a, r, p, f),
                    (None, Some(b)) => self.walk(b, r, p, f),
                    (None, None) => {}
                }
            }
        }
    }

    fn pair(&self, a: Item, b: Item, r: R, p: Place, f: &mut dyn FnMut(&Visit) -> bool) {
        self.pair_with(a, b, r, p, f, false)
    }

    fn pair_with(&self, a: Item, b: Item, r: R, p: Place, f: &mut dyn FnMut(&Visit) -> bool, announce_second: bool) {
        let sa = self.size_of(a);
        let sb = self.size_of(b);
        let total = sa + sb;
        let ratio = if total == 0 { 0.5 } else { sa as f64 / total as f64 };
        let (ra, rb) = r.split(ratio);
        self.walk(a, ra, p, f);
        if announce_second && rb.visible() && !f(&Visit::Folder(crate::tree::ROOT, rb)) {
            return;
        }
        self.walk(b, rb, p, f);
    }
}

pub struct Rendered {
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
}

/// Free, used and freed space are flat fills (drawBasicFilledRect:intColor:)
/// in system colours set by TreeDrawer initWithScanTree:treeDrawerSettings:
/// 0x1000220c8: blackColor, darkGrayColor (1/3 white) and grayColor (1/2
/// white), channels × 255 truncated (intValueForColor: 0x100017174).
const FREE_COLOR: [u8; 3] = [0, 0, 0];
const USED_COLOR: [u8; 3] = [85, 85, 85];
const FREED_COLOR: [u8; 3] = [127, 127, 127];

pub fn painted_for<'t>(tree: &'t Tree, block: Block, place: Option<(u32, u32, u32)>) -> Option<Painted<'t>> {
    let (folder, depth, top) = place?;
    let entry_id = match block {
        Block::Entry(i) => i,
        Block::Group(i) => i,
        _ => return None,
    };
    Some(Painted { id: entry_id, entry: &tree.entries[entry_id as usize], folder, depth, top_folder: top })
}

/// Paint the whole map into an RGBA buffer of w x h pixels.
pub fn render(tree: &Tree, visible: u32, s: &Settings, w: usize, h: usize) -> Rendered {
    let mut rgba = vec![0u8; w * h * 4];
    for px in rgba.as_chunks_mut::<4>().0 {
        px[3] = 255;
    }
    let cols = colors::colors_for(s.mapping, s.palette);
    let table = colors::gradient_table(cols, s.gradient);
    let ctx: MappingContext = colors::context_for(tree, visible, s.mapping);
    let n = cols.len();
    let walker = Walker { tree, visible, s };
    let bounds = R { x: 0.0, y: 0.0, w: w as f64, h: h as f64 };
    walker.root_rect_walk(bounds, &mut |v| {
        if let Visit::Leaf(block, r, place) = v {
            let flat = match block {
                Block::MiscUsed => Some(USED_COLOR),
                Block::FreeSpace => Some(FREE_COLOR),
                Block::FreedSpace => Some(FREED_COLOR),
                _ => None,
            };
            if let Some(c) = flat {
                fill_rect(&mut rgba, w, h, *r, c);
                return true;
            }
            let shades = {
                let p = painted_for(tree, *block, *place).unwrap();
                &table[colors::color_index(tree, &p, s.mapping, &ctx, n)]
            };
            shade_rect(&mut rgba, w, h, *r, shades);
        }
        true
    });
    Rendered { w, h, rgba }
}

/// One flat colour, same pixel rounding as the shaded fill.
fn fill_rect(buf: &mut [u8], bw: usize, bh: usize, r: R, c: [u8; 3]) {
    let (x0, y0, x1, y1) = r.pixels();
    for py in y0.max(0)..y1.min(bh as i64) {
        for px in x0.max(0)..x1.min(bw as i64) {
            let o = (py as usize * bw + px as usize) * 4;
            buf[o..o + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
}

/// Fill one rectangle with the two-triangle shading of
/// GradientRectangleDrawer drawGradientFilledRect (0x1000172f0):
/// the lower-left triangle darkens downwards, the upper-right triangle
/// darkens to the right, so light seems to come from the top-left.
fn shade_rect(buf: &mut [u8], bw: usize, bh: usize, r: R, shades: &[[u8; 3]; 256]) {
    let (x0, y0, x1, y1) = r.pixels();
    let w = x1 - x0;
    let h = y1 - y0;
    if w <= 0 || h <= 0 {
        return;
    }
    for j in 0..h {
        let py = y0 + j;
        if py < 0 || py >= bh as i64 {
            continue;
        }
        // Row index counted from the bottom, as the original does.
        let row = h - 1 - j;
        let row_idx = (((row as f64 + 0.5) * 256.0 / h as f64) as i64).clamp(0, 255) as usize;
        let row_base = py as usize * bw;
        for i in 0..w {
            let px = x0 + i;
            if px < 0 || px >= bw as i64 {
                continue;
            }
            let col_height = h - ((w - 1 - i) * h) / w;
            let idx = if j < col_height { ((1.0 - (i as f64 + 0.5) / w as f64) * 256.0) as i64 } else { row_idx as i64 };
            let c = shades[idx.clamp(0, 255) as usize];
            let o = (row_base + px as usize) * 4;
            buf[o] = c[0];
            buf[o + 1] = c[1];
            buf[o + 2] = c[2];
            buf[o + 3] = 255;
        }
    }
}

/// The block under a point, and the folders it sits in (outermost first).
pub fn hit(tree: &Tree, visible: u32, s: &Settings, w: f64, h: f64, x: f64, y: f64) -> Option<(Block, R, Vec<(u32, R)>)> {
    let walker = Walker { tree, visible, s };
    let mut folders: Vec<(u32, R)> = Vec::new();
    let mut found: Option<(Block, R)> = None;
    walker.root_rect_walk(R { x: 0.0, y: 0.0, w, h }, &mut |v| match v {
        Visit::Folder(id, r) => {
            if found.is_none() && r.contains(x, y) {
                folders.push((*id, *r));
                true
            } else {
                false
            }
        }
        Visit::Leaf(b, r, _) => {
            if found.is_none() && r.contains(x, y) {
                found = Some((*b, *r));
            }
            true
        }
    });
    found.map(|(b, r)| (b, r, folders))
}

/// Rectangles of every folder on the way to `target` plus the target's own.
pub fn rects_on_path(tree: &Tree, visible: u32, s: &Settings, w: f64, h: f64, target: Block) -> Vec<(u32, R)> {
    let walker = Walker { tree, visible, s };
    let target_id = match target {
        Block::Entry(i) | Block::Group(i) => i,
        _ => return Vec::new(),
    };
    let mut out: Vec<(u32, R)> = Vec::new();
    let mut done = false;
    walker.root_rect_walk(R { x: 0.0, y: 0.0, w, h }, &mut |v| {
        if done {
            return false;
        }
        match v {
            Visit::Folder(id, r) => {
                if tree.is_ancestor(*id, target_id) {
                    out.push((*id, *r));
                    if *id == target_id && matches!(target, Block::Entry(_)) {
                        done = true;
                        return false;
                    }
                    true
                } else {
                    false
                }
            }
            Visit::Leaf(b, r, _) => {
                if *b == target {
                    out.push((target_id, *r));
                    done = true;
                }
                true
            }
        }
    });
    out
}

/// Rectangles of the blocks that match a search.
pub fn matches(tree: &Tree, visible: u32, s: &Settings, w: f64, h: f64, q: &crate::query::Query, now: f64, limit: usize) -> Vec<R> {
    let walker = Walker { tree, visible, s };
    let mut out = Vec::new();
    walker.root_rect_walk(R { x: 0.0, y: 0.0, w, h }, &mut |v| {
        if let Visit::Leaf(Block::Entry(i), r, _) = v {
            if out.len() < limit && q.matches(&tree.entries[*i as usize], now) {
                out.push(*r);
            }
        }
        out.len() < limit
    });
    out
}

/// Blocks large enough to carry a label (name and size), biggest first.
pub fn big_blocks(tree: &Tree, visible: u32, s: &Settings, w: f64, h: f64, min_w: f64, min_h: f64, limit: usize) -> Vec<(Block, R)> {
    let walker = Walker { tree, visible, s };
    let mut out: Vec<(Block, R)> = Vec::new();
    walker.root_rect_walk(R { x: 0.0, y: 0.0, w, h }, &mut |v| match v {
        // Folders smaller than a label can't hold one either.
        Visit::Folder(_, r) => r.w >= min_w && r.h >= min_h,
        Visit::Leaf(b, r, _) => {
            if r.w >= min_w && r.h >= min_h {
                out.push((*b, *r));
            }
            true
        }
    });
    out.sort_by(|a, b| (b.1.w * b.1.h).partial_cmp(&(a.1.w * a.1.h)).unwrap_or(std::cmp::Ordering::Equal));
    out.truncate(limit);
    out
}

/// Whether `target` is drawn as its own block in the current view.
pub fn block_is_drawn(tree: &Tree, visible: u32, s: &Settings, w: f64, h: f64, target: Block) -> bool {
    let id = match target {
        Block::Entry(i) | Block::Group(i) => i,
        _ => return false,
    };
    let walker = Walker { tree, visible, s };
    let mut found = false;
    walker.root_rect_walk(R { x: 0.0, y: 0.0, w, h }, &mut |v| {
        if found {
            return false;
        }
        match v {
            Visit::Folder(f, _) => tree.is_ancestor(*f, id),
            Visit::Leaf(b, _, _) => {
                if *b == target {
                    found = true;
                }
                true
            }
        }
    });
    found
}

/// Rectangles of the items in `ids`: a file's block, or the whole area of
/// a folder (its insides are not looked at).
pub fn rects_for(tree: &Tree, visible: u32, s: &Settings, w: f64, h: f64, ids: &std::collections::HashSet<u32>) -> Vec<R> {
    let walker = Walker { tree, visible, s };
    let mut out = Vec::new();
    walker.root_rect_walk(R { x: 0.0, y: 0.0, w, h }, &mut |v| match v {
        Visit::Folder(id, r) => {
            if *id != visible && ids.contains(id) {
                out.push(*r);
                false
            } else {
                true
            }
        }
        Visit::Leaf(Block::Entry(i), r, _) => {
            if ids.contains(i) {
                out.push(*r);
            }
            true
        }
        _ => true,
    });
    out
}
