//! The window: welcome screen, scan progress, the map view with its
//! toolbar, status line and control panel.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread::JoinHandle;

use egui::{Color32, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2};

use crate::colors::{self, Mapping};
use crate::query::{self, Query};
use crate::snapshot::{self, Diff, SnapMeta, Snapshot};
use crate::theme;
use crate::tree::{self, Progress, Tree, ROOT};
use crate::util::{self, DeleteTargets, Prefs};
use crate::view::{self, Block, DrawItems, Settings, R};
use crate::{dupes, forgotten, junk, thumbs, watch};

/// Pixels the keyboard moves past the selected block (keyboardNavigationDelta).
const KEY_NAV_DELTA: f64 = 5.0;
/// Scroll needed to change the selection focus by one level: 6.5 wheel
/// units in the original (DirectoryView scrollWheel 0x10000395c); egui
/// reports points, about 10 per unit (estimated).
const SCROLL_STEP: f32 = 65.0;
/// Display-focus limits read at 0x10005aab0 (1), 0x10005aab4 (8) and
/// 0x10005aab8 (0xffff = unlimited).
const MIN_DISPLAY_DEPTH: u32 = 1;
const MAX_DISPLAY_DEPTH: u32 = 8;
const UNLIMITED_DEPTH: u32 = 0xffff;
/// Smallest block (in points) that gets a name-and-size label, and how many.
const LABEL_MIN_W: f32 = 84.0;
const LABEL_MIN_H: f32 = 38.0;
const LABEL_LIMIT: usize = 20;
/// Smallest block (in points) that gets a picture of the file.
const THUMB_MIN_W: f32 = 120.0;
const THUMB_MIN_H: f32 = 90.0;
/// How many files the "Más grandes" list shows.
const LARGEST_COUNT: usize = 50;
/// Width of the control panel's contents (panel 340 minus margins).
const PANEL_CONTENT_W: f32 = 316.0;
/// Smallest file the duplicate search looks at.
const DUP_SIZES: &[(u64, &str)] = &[(1 << 20, "1 MB"), (10 << 20, "10 MB"), (100 << 20, "100 MB")];
/// How many duplicate groups the list shows.
const DUP_SHOWN: usize = 100;

enum Screen {
    Welcome,
    Scanning { path: PathBuf, progress: Arc<Progress>, handle: Option<JoinHandle<Option<Tree>>> },
    View,
}

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Info,
    Display,
    Focus,
    Largest,
    Changes,
    Clean,
    Dupes,
    Forgotten,
    Cart,
    Compare,
}

/// The three parts of the side panel: looking at the folder, freeing
/// space, and how it changed. Each has one toolbar button.
struct Section {
    icon: theme::Icon,
    /// On the toolbar button.
    short: &'static str,
    /// At the top of the panel.
    title: &'static str,
    tabs: &'static [Tab],
}

const SECTIONS: [Section; 3] = [
    Section { icon: theme::Icon::Info, short: "Detalles", title: "Detalles", tabs: &[Tab::Info, Tab::Largest, Tab::Display, Tab::Focus] },
    Section {
        icon: theme::Icon::Clean,
        short: "Liberar",
        title: "Liberar espacio",
        tabs: &[Tab::Clean, Tab::Dupes, Tab::Forgotten, Tab::Cart],
    },
    Section { icon: theme::Icon::Clock, short: "Historial", title: "Historial", tabs: &[Tab::Changes, Tab::Compare] },
];

impl Tab {
    fn section(self) -> usize {
        match self {
            Tab::Info | Tab::Largest | Tab::Display | Tab::Focus => 0,
            Tab::Clean | Tab::Dupes | Tab::Forgotten | Tab::Cart => 1,
            Tab::Changes | Tab::Compare => 2,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Tab::Info => "Resumen",
            Tab::Largest => "Más grandes",
            Tab::Display => "Colores",
            Tab::Focus => "Enfoque",
            Tab::Clean => "Limpieza",
            Tab::Dupes => "Duplicados",
            Tab::Forgotten => "Olvidados",
            Tab::Cart => "Carrito",
            Tab::Changes => "Cambios",
            Tab::Compare => "Comparar",
        }
    }
}

/// Quick filters offered under the search box: label and the words added.
const SEARCH_CHIPS: &[(&str, &str)] = &[
    ("Vídeos", "tipo:video"),
    ("Imágenes", "tipo:imagen"),
    ("Audio", "tipo:audio"),
    ("Comprimidos", "tipo:comprimido"),
    ("Apps", "tipo:app"),
    ("Más de 100 MB", "tam:>100M"),
    ("Más de 1 GB", "tam:>1G"),
    ("Sin tocar en 1 año", "antes:1a"),
    ("Cambiado esta semana", "despues:1s"),
];

/// How many matches the search menu lists.
const SEARCH_SHOWN: usize = 8;

struct PendingDelete {
    id: u32,
}

/// Zooming: the new map grows out of its block (or the old one shrinks
/// back into its place) over a short time.
struct ZoomAnim {
    start: std::time::Instant,
    /// The folder's block, as fractions of the map.
    rect: Rect,
    grow: bool,
    prev: Option<egui::TextureHandle>,
}

const ZOOM_TIME: f32 = 0.22;

/// A second folder shown at the right, compared with the main one.
struct Other {
    tree: Tree,
    visible: u32,
    texture: Option<egui::TextureHandle>,
    key: Option<(usize, usize, u32, String)>,
    /// Main tree against B, and B against the main tree.
    diff_a: Diff,
    diff_b: Diff,
    mapping_before: Mapping,
}

/// Items waiting for "Mover a la Papelera" to be confirmed.
struct PendingClean {
    ids: Vec<u32>,
    what: String,
}

/// Items being moved to the Trash on a helper thread.
struct TrashJob {
    ids: Vec<u32>,
    handle: JoinHandle<Vec<Option<PathBuf>>>,
}

/// One item of the last move to the Trash, so it can be put back.
struct Trashed {
    orig: PathBuf,
    trashed: PathBuf,
    size: u64,
    files: u64,
}

/// What the "Cambios" tab compares against.
struct Changes {
    /// Saved scans of the folder, newest first (without the current one).
    snaps: Vec<SnapMeta>,
    /// Index into `snaps` of the one compared, or None for the demo's.
    chosen: Option<usize>,
    diff: Option<Diff>,
    /// The colouring in use before switching to "Cambios".
    mapping_before: Option<Mapping>,
}

pub struct App {
    prefs: Prefs,
    screen: Screen,
    tree: Option<Tree>,
    visible: u32,
    /// The block under the mouse (or locked), the end of the path.
    block: Option<Block>,
    /// How many folder levels the selection was moved up from the block.
    focus_up: usize,
    locked: bool,
    settings: Settings,
    texture: Option<egui::TextureHandle>,
    cache_key: Option<(usize, usize, u32, u64, String)>,
    version: u64,
    panel_open: bool,
    tab: Tab,
    /// The view each panel section showed last.
    last_tab: [Tab; 3],
    search: String,
    /// The menu under the search box: open, the row picked with the arrow
    /// keys, and where it was last drawn (clicks outside close it).
    search_open: bool,
    search_pick: usize,
    search_menu_rect: Option<Rect>,
    /// The biggest matches below the view.
    search_top: Vec<u32>,
    /// Extensions that take most space below the view.
    ext_stats: Option<((u32, u64), Vec<(String, u64)>)>,
    folder_field: String,
    message: Option<String>,
    pending_delete: Option<PendingDelete>,
    prefs_open: bool,
    scroll_accum: f32,
    nav_point: Option<(f64, f64)>,
    view_px: (f64, f64, f32),
    screenshot: Option<PathBuf>,
    frames: u32,
    shot_requested: bool,
    title: String,
    start_time: std::time::Instant,
    /// Write name and size on the biggest blocks.
    show_labels: bool,
    /// The biggest files of the folder in view, kept until it changes.
    largest: Option<((u32, u64), Vec<u32>)>,
    /// Size/time bounds used to colour blocks, kept until the view changes.
    map_ctx: Option<((u32, u64, Mapping), colors::MappingContext)>,
    changes: Option<Changes>,
    /// Known junk found below the folder in view, and which are ticked.
    junk: Option<((u32, u64), Vec<junk::Found>)>,
    junk_sel: HashSet<u32>,
    dup_job: Option<dupes::Job>,
    dup_min: usize,
    /// Folder searched and the copies found.
    dups: Option<(u32, Vec<dupes::Group>)>,
    dup_sel: HashSet<u32>,
    forg_min: usize,
    forg_age: usize,
    forg: Option<((u32, u64, usize, usize), (Vec<u32>, u64, usize))>,
    forg_sel: HashSet<u32>,
    pending_clean: Option<PendingClean>,
    trash_job: Option<TrashJob>,
    /// Highlighted rectangles for the cleanup tabs, kept until anything changes.
    overlay: Option<(u64, Vec<R>)>,
    /// The partial tree shown while scanning, and its picture.
    live_tree: Option<Tree>,
    live_tex: Option<egui::TextureHandle>,
    live_key: (usize, usize, u64),
    live_gen: u64,
    /// Following the disk after the scan.
    watcher: Option<watch::Live>,
    /// Folders being scanned again after a change: names below the root.
    sub_jobs: Vec<(Vec<String>, JoinHandle<Option<Tree>>)>,
    live_updated: Option<std::time::Instant>,
    /// The search box read as a query, and its matches below the view.
    query: (String, Query),
    search_totals: Option<((String, u64, u32), (u64, u64))>,
    /// Items set aside to be moved to the Trash together.
    cart: Vec<u32>,
    /// The last move to the Trash, for "Deshacer".
    last_trash: Option<Vec<Trashed>>,
    /// The message on screen reports a move that can be undone.
    message_undo: bool,
    cart_click: Option<u32>,
    zoom_anim: Option<ZoomAnim>,
    thumbs: thumbs::Thumbs,
    /// Pictures of photos, videos and PDFs on their big blocks.
    show_thumbs: bool,
    other: Option<Other>,
    compare_job: Option<(PathBuf, Arc<Progress>, JoinHandle<Option<Tree>>)>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext, screenshot: Option<PathBuf>, open: Option<PathBuf>, panel: Option<String>) -> Self {
        theme::apply(&cc.egui_ctx);
        let prefs = Prefs::load();
        let settings = Settings {
            mapping: colors::mapping_from_key(&prefs.mapping),
            palette: colors::palette_index(&prefs.palette),
            gradient: prefs.gradient,
            draw_items: match prefs.draw_items.as_str() {
                "files" => DrawItems::Files,
                "folders" => DrawItems::Folders,
                _ => DrawItems::PackagesAndFiles,
            },
            display_depth: None,
            show_entire_volume: prefs.show_entire_volume,
        };
        let mut app = App {
            folder_field: prefs.recent.first().cloned().unwrap_or_default(),
            prefs,
            screen: Screen::Welcome,
            tree: None,
            visible: ROOT,
            block: None,
            focus_up: 0,
            locked: false,
            settings,
            texture: None,
            cache_key: None,
            version: 0,
            panel_open: false,
            tab: Tab::Info,
            last_tab: [Tab::Info, Tab::Clean, Tab::Changes],
            search: String::new(),
            search_open: false,
            search_pick: 0,
            search_menu_rect: None,
            search_top: Vec::new(),
            ext_stats: None,
            message: None,
            pending_delete: None,
            prefs_open: false,
            scroll_accum: 0.0,
            nav_point: None,
            view_px: (1.0, 1.0, 1.0),
            screenshot,
            frames: 0,
            shot_requested: false,
            title: String::new(),
            start_time: std::time::Instant::now(),
            show_labels: true,
            largest: None,
            map_ctx: None,
            changes: None,
            junk: None,
            junk_sel: HashSet::new(),
            dup_job: None,
            dup_min: 0,
            dups: None,
            dup_sel: HashSet::new(),
            forg_min: 1,
            forg_age: 1,
            forg: None,
            forg_sel: HashSet::new(),
            pending_clean: None,
            trash_job: None,
            overlay: None,
            live_tree: None,
            live_tex: None,
            live_key: (0, 0, 0),
            live_gen: 0,
            watcher: None,
            sub_jobs: Vec::new(),
            live_updated: None,
            query: (String::new(), Query::default()),
            search_totals: None,
            cart: Vec::new(),
            last_trash: None,
            message_undo: false,
            cart_click: None,
            zoom_anim: None,
            thumbs: thumbs::Thumbs::new(),
            show_thumbs: true,
            other: None,
            compare_job: None,
        };
        // For the screenshot check: open the panel on one tab.
        if let Some(p) = panel {
            app.panel_open = true;
            app.tab = match p.as_str() {
                "cambios" => Tab::Changes,
                "limpieza" => Tab::Clean,
                "duplicados" => Tab::Dupes,
                "olvidados" => Tab::Forgotten,
                "grandes" => Tab::Largest,
                "carrito" => Tab::Cart,
                "comparar" => Tab::Compare,
                _ => Tab::Info,
            };
        }
        if app.screenshot.is_some() {
            app.settings = Settings {
                mapping: Mapping::Folder,
                palette: 0,
                gradient: 0.5,
                draw_items: DrawItems::PackagesAndFiles,
                display_depth: None,
                show_entire_volume: false,
            };
        }
        if let (Some(_), Some(p)) = (&app.screenshot, &open) {
            // A real folder, asked for by name: scanned, then pictured
            // once the map is up (see `screenshot_step`). Inside apps
            // too, so each one shows its own parts.
            app.settings.draw_items = DrawItems::Files;
            app.start_scan(p.clone());
            if let Ok(q) = std::env::var("MAPA_BUSCAR") {
                app.search = q;
                app.search_open = true;
            }
        } else if app.screenshot.is_some() {
            // A made-up folder, so the check never shows personal files.
            app.settings = Settings {
                mapping: Mapping::Folder,
                palette: 0,
                gradient: 0.5,
                draw_items: DrawItems::PackagesAndFiles,
                display_depth: None,
                show_entire_volume: false,
            };
            app.set_tree(Tree::demo());
            // Checks of the search box and of the live map while scanning.
            if let Ok(q) = std::env::var("MAPA_BUSCAR") {
                app.search = q;
                app.search_open = true;
            }
            if let Ok(p) = std::env::var("MAPA_ESCANEO") {
                app.start_scan(PathBuf::from(p));
            }
            if app.tab == Tab::Compare {
                // A made-up second copy with some differences.
                let mut b = Tree::demo();
                for i in 1..b.entries.len() {
                    if !b.entries[i].is_dir {
                        if i % 17 == 0 {
                            b.entries[i].removed = true;
                        } else if i % 9 == 0 {
                            b.entries[i].size *= 3;
                        }
                    }
                }
                b.entries[0].name = "Ejemplo (copia de seguridad)".into();
                b.info.root_path = PathBuf::from("/Copia/Ejemplo");
                b.finish();
                app.set_compare(b);
            }
            if app.tab == Tab::Cart {
                app.cart = app.tree.as_ref().map(|t| t.largest_files(ROOT, 4)).unwrap_or_default();
            }
        } else if let Some(p) = open {
            app.start_scan(p);
        }
        app
    }

    fn set_tree(&mut self, t: Tree) {
        self.tree = Some(t);
        self.visible = ROOT;
        self.block = None;
        self.focus_up = 0;
        self.locked = false;
        self.settings.display_depth = None;
        self.version += 1;
        self.screen = Screen::View;
        if let Some(m) = self.changes.take().and_then(|c| c.mapping_before) {
            self.settings.mapping = m;
        }
        self.junk = None;
        self.junk_sel.clear();
        if let Some(j) = self.dup_job.take() {
            j.progress.cancel.store(true, Ordering::Relaxed);
        }
        self.dups = None;
        self.dup_sel.clear();
        self.forg = None;
        self.forg_sel.clear();
        self.overlay = None;
        self.sub_jobs.clear();
        self.live_updated = None;
        self.cart.clear();
        self.last_trash = None;
        self.thumbs = thumbs::Thumbs::new();
        self.zoom_anim = None;
        self.other = None;
        if let Some((_, p, _)) = self.compare_job.take() {
            p.cancel.store(true, Ordering::Relaxed);
        }
        self.restart_watcher();
    }

    /// Follow the scanned folder on disk (when on, and not for the demo).
    fn restart_watcher(&mut self) {
        self.watcher = None;
        if let Some(t) = &self.tree {
            if self.prefs.live && !t.info.demo {
                self.watcher = watch::start(&t.info.root_path);
            }
        }
    }

    /// Scan one folder again in the background and put it in the tree.
    fn start_sub_scan(&mut self, rel: Vec<String>) {
        let Some(t) = &self.tree else { return };
        if rel.is_empty() {
            // The scanned folder itself: re-read its own listing only.
            let root = t.info.root_path.clone();
            if let Some(l) = tree::list_folder(&root) {
                let new = self.tree.as_mut().unwrap().refresh_dir(ROOT, l);
                for n in new {
                    self.start_sub_scan(vec![n]);
                }
                self.version += 1;
            }
            return;
        }
        if self.sub_jobs.iter().any(|(r, _)| *r == rel) {
            return;
        }
        let path: PathBuf = rel.iter().fold(t.info.root_path.clone(), |p, n| p.join(n));
        let physical = t.info.physical;
        let h = std::thread::spawn(move || tree::scan(&path, physical, &Progress::new()));
        self.sub_jobs.push((rel, h));
    }

    /// Apply what the disk watcher reported, and finished folder scans.
    fn apply_live(&mut self, ctx: &egui::Context) {
        let mut ups = Vec::new();
        if let Some(l) = &self.watcher {
            while let Ok(u) = l.updates.try_recv() {
                ups.push(u);
            }
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }
        // Where the map is, as names, before ids change.
        let view_rel: Option<Vec<String>> = self
            .tree
            .as_ref()
            .filter(|_| self.visible != ROOT)
            .map(|t| t.relative_path(self.visible, ROOT).split('/').map(String::from).collect());
        let mut changed = false;
        for u in ups {
            match u {
                watch::Update::Listing(rel, listing) => {
                    let Some(t) = self.tree.as_mut() else { continue };
                    let Some(id) = t.find_rel(&rel) else { continue };
                    if !t.entries[id as usize].is_dir {
                        continue;
                    }
                    match listing {
                        None => {
                            if id != ROOT {
                                t.drop_entry(id);
                                changed = true;
                            }
                        }
                        Some(l) => {
                            let new = t.refresh_dir(id, l);
                            changed = true;
                            for n in new {
                                let mut r = rel.clone();
                                r.push(n);
                                self.start_sub_scan(r);
                            }
                        }
                    }
                }
                watch::Update::Rescan(rel) => self.start_sub_scan(rel),
            }
        }
        let mut i = 0;
        while i < self.sub_jobs.len() {
            if !self.sub_jobs[i].1.is_finished() {
                i += 1;
                continue;
            }
            let (rel, h) = self.sub_jobs.remove(i);
            let Some(t) = self.tree.as_mut() else { continue };
            let res = h.join().ok().flatten();
            let path: PathBuf = rel.iter().fold(t.info.root_path.clone(), |p, n| p.join(n));
            if let Some(old) = t.find_rel(&rel) {
                if res.is_some() || std::fs::symlink_metadata(&path).is_err() {
                    t.drop_entry(old);
                    changed = true;
                }
            }
            if let (Some(sub), Some(parent)) = (res, t.find_rel(&rel[..rel.len() - 1])) {
                t.graft(parent, sub);
                changed = true;
            }
        }
        if !self.sub_jobs.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
        if changed {
            self.version += 1;
            self.live_updated = Some(std::time::Instant::now());
            if let Some(t) = &self.tree {
                // A folder scanned again gets a new id: follow it by path.
                if let Some(id) = view_rel.and_then(|rel| t.find_rel(&rel)).filter(|&i| t.entries[i as usize].is_dir) {
                    self.visible = id;
                }
                let gone = |id: u32| {
                    let mut cur = id;
                    while cur != tree::NONE {
                        if t.entries[cur as usize].removed {
                            return true;
                        }
                        cur = t.entries[cur as usize].parent;
                    }
                    false
                };
                if gone(self.visible) {
                    self.visible = ROOT;
                }
                if let Some(Block::Entry(i) | Block::Group(i)) = self.block {
                    if gone(i) {
                        self.block = None;
                        self.locked = false;
                        self.focus_up = 0;
                    }
                }
            }
        }
    }

    fn start_scan(&mut self, path: PathBuf) {
        if !path.is_dir() {
            self.message = Some(format!("La ruta {} no existe o no es una carpeta", path.display()));
            return;
        }
        self.prefs.add_recent(&path);
        self.folder_field = path.to_string_lossy().to_string();
        let progress = Progress::new();
        progress.live.store(true, Ordering::Relaxed);
        self.live_tree = None;
        self.live_tex = None;
        let p2 = progress.clone();
        let path2 = path.clone();
        let physical = self.prefs.physical;
        // A screenshot check leaves no trace in the person's history.
        let keep = self.screenshot.is_none();
        let handle = std::thread::spawn(move || {
            let t = tree::scan(&path2, physical, &p2);
            if let Some(t) = t.as_ref().filter(|_| keep) {
                // Kept for the "Cambios" tab of a later scan.
                let _ = snapshot::save(t);
            }
            t
        });
        self.screen = Screen::Scanning { path, progress, handle: Some(handle) };
    }

    fn base10(&self) -> bool {
        self.prefs.base10
    }

    /// The selected item: the block, or a folder above it when the
    /// selection focus was moved up.
    fn selected_entry(&self) -> Option<u32> {
        let tree = self.tree.as_ref()?;
        let id = match self.block? {
            Block::Entry(i) | Block::Group(i) => i,
            _ => return None,
        };
        let chain = tree.chain(self.visible, id);
        if self.focus_up == 0 {
            return Some(id);
        }
        let idx = chain.len().saturating_sub(1 + self.focus_up);
        Some(chain[idx])
    }

    fn selected_target(&self) -> Option<Block> {
        if self.focus_up == 0 {
            return self.block;
        }
        self.selected_entry().map(Block::Entry)
    }

    fn max_focus_up(&self) -> usize {
        let (Some(tree), Some(b)) = (self.tree.as_ref(), self.block) else { return 0 };
        match b {
            Block::Entry(i) | Block::Group(i) => tree.chain(self.visible, i).len().saturating_sub(1),
            _ => 0,
        }
    }

    // ---- actions -------------------------------------------------------

    fn can_zoom_in(&self) -> bool {
        match (self.tree.as_ref(), self.selected_entry()) {
            (Some(t), Some(s)) => {
                s != self.visible && t.chain(self.visible, s).len() >= 2 && {
                    let c = t.chain(self.visible, s);
                    t.entries[c[1] as usize].is_dir
                }
            }
            _ => false,
        }
    }

    fn zoom_in(&mut self) {
        if !self.can_zoom_in() {
            return;
        }
        let t = self.tree.as_ref().unwrap();
        let s = self.selected_entry().unwrap();
        let c = t.chain(self.visible, s);
        // The folder grows from where it sat on the map.
        let from = self.rect_in_view(self.visible, c[1]);
        self.visible = c[1];
        self.focus_up = self.focus_up.min(self.max_focus_up());
        self.settings.display_depth = None;
        self.start_zoom_anim(from, true);
    }

    fn zoom_out(&mut self) {
        if let Some(t) = &self.tree {
            if self.visible != ROOT {
                let parent = t.entries[self.visible as usize].parent;
                self.zoom_out_to(parent);
            }
        }
    }

    fn reset_zoom(&mut self) {
        self.zoom_out_to(ROOT);
    }

    /// Show an outer folder; the old view shrinks to its place in it.
    fn zoom_out_to(&mut self, to: u32) {
        if self.visible == to {
            self.settings.display_depth = None;
            return;
        }
        let old = self.visible;
        self.visible = to;
        self.settings.display_depth = None;
        let to_rect = self.rect_in_view(to, old);
        self.start_zoom_anim(to_rect, false);
    }

    /// Where folder `id` sits on the map of `view`, as fractions of the map.
    fn rect_in_view(&self, view: u32, id: u32) -> Option<Rect> {
        let t = self.tree.as_ref()?;
        let (w, h, _) = self.view_px;
        let mut s = self.settings.clone();
        s.display_depth = None;
        let ids: HashSet<u32> = [id].into_iter().collect();
        let r = view::rects_for(t, view, &s, w, h, &ids).into_iter().next()?;
        Some(Rect::from_min_size(Pos2::new((r.x / w) as f32, (r.y / h) as f32), Vec2::new((r.w / w) as f32, (r.h / h) as f32)))
    }

    fn start_zoom_anim(&mut self, rect: Option<Rect>, grow: bool) {
        let Some(rect) = rect else { return };
        if self.screenshot.is_some() {
            return;
        }
        // The current picture stays on screen while the new one is drawn.
        self.cache_key = None;
        self.zoom_anim = Some(ZoomAnim { start: std::time::Instant::now(), rect, grow, prev: self.texture.take() });
    }

    fn focus_up(&mut self) {
        if self.locked {
            if self.focus_up < self.max_focus_up() {
                self.focus_up += 1;
            }
        } else {
            // moveDisplayFocusUp 0x100003420: depth = min(maxDrawDepth, depth) - 1,
            // allowed while depth > 1 (canMoveDisplayFocusUp 0x10000339c).
            let max = self.max_draw_depth();
            let cur = self.settings.display_depth.unwrap_or(UNLIMITED_DEPTH);
            if cur > MIN_DISPLAY_DEPTH {
                let d = cur.min(max).saturating_sub(1).max(MIN_DISPLAY_DEPTH);
                self.settings.display_depth = Some(d);
            }
        }
    }

    fn focus_down(&mut self) {
        if self.locked {
            self.focus_up = self.focus_up.saturating_sub(1);
        } else if let Some(d) = self.settings.display_depth {
            // moveDisplayFocusDown 0x100003480: depth + 1, back to unlimited
            // once it passes 8 or reaches maxDrawDepth.
            let next = d + 1;
            self.settings.display_depth = if next > MAX_DISPLAY_DEPTH || next >= self.max_draw_depth() { None } else { Some(next) };
        }
    }

    /// Deepest folder level drawn, capped at 8 (DirectoryView maxDrawDepth
    /// 0x100004fec → DirectoryItem maxDepth:packagesAsFiles: 0x10001405c).
    fn max_draw_depth(&self) -> u32 {
        self.tree.as_ref().map(|t| t.max_depth(self.visible).min(MAX_DISPLAY_DEPTH)).unwrap_or(MAX_DISPLAY_DEPTH)
    }

    fn focus_reset(&mut self) {
        if self.locked {
            self.focus_up = 0;
        } else {
            self.settings.display_depth = None;
        }
    }

    fn selected_path(&self) -> Option<PathBuf> {
        let t = self.tree.as_ref()?;
        if t.info.demo {
            return None;
        }
        Some(t.path_of(self.selected_entry()?))
    }

    fn can_delete(&self) -> bool {
        let Some(t) = &self.tree else { return false };
        let Some(id) = self.selected_entry() else { return false };
        if t.info.demo || id == ROOT || !self.locked {
            return false;
        }
        let e = &t.entries[id as usize];
        let is_group = self.focus_up == 0 && matches!(self.block, Some(Block::Group(_)));
        if is_group {
            return false;
        }
        match self.prefs.delete {
            DeleteTargets::Nothing => false,
            DeleteTargets::OnlyFiles => !e.is_dir || e.is_package,
            DeleteTargets::FilesAndFolders => true,
        }
    }

    fn request_delete(&mut self) {
        if !self.can_delete() {
            return;
        }
        let id = self.selected_entry().unwrap();
        if self.prefs.confirm_delete {
            self.pending_delete = Some(PendingDelete { id });
        } else {
            self.do_delete(id);
        }
    }

    fn do_delete(&mut self, id: u32) {
        self.start_trash(vec![id]);
    }

    fn rescan(&mut self) {
        if let Some(t) = &self.tree {
            if t.info.demo {
                self.set_tree(Tree::demo());
                return;
            }
            let p = t.path_of(self.visible);
            self.start_scan(p);
        }
    }

    fn save_image(&mut self) {
        let Some(t) = &self.tree else { return };
        let (w, h, _) = self.view_px;
        let file = rfd::FileDialog::new().set_title("Exportar imagen").set_file_name("mapa.png").add_filter("PNG", &["png"]).save_file();
        if let Some(file) = file {
            let r = view::render(t, self.visible, &self.settings, w as usize, h as usize);
            if image::save_buffer(&file, &r.rgba, r.w as u32, r.h as u32, image::ColorType::Rgba8).is_err() {
                self.message = Some("No se pudo guardar la imagen".into());
            }
        }
    }

    fn choose_folder(&mut self) {
        if let Some(p) = rfd::FileDialog::new().set_title("Escanear carpeta").pick_folder() {
            self.start_scan(p);
        }
    }

    // ---- drawing --------------------------------------------------------

    fn ensure_texture(&mut self, ctx: &egui::Context, w: usize, h: usize) {
        let Some(t) = &self.tree else { return };
        let key = (w, h, self.visible, self.version, format!("{:?}", self.settings));
        if self.cache_key.as_ref() == Some(&key) && self.texture.is_some() {
            return;
        }
        let r = view::render(t, self.visible, &self.settings, w, h);
        let img = egui::ColorImage::from_rgba_unmultiplied([r.w, r.h], &r.rgba);
        match &mut self.texture {
            Some(tex) => tex.set(img, egui::TextureOptions::NEAREST),
            None => self.texture = Some(ctx.load_texture("mapa", img, egui::TextureOptions::NEAREST)),
        }
        self.cache_key = Some(key);
    }

    fn welcome(&mut self, ctx: &egui::Context) {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
        // The data volume holds everything people store; "/" alone is the
        // sealed system volume on recent macOS.
        let whole_disk =
            if std::path::Path::new("/System/Volumes/Data").is_dir() { "/System/Volumes/Data".to_string() } else { "/".to_string() };
        let picks: Vec<(&str, String)> = vec![
            ("Tu carpeta personal", home.clone()),
            ("Descargas", format!("{}/Downloads", home)),
            ("Documentos", format!("{}/Documents", home)),
            ("Todo el disco", whole_disk),
        ];
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::symmetric(48, 36))).show(
            ctx,
            |ui| {
                ui.set_max_width(620.0);
                ui.horizontal(|ui| {
                    draw_logo(ui, 40.0);
                    ui.add_space(theme::S2);
                    ui.vertical(|ui| {
                        ui.label(RichText::new("Tesela").size(theme::DISPLAY).strong());
                        ui.label(
                            RichText::new("Cada bloque es un archivo; su tamaño en pantalla es su tamaño en disco.").color(theme::TEXT_DIM),
                        );
                    });
                });
                ui.add_space(theme::S6 + theme::S2);
                ui.label(RichText::new("¿Qué quieres mirar?").size(theme::TITLE).strong());
                ui.add_space(theme::S2);
                ui.horizontal_wrapped(|ui| {
                    for (name, path) in &picks {
                        if !std::path::Path::new(path).is_dir() {
                            continue;
                        }
                        let (r, resp) = ui.allocate_exact_size(Vec2::new(176.0, 52.0), Sense::click());
                        let p = ui.painter();
                        let fill = if resp.hovered() { theme::RAISED } else { theme::SURFACE };
                        p.rect_filled(r, 6.0, fill);
                        theme::paint_icon(
                            p,
                            Rect::from_min_size(r.min + Vec2::new(10.0, 9.0), Vec2::splat(16.0)),
                            theme::Icon::Folder,
                            theme::ACCENT,
                        );
                        p.text(
                            r.min + Vec2::new(32.0, 10.0),
                            egui::Align2::LEFT_TOP,
                            *name,
                            egui::FontId::proportional(theme::BODY),
                            theme::TEXT,
                        );
                        let short = path.replace(&home, "~");
                        p.text(
                            r.min + Vec2::new(32.0, 29.0),
                            egui::Align2::LEFT_TOP,
                            short,
                            egui::FontId::proportional(theme::SMALL),
                            theme::TEXT_DIM,
                        );
                        if resp.on_hover_text(path).clicked() {
                            self.start_scan(PathBuf::from(path));
                        }
                    }
                });
                ui.add_space(theme::S4);
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.folder_field).hint_text("Otra carpeta: escribe su ruta").desired_width(360.0),
                    );
                    if ui.button("Elegir…").clicked() {
                        self.choose_folder();
                    }
                    if ui.add(theme::primary("Escanear")).clicked() {
                        let f = self.folder_field.trim().to_string();
                        if f.is_empty() {
                            self.choose_folder();
                        } else {
                            self.start_scan(PathBuf::from(f));
                        }
                    }
                });
                ui.add_space(theme::S6 + theme::S2);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Escaneadas antes").size(theme::TITLE).strong());
                    if !self.prefs.recent.is_empty() {
                        ui.add_space(theme::S2);
                        let b = egui::Button::new(RichText::new("Vaciar lista").size(theme::SMALL).color(theme::TEXT_DIM)).frame(false);
                        if ui.add(b).clicked() {
                            self.prefs.recent.clear();
                            self.prefs.save();
                        }
                    }
                });
                ui.add_space(theme::S1);
                if self.prefs.recent.is_empty() {
                    ui.label(RichText::new("Aquí aparecerán las carpetas que escanees.").color(theme::TEXT_DIM));
                }
                let recent = self.prefs.recent.clone();
                egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                    for r in recent {
                        let name =
                            std::path::Path::new(&r).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| r.clone());
                        let w = ui.available_width().min(620.0);
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 30.0), Sense::click());
                        let p = ui.painter();
                        if resp.hovered() || self.folder_field == r {
                            p.rect_filled(rect, 5.0, theme::RAISED);
                        }
                        theme::paint_icon(
                            p,
                            Rect::from_min_size(rect.min + Vec2::new(6.0, 7.0), Vec2::splat(16.0)),
                            theme::Icon::Folder,
                            theme::TEXT_DIM,
                        );
                        let g = p.layout_no_wrap(name, egui::FontId::proportional(theme::BODY), theme::TEXT);
                        let nw = g.size().x;
                        p.galley(rect.min + Vec2::new(30.0, 7.0), g, theme::TEXT);
                        p.text(
                            rect.min + Vec2::new(30.0 + nw + theme::S3, 9.0),
                            egui::Align2::LEFT_TOP,
                            r.replace(&home, "~"),
                            egui::FontId::proportional(theme::SMALL),
                            theme::TEXT_DIM,
                        );
                        let resp = resp.on_hover_text("Doble clic para escanear de nuevo");
                        if resp.double_clicked() {
                            self.start_scan(PathBuf::from(&r));
                        } else if resp.clicked() {
                            self.folder_field = r.clone();
                        }
                    }
                });
                ui.add_space(theme::S4);
                let demo = egui::Button::new(RichText::new("Probar con una carpeta de ejemplo").color(theme::TEXT_DIM)).frame(false);
                if ui.add(demo).clicked() {
                    self.set_tree(Tree::demo());
                }
            },
        );
    }

    fn scanning(&mut self, ctx: &egui::Context) {
        let mut done: Option<Option<Tree>> = None;
        let mut cancel = false;
        let b10 = self.base10();
        let Screen::Scanning { path, progress, handle } = &mut self.screen else { return };
        if handle.as_ref().map(|h| h.is_finished()).unwrap_or(false) {
            done = Some(handle.take().unwrap().join().ok().flatten());
        }
        let path = path.clone();
        let progress = progress.clone();
        // The newest partial tree, for the live map.
        if let Some(t) = progress.partial.lock().ok().and_then(|mut p| p.take()) {
            self.live_tree = Some(t);
            self.live_gen += 1;
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::symmetric(20, 14))).show(
            ctx,
            |ui| {
                let frac = progress.fraction() as f32;
                let n = progress.folders.load(Ordering::Relaxed);
                let f = progress.files.load(Ordering::Relaxed);
                let bytes = progress.bytes.load(Ordering::Relaxed);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Escaneando").color(theme::TEXT_DIM));
                    ui.add(egui::Label::new(RichText::new(path.display().to_string()).size(theme::TITLE).strong()).truncate());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Cancelar escaneo").clicked() {
                            progress.cancel.store(true, Ordering::Relaxed);
                            cancel = true;
                        }
                    });
                });
                ui.add_space(theme::S1);
                let w = ui.available_width();
                let (bar, _) = ui.allocate_exact_size(Vec2::new(w, 6.0), Sense::hover());
                let p = ui.painter();
                p.rect_filled(bar, 3.0, theme::RAISED);
                p.rect_filled(Rect::from_min_size(bar.min, Vec2::new(bar.width() * frac, bar.height())), 3.0, theme::ACCENT);
                ui.add_space(theme::S1);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{:.0} %", frac * 100.0)).size(theme::TITLE).strong());
                    ui.add_space(theme::S2);
                    ui.label(RichText::new(util::format_size(bytes, b10)).size(theme::TITLE));
                    ui.add_space(theme::S2);
                    ui.label(
                        RichText::new(format!("{} carpetas · {} archivos", util::group_digits(n), util::group_digits(f)))
                            .color(theme::TEXT_DIM),
                    );
                    let cur = progress.current.lock().map(|c| c.clone()).unwrap_or_default();
                    ui.add(egui::Label::new(RichText::new(cur).size(theme::SMALL).color(theme::TEXT_DIM)).truncate());
                });
                // A folder that stops answering for 10 s: ask to skip it.
                if let Some((stuck, secs)) = progress.stuck() {
                    ui.add_space(theme::S2);
                    egui::Frame::new().fill(theme::WARN_BG).corner_radius(6.0).inner_margin(theme::S3).show(ui, |ui| {
                        ui.set_width(w - 2.0 * theme::S3);
                        ui.label(RichText::new(format!("Esta carpeta lleva {} segundos sin responder", secs)).strong());
                        ui.add(egui::Label::new(RichText::new(&stuck).size(theme::SMALL).color(theme::TEXT_DIM)).truncate());
                        ui.label("Suele pasar con carpetas en la nube. Puedes dejarla fuera; el resto sigue escaneándose.");
                        ui.add_space(theme::S1);
                        ui.horizontal(|ui| {
                            if ui.add(theme::primary("Omitir carpeta")).clicked() {
                                progress.skip.store(true, Ordering::Relaxed);
                            }
                            if ui.button("Seguir esperando").clicked() {
                                progress.keep_waiting.store(true, Ordering::Relaxed);
                            }
                        });
                    });
                }
                ui.add_space(theme::S2);
                // The map of what is known so far; it fills in as folders are read.
                let avail = ui.available_rect_before_wrap();
                let (rect, _) = ui.allocate_exact_size(avail.size(), Sense::hover());
                let ppp = ctx.pixels_per_point();
                let wpx = (rect.width() * ppp).round().max(1.0) as usize;
                let hpx = (rect.height() * ppp).round().max(1.0) as usize;
                if let Some(t) = &self.live_tree {
                    let key = (wpx, hpx, self.live_gen);
                    if self.live_key != key || self.live_tex.is_none() {
                        let r = view::render(t, ROOT, &self.settings, wpx, hpx);
                        let img = egui::ColorImage::from_rgba_unmultiplied([r.w, r.h], &r.rgba);
                        match &mut self.live_tex {
                            Some(tex) => tex.set(img, egui::TextureOptions::NEAREST),
                            None => self.live_tex = Some(ctx.load_texture("mapa-en-vivo", img, egui::TextureOptions::NEAREST)),
                        }
                        self.live_key = key;
                    }
                    if let Some(tex) = &self.live_tex {
                        ui.painter().image(tex.id(), rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                    }
                } else {
                    ui.painter().rect_filled(rect, 0.0, theme::SURFACE);
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "El mapa aparecerá aquí mientras se lee el disco",
                        egui::FontId::proportional(theme::BODY),
                        theme::TEXT_DIM,
                    );
                }
            },
        );
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
        if let Some(res) = done {
            self.live_tree = None;
            self.live_tex = None;
            match res {
                Some(t) => self.set_tree(t),
                None => {
                    self.screen = if self.tree.is_some() { Screen::View } else { Screen::Welcome };
                    if !cancel {
                        self.message = Some("No se pudo leer la carpeta. Comprueba que existe y que la app tiene permiso para abrirla (Ajustes del Sistema → Privacidad y seguridad → Acceso total al disco).".into());
                    }
                }
            }
        }
    }

    fn toolbar(&mut self, ctx: &egui::Context) {
        use theme::Icon;
        if ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::F)) {
            ctx.memory_mut(|m| m.request_focus(search_id()));
            self.search_open = true;
        }
        egui::TopBottomPanel::top("barra")
            .frame(egui::Frame::new().fill(theme::SURFACE).inner_margin(egui::Margin::symmetric(10, 6)))
            .show_separator_line(false)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    let lk = self.locked;
                    group(ui, "Zum", |ui| {
                        if tool(ui, Icon::Plus, "Aumentar zum (⌘+)", lk && self.can_zoom_in()) {
                            self.zoom_in();
                        }
                        if tool(ui, Icon::Minus, "Disminuir zum (⌘−)", self.visible != ROOT) {
                            self.zoom_out();
                        }
                        if tool(ui, Icon::Reset, "Reinicializar zum", self.visible != ROOT) {
                            self.reset_zoom();
                        }
                    });
                    let (up_ok, down_ok, reset_ok) = if lk {
                        (self.focus_up < self.max_focus_up(), self.focus_up > 0, self.focus_up > 0)
                    } else {
                        let d = self.settings.display_depth;
                        (d.map(|d| d > 1).unwrap_or(true), d.is_some(), d.is_some())
                    };
                    group(ui, "Foco", |ui| {
                        if tool(ui, Icon::Up, "Mover el foco arriba (⌘[)", up_ok) {
                            self.focus_up();
                        }
                        if tool(ui, Icon::Down, "Mover el foco abajo (⌘])", down_ok) {
                            self.focus_down();
                        }
                        if tool(ui, Icon::Reset, "Reinicializar foco", reset_ok) {
                            self.focus_reset();
                        }
                    });
                    if big_tool(ui, Icon::Rescan, "Reescanear", true, "") {
                        self.rescan();
                    }
                    divider(ui);
                    // The search box takes the room left between both ends.
                    let right_w = SECTIONS.len() as f32 * (TOOL_W + 2.0);
                    let search_w = (ui.available_width() - right_w - theme::S6).clamp(160.0, 560.0);
                    ui.vertical(|ui| {
                        ui.add_space(7.0);
                        self.search_box(ui, search_w);
                    });
                    let room = ui.available_width() - right_w;
                    if room > 0.0 {
                        ui.add_space(room);
                    }
                    for (si, sec) in SECTIONS.iter().enumerate() {
                        let on = self.panel_open && self.tab.section() == si;
                        let label = if si == 1 && !self.cart.is_empty() {
                            format!("{} ({})", sec.short, self.cart.len())
                        } else {
                            sec.short.to_string()
                        };
                        if big_tool_on(ui, sec.icon, &label, true, "", on) {
                            if on {
                                self.panel_open = false;
                            } else {
                                self.panel_open = true;
                                self.tab = self.last_tab[si];
                            }
                        }
                    }
                });
            });
        self.search_menu(ctx);
    }

    /// The search field: a magnifier, the text, how much it finds and a
    /// button that clears it. Typing opens the menu under it.
    fn search_box(&mut self, ui: &mut egui::Ui, w: f32) {
        use theme::Icon;
        let id = search_id();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 30.0), Sense::hover());
        let p = ui.painter().clone();
        let focused = ui.memory(|m| m.has_focus(id));
        let border = if focused { theme::ACCENT } else { theme::LINE };
        p.rect(rect, 7.0, theme::FIELD, Stroke::new(1.0_f32, border), StrokeKind::Inside);
        let icon_c = if focused { theme::TEXT } else { theme::TEXT_DIM };
        theme::paint_icon(
            &p,
            Rect::from_center_size(Pos2::new(rect.left() + 16.0, rect.center().y), Vec2::splat(15.0)),
            Icon::Search,
            icon_c,
        );
        self.ensure_search();
        let mut right = rect.right() - 6.0;
        if !self.search.is_empty() {
            let cr = Rect::from_center_size(Pos2::new(right - 10.0, rect.center().y), Vec2::splat(20.0));
            let resp = ui.interact(cr, id.with("borrar"), Sense::click());
            if resp.hovered() {
                p.circle_filled(cr.center(), 10.0, theme::RAISED);
            }
            theme::paint_icon(&p, cr.shrink(5.0), Icon::Close, theme::TEXT_DIM);
            if resp.on_hover_text("Borrar la búsqueda").clicked() {
                self.search.clear();
                self.search_pick = 0;
                ui.memory_mut(|m| m.request_focus(id));
            }
            right -= 24.0;
        }
        // What it finds, as a pill inside the field.
        let b10 = self.base10();
        let badge = if !self.query.1.errors.is_empty() {
            Some(("No entiendo".to_string(), theme::DANGER))
        } else {
            self.search_totals.as_ref().map(|(_, (n, bytes))| {
                if *n == 0 {
                    ("Nada".to_string(), theme::TEXT_DIM)
                } else {
                    (format!("{} · {}", util::group_digits(*n), util::format_size(*bytes, b10)), theme::ACCENT)
                }
            })
        };
        if let Some((text, col)) = badge {
            let g = p.layout_no_wrap(text, egui::FontId::proportional(theme::SMALL), col);
            let pill =
                Rect::from_min_max(Pos2::new(right - g.size().x - 14.0, rect.center().y - 10.0), Pos2::new(right, rect.center().y + 10.0));
            p.rect_filled(pill, 10.0, col.gamma_multiply(0.16));
            p.galley(pill.center() - g.size() / 2.0, g, col);
            right = pill.left() - 6.0;
        }
        // Arrow keys and Enter belong to the menu while it is open.
        let (down, up) = if focused && self.search_open {
            ui.input_mut(|i| {
                (i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown), i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp))
            })
        } else {
            (false, false)
        };
        let n = self.search_top.len();
        if n > 0 {
            if down {
                self.search_pick = (self.search_pick + 1) % n;
            }
            if up {
                self.search_pick = (self.search_pick + n - 1) % n;
            }
        }
        let edit = Rect::from_min_max(
            Pos2::new(rect.left() + 30.0, rect.top() + 2.0),
            Pos2::new(right.max(rect.left() + 60.0), rect.bottom() - 2.0),
        );
        let resp = ui.put(
            edit,
            egui::TextEdit::singleline(&mut self.search)
                .id(id)
                .frame(false)
                .vertical_align(egui::Align::Center)
                .margin(egui::Margin::ZERO)
                .hint_text(RichText::new("Buscar archivos  ⌘F").color(theme::TEXT_OFF))
                .desired_width(edit.width()),
        );
        if resp.gained_focus() {
            self.search_open = true;
        }
        if resp.changed() {
            self.search_open = true;
            self.search_pick = 0;
        }
        if resp.lost_focus() {
            let (enter, esc) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
            if enter {
                if let Some(&k) = self.search_top.get(self.search_pick) {
                    self.show_on_map(k);
                }
                self.search_open = false;
            } else if esc {
                self.search_open = false;
            }
        }
        // A click anywhere but the field and its menu closes the menu.
        if self.search_open {
            let pressed = ui.input(|i| if i.pointer.any_pressed() { i.pointer.interact_pos() } else { None });
            if let Some(pos) = pressed {
                let inside = rect.contains(pos) || self.search_menu_rect.map(|r| r.contains(pos)).unwrap_or(false);
                if !inside {
                    self.search_open = false;
                }
            }
        }
        self.search_menu_rect = self.search_open.then_some(rect);
    }

    /// The menu under the search box: quick filters, completions for the
    /// filter being typed, and the biggest matches.
    fn search_menu(&mut self, ctx: &egui::Context) {
        let Some(field) = self.search_menu_rect else { return };
        if !self.search_open || self.tree.is_none() {
            return;
        }
        let width = field.width().clamp(380.0, 480.0);
        let b10 = self.base10();
        let mut set_search: Option<String> = None;
        let mut go: Option<u32> = None;
        let area = egui::Area::new(search_id().with("menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(field.left_bottom() + Vec2::new(0.0, 6.0))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(theme::SURFACE)
                    .stroke(Stroke::new(1.0_f32, theme::LINE))
                    .corner_radius(8.0)
                    .inner_margin(theme::S3)
                    .shadow(egui::epaint::Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(110) })
                    .show(ui, |ui| {
                        ui.set_width(width - 2.0 * theme::S3);
                        // Completions for a filter being typed ("ext:", "tam:"…).
                        let last = if self.search.ends_with(' ') {
                            String::new()
                        } else {
                            self.search.split_whitespace().last().unwrap_or("").to_string()
                        };
                        let options = self.completions(&last);
                        if !options.is_empty() {
                            menu_heading(ui, "Completar");
                            ui.horizontal_wrapped(|ui| {
                                for (label, token) in &options {
                                    if chip(ui, label, false).clicked() {
                                        let mut s = self.search[..self.search.len() - last.len()].to_string();
                                        s.push_str(token);
                                        s.push(' ');
                                        set_search = Some(s);
                                    }
                                }
                            });
                            ui.add_space(theme::S3);
                        }
                        menu_heading(ui, "Filtros");
                        ui.horizontal_wrapped(|ui| {
                            for (label, token) in SEARCH_CHIPS {
                                let on = self.search.split_whitespace().any(|w| w == *token);
                                if chip(ui, label, on).clicked() {
                                    set_search = Some(toggle_token(&self.search, token));
                                }
                            }
                        });
                        if self.query.1.is_empty() {
                            let exts = self.ext_stats();
                            if !exts.is_empty() {
                                ui.add_space(theme::S3);
                                menu_heading(ui, "Lo que más ocupa aquí");
                                ui.horizontal_wrapped(|ui| {
                                    for (ext, size) in exts.iter().take(8) {
                                        let token = format!("ext:{}", ext);
                                        if chip(ui, &format!(".{}  {}", ext, util::format_size(*size, b10)), false).clicked() {
                                            set_search = Some(toggle_token(&self.search, &token));
                                        }
                                    }
                                });
                            }
                            ui.add_space(theme::S3);
                            ui.label(
                                RichText::new("Escribe parte del nombre y combínalo con filtros, p. ej. viaje tipo:video tam:>1G")
                                    .small()
                                    .color(theme::TEXT_DIM),
                            );
                            return;
                        }
                        ui.add_space(theme::S3);
                        if !self.query.1.errors.is_empty() {
                            ui.label(
                                RichText::new(format!(
                                    "No entiendo «{}». Pasa el ratón por aquí para ver los filtros.",
                                    self.query.1.errors.join(" ")
                                ))
                                .small()
                                .color(theme::DANGER),
                            )
                            .on_hover_text(query::HELP);
                            return;
                        }
                        let Some(t) = &self.tree else { return };
                        let folder = &t.entries[self.visible as usize].name;
                        let (n, bytes) = self.search_totals.as_ref().map(|(_, v)| *v).unwrap_or((0, 0));
                        if n == 0 {
                            ui.label(RichText::new(format!("Nada coincide en «{}».", folder)).color(theme::TEXT_DIM));
                            return;
                        }
                        menu_heading(
                            ui,
                            &format!(
                                "{} {} · {} en «{}»",
                                util::group_digits(n),
                                if n == 1 { "archivo" } else { "archivos" },
                                util::format_size(bytes, b10),
                                folder
                            ),
                        );
                        let w = ui.available_width();
                        for (i, &k) in self.search_top.iter().enumerate() {
                            let e = &t.entries[k as usize];
                            let (resp, _) = list_row_w(
                                ui,
                                w,
                                &e.name,
                                &parent_path(t, k),
                                &util::format_size(e.size, b10),
                                theme::TEXT,
                                None,
                                i == self.search_pick,
                            );
                            if resp.hovered() {
                                self.search_pick = i;
                            }
                            if resp.on_hover_text(t.relative_path(k, ROOT)).clicked() {
                                go = Some(k);
                            }
                        }
                        ui.add_space(theme::S2);
                        let more = if n as usize > self.search_top.len() {
                            "Las demás también brillan en el mapa · "
                        } else {
                            "Brillan en el mapa · "
                        };
                        ui.label(
                            RichText::new(format!("{}flechas: elegir · Enter: verlo · Esc: cerrar", more)).small().color(theme::TEXT_DIM),
                        );
                    });
            });
        self.search_menu_rect = Some(field.union(area.response.rect));
        if let Some(s) = set_search {
            self.search = s;
            self.search_pick = 0;
            ctx.memory_mut(|m| m.request_focus(search_id()));
        }
        if let Some(k) = go {
            self.show_on_map(k);
            self.search_open = false;
        }
    }

    /// Ways to finish the filter being typed, as (label, full word).
    fn completions(&mut self, last: &str) -> Vec<(String, String)> {
        let Some((key, val)) = last.split_once(':') else { return Vec::new() };
        let val = val.to_lowercase();
        let pick = |list: &[(&str, &str)]| -> Vec<(String, String)> {
            list.iter()
                .filter(|(v, _)| v.starts_with(val.as_str()) && *v != val)
                .map(|(v, label)| (label.to_string(), format!("{}:{}", key, v)))
                .collect()
        };
        match key.to_lowercase().as_str() {
            "ext" | "extension" | "extensión" => {
                let b10 = self.base10();
                self.ext_stats()
                    .into_iter()
                    .filter(|(e, _)| e.starts_with(val.as_str()) && *e != val)
                    .take(10)
                    .map(|(e, size)| (format!(".{}  {}", e, util::format_size(size, b10)), format!("{}:{}", key, e)))
                    .collect()
            }
            "tipo" | "type" => pick(&[
                ("video", "Vídeo"),
                ("audio", "Audio"),
                ("imagen", "Imagen"),
                ("documento", "Documento"),
                ("comprimido", "Comprimido"),
                ("app", "App"),
                ("ejecutable", "Ejecutable"),
            ]),
            "tam" | "tamaño" | "size" => pick(&[
                (">10M", "más de 10 MB"),
                (">100M", "más de 100 MB"),
                (">1G", "más de 1 GB"),
                (">10G", "más de 10 GB"),
                ("<1M", "menos de 1 MB"),
            ]),
            "antes" | "older" => pick(&[("1m", "sin cambios en 1 mes"), ("6m", "en 6 meses"), ("1a", "en 1 año"), ("2a", "en 2 años")]),
            "despues" | "después" | "newer" => pick(&[("1d", "cambiado hoy"), ("1s", "esta semana"), ("1m", "este mes")]),
            _ => Vec::new(),
        }
    }

    /// Extensions below the view, the ones taking most space first.
    fn ext_stats(&mut self) -> Vec<(String, u64)> {
        let Some(t) = &self.tree else { return Vec::new() };
        let key = (self.visible, self.version);
        if self.ext_stats.as_ref().map(|(k, _)| *k != key).unwrap_or(true) {
            let mut by: HashMap<String, u64> = HashMap::new();
            let mut stack = vec![self.visible];
            while let Some(d) = stack.pop() {
                for &k in &t.children[d as usize] {
                    let e = &t.entries[k as usize];
                    if e.removed {
                        continue;
                    }
                    if e.is_dir && !e.is_package {
                        stack.push(k);
                        continue;
                    }
                    let ext = e.extension();
                    if !ext.is_empty() && ext.len() <= 12 {
                        *by.entry(ext).or_default() += e.size;
                    }
                }
            }
            let mut v: Vec<(String, u64)> = by.into_iter().collect();
            v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            v.truncate(40);
            self.ext_stats = Some((key, v));
        }
        self.ext_stats.as_ref().map(|(_, v)| v.clone()).unwrap_or_default()
    }

    /// Read the search box, and count what it finds below the view.
    fn ensure_search(&mut self) {
        if self.query.0 != self.search {
            self.query = (self.search.clone(), query::parse(&self.search));
        }
        let Some(t) = &self.tree else { return };
        if self.query.1.is_empty() {
            self.search_totals = None;
            self.search_top.clear();
            return;
        }
        let key = (self.search.clone(), self.version, self.visible);
        if self.search_totals.as_ref().map(|(k, _)| *k == key).unwrap_or(false) {
            return;
        }
        let now = t.info.scan_time.max(colors::now());
        let (mut n, mut bytes) = (0u64, 0u64);
        let mut top: Vec<u32> = Vec::new();
        let mut stack = vec![self.visible];
        while let Some(d) = stack.pop() {
            for &k in &t.children[d as usize] {
                let e = &t.entries[k as usize];
                if e.removed {
                    continue;
                }
                if self.query.1.matches(e, now) {
                    n += 1;
                    bytes += e.size;
                    if top.len() < SEARCH_SHOWN || e.size > t.entries[*top.last().unwrap() as usize].size {
                        let at = top.partition_point(|&o| t.entries[o as usize].size >= e.size);
                        top.insert(at, k);
                        top.truncate(SEARCH_SHOWN);
                    }
                } else if e.is_dir {
                    stack.push(k);
                }
            }
        }
        self.search_top = top;
        self.search_pick = self.search_pick.min(self.search_top.len().saturating_sub(1));
        self.search_totals = Some((key, (n, bytes)));
    }

    /// Size and time bounds of the folder in view, measured once per change.
    fn ensure_map_ctx(&mut self) {
        let Some(t) = &self.tree else { return };
        let key = (self.visible, self.version, self.settings.mapping);
        if self.map_ctx.as_ref().map(|(k, _)| *k != key).unwrap_or(true) {
            self.map_ctx = Some((key, colors::context_for(t, self.visible, self.settings.mapping)));
        }
    }

    fn status_bar(&mut self, ctx: &egui::Context) {
        self.ensure_map_ctx();
        let swatch = self.block.and_then(|b| self.block_color(b));
        let (left, right) = match (&self.tree, self.selected_entry(), self.block) {
            (Some(t), Some(id), Some(b)) => {
                let mut p = t.relative_path(id, ROOT);
                if self.focus_up == 0 {
                    if let Block::Group(_) = b {
                        p = if p.is_empty() { "(archivos)".into() } else { format!("{}/(archivos)", p) };
                    }
                }
                let size = if self.focus_up == 0 {
                    match b {
                        Block::Group(i) => t.entries[i as usize].files_size,
                        _ => t.entries[id as usize].size,
                    }
                } else {
                    t.entries[id as usize].size
                };
                (p, util::format_size(size, self.base10()))
            }
            (Some(t), _, Some(Block::FreedSpace)) => ("Espacio liberado".into(), util::format_size(t.info.freed_space, self.base10())),
            (Some(t), _, Some(Block::FreeSpace)) => ("Espacio libre".into(), util::format_size(t.info.free_space, self.base10())),
            (Some(t), _, Some(Block::MiscUsed)) => {
                let i = &t.info;
                let misc = i.volume_size.saturating_sub(i.free_space).saturating_sub(t.entries[0].size).saturating_sub(i.freed_space);
                ("Espacio usado misceláneo".into(), util::format_size(misc, self.base10()))
            }
            _ => (String::new(), String::new()),
        };
        egui::TopBottomPanel::bottom("estado")
            .frame(egui::Frame::new().fill(theme::SURFACE).inner_margin(egui::Margin::symmetric(10, 5)))
            .show_separator_line(false)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if self.watcher.is_some() {
                        let (dot, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                        ui.painter().circle_filled(dot.center(), 3.5, theme::GOOD);
                        let tip = match self.live_updated {
                            Some(t) => {
                                format!("El mapa sigue los cambios del disco. Última actualización hace {} s.", t.elapsed().as_secs())
                            }
                            None => "El mapa sigue los cambios del disco; aún no ha cambiado nada.".to_string(),
                        };
                        ui.label(RichText::new("En vivo").size(theme::SMALL).color(theme::GOOD)).on_hover_text(tip);
                        ui.add_space(theme::S2);
                    }
                    if left.is_empty() {
                        ui.label(
                            RichText::new("Pasa el ratón por el mapa para ver qué es cada bloque; haz clic para fijarlo.")
                                .color(theme::TEXT_DIM),
                        );
                        return;
                    }
                    // The selected block's own map colour, so the line reads as "this block".
                    if let Some(c) = swatch {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                        ui.painter().rect_filled(r, 2.0, c);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(right).size(theme::BODY + 1.0).strong());
                        // What can be done with the chosen block, right beside it.
                        if self.locked && self.selected_path().is_some() {
                            use theme::Icon;
                            ui.add_space(theme::S2);
                            ui.spacing_mut().item_spacing.x = 2.0;
                            let del_tip = if self.prefs.delete == DeleteTargets::Nothing {
                                "Borrar está apagado: actívalo en Archivo → Preferencias"
                            } else {
                                "Borrar"
                            };
                            if tool(ui, Icon::Trash, del_tip, self.can_delete()) {
                                self.request_delete();
                            }
                            if tool(ui, Icon::Folder, "Mostrar en Finder", true) {
                                if let Some(p) = self.selected_path() {
                                    util::reveal_item(&p);
                                }
                            }
                            if tool(ui, Icon::Eye, "Vista rápida (espacio)", true) {
                                if let Some(p) = self.selected_path() {
                                    util::quick_look(&p);
                                }
                            }
                            if tool(ui, Icon::Open, "Abrir", true) {
                                if let Some(p) = self.selected_path() {
                                    util::open_item(&p);
                                }
                            }
                            ui.add_space(theme::S1);
                        } else if !self.locked {
                            ui.add_space(theme::S2);
                            ui.label(RichText::new("clic para elegirlo").size(theme::SMALL).color(theme::TEXT_DIM));
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(egui::Label::new(RichText::new(left)).truncate());
                        });
                    });
                });
            });
    }

    /// The colour a block has on the map (a mid shade of its palette colour).
    fn block_color(&self, b: Block) -> Option<Color32> {
        let t = self.tree.as_ref()?;
        let id = match b {
            Block::Entry(i) | Block::Group(i) => i,
            Block::FreeSpace => return Some(Color32::BLACK),
            Block::MiscUsed => return Some(Color32::from_gray(85)),
            Block::FreedSpace => return Some(Color32::from_gray(127)),
        };
        if !t.is_ancestor(self.visible, id) {
            return None;
        }
        let chain = t.chain(self.visible, id);
        let (folder, depth) = match b {
            Block::Group(i) => (i, chain.len().saturating_sub(1) as u32),
            _ => (t.entries[id as usize].parent, chain.len().saturating_sub(2) as u32),
        };
        let top = if chain.len() >= 2 { chain[1] } else { tree::NONE };
        let painted = colors::Painted { id, entry: &t.entries[id as usize], folder, depth, top_folder: top };
        let cols = colors::colors_for(self.settings.mapping, self.settings.palette);
        let ctx = &self.map_ctx.as_ref()?.1;
        let i = colors::color_index(t, &painted, self.settings.mapping, ctx, cols.len());
        let shade = colors::gradient_table(&cols[i..=i], self.settings.gradient)[0][160];
        Some(Color32::from_rgb(shade[0], shade[1], shade[2]))
    }

    fn control_panel(&mut self, ctx: &egui::Context) {
        if !self.panel_open {
            return;
        }
        egui::SidePanel::right("panel")
            .resizable(false)
            .exact_width(340.0)
            .frame(egui::Frame::new().fill(theme::SURFACE).inner_margin(theme::S3))
            .show(ctx, |ui| {
                let si = self.tab.section();
                let sec = &SECTIONS[si];
                ui.horizontal(|ui| {
                    ui.label(RichText::new(sec.title).size(theme::TITLE).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if tool(ui, theme::Icon::Close, "Cerrar el panel", true) {
                            self.panel_open = false;
                        }
                    });
                });
                ui.add_space(theme::S2);
                if sec.tabs.len() > 1 {
                    let cart = self.cart.len();
                    segmented(ui, sec.tabs, &mut self.tab, |t| {
                        if t == Tab::Cart && cart > 0 {
                            format!("Carrito ({})", cart)
                        } else {
                            t.label().to_string()
                        }
                    });
                    ui.add_space(theme::S3);
                }
                self.last_tab[si] = self.tab;
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match self.tab {
                    Tab::Info => self.info_tab(ui),
                    Tab::Display => self.display_tab(ui),
                    Tab::Focus => self.focus_tab(ui),
                    Tab::Largest => self.largest_tab(ui),
                    Tab::Changes => self.changes_tab(ui),
                    Tab::Clean => self.clean_tab(ui),
                    Tab::Dupes => self.dupes_tab(ui),
                    Tab::Forgotten => self.forgotten_tab(ui),
                    Tab::Cart => self.cart_tab(ui),
                    Tab::Compare => self.compare_tab(ui),
                });
            });
    }

    fn info_tab(&mut self, ui: &mut egui::Ui) {
        let Some(t) = &self.tree else { return };
        let b10 = self.base10();
        let i = &t.info;
        let scanned = t.entries[0].size;
        let misc = i.volume_size.saturating_sub(i.free_space).saturating_sub(scanned).saturating_sub(i.freed_space);
        egui::Grid::new("info").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
            row(ui, "Unidad:", &i.volume_name);
            row(ui, "Carpeta:", &i.root_path.to_string_lossy());
            row(ui, "Tiempo de escaneo:", &util::format_date_secs(i.scan_time));
            row(ui, "Tamaño de los archivos:", if i.physical { "Físico" } else { "Lógico" });
            row(ui, "Tamaño unidad:", &util::format_size(i.volume_size, b10));
            row(ui, "Tamaño de los archivos escaneados:", &util::format_size(scanned, b10));
            row(ui, "Espacio usado misceláneo:", &util::format_size(misc, b10));
            row(ui, "Espacio libre inicial:", &util::format_size(i.free_space, b10));
            row(ui, "Espacio liberado:", &util::format_size(i.freed_space, b10));
            row(ui, "Nº de archivos escaneados:", &t.entries[0].num_files.saturating_add(i.deleted_files).to_string());
            row(ui, "Nº de archivos eliminados:", &i.deleted_files.to_string());
            if !i.skipped.is_empty() {
                row(ui, "Carpetas omitidas:", &i.skipped.len().to_string());
            }
        });
        if !i.skipped.is_empty() {
            ui.add_space(6.0);
            ui.label(RichText::new("Omitidas por no responder (no se ven en el mapa):").small().color(theme::TEXT_DIM));
            for p in &i.skipped {
                ui.label(RichText::new(p.to_string_lossy()).small());
            }
        }
        ui.add_space(10.0);
        if !i.demo && ui.button("Exportar imagen…").clicked() {
            self.save_image();
        }
    }

    fn display_tab(&mut self, ui: &mut egui::Ui) {
        let before = self.settings.clone();
        egui::Grid::new("disp").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
            ui.label("Mostrar:");
            egui::ComboBox::from_id_salt("mostrar")
                .selected_text(view::DRAW_ITEMS.iter().find(|(d, _)| *d == self.settings.draw_items).unwrap().1)
                .show_ui(ui, |ui| {
                    for (d, n) in view::DRAW_ITEMS {
                        ui.selectable_value(&mut self.settings.draw_items, *d, *n);
                    }
                });
            ui.end_row();
            ui.label("Color por:");
            egui::ComboBox::from_id_salt("colorpor").selected_text(colors::mapping_name(self.settings.mapping)).show_ui(ui, |ui| {
                for (m, n) in colors::MAPPINGS {
                    ui.selectable_value(&mut self.settings.mapping, *m, *n);
                }
            });
            ui.end_row();
            ui.label("Paleta:");
            egui::ComboBox::from_id_salt("paleta").selected_text(colors::PALETTES[self.settings.palette].name).show_ui(ui, |ui| {
                for (i, p) in colors::PALETTES.iter().enumerate() {
                    ui.selectable_value(&mut self.settings.palette, i, p.name);
                }
            });
            ui.end_row();
            ui.label("Sombreado:");
            ui.add(egui::Slider::new(&mut self.settings.gradient, 0.0..=1.0).show_value(false));
            ui.end_row();
        });
        ui.add_space(6.0);
        ui.checkbox(&mut self.settings.show_entire_volume, "Mostrar la unidad completa");
        ui.checkbox(&mut self.show_labels, "Nombre y tamaño en los bloques grandes");
        ui.checkbox(&mut self.show_thumbs, "Miniaturas en los bloques grandes (fotos, vídeos, PDF)");
        ui.add_space(8.0);
        // Palette colours with their meaning.
        if let Some(t) = &self.tree {
            let cols = colors::colors_for(self.settings.mapping, self.settings.palette);
            let ctx = colors::context_for(t, self.visible, self.settings.mapping);
            let shades = colors::gradient_table(cols, self.settings.gradient);
            let n = cols.len();
            if self.settings.mapping == Mapping::Change && t.change.is_none() {
                ui.label(
                    RichText::new("Aún no hay comparación: elige un escaneo anterior en la pestaña Cambios.")
                        .small()
                        .color(theme::TEXT_DIM),
                );
            }
            for (i, s) in shades.iter().enumerate().rev() {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::new(40.0, 16.0), Sense::hover());
                    let p = ui.painter();
                    let steps = 20;
                    for k in 0..steps {
                        let idx = 255 - k * 255 / steps;
                        let c = s[idx];
                        let x0 = r.left() + r.width() * k as f32 / steps as f32;
                        let x1 = r.left() + r.width() * (k + 1) as f32 / steps as f32;
                        p.rect_filled(
                            Rect::from_min_max(Pos2::new(x0, r.top()), Pos2::new(x1, r.bottom())),
                            0.0,
                            Color32::from_rgb(c[0], c[1], c[2]),
                        );
                    }
                    if let Some(text) = colors::legend(self.settings.mapping, i, n, &ctx, self.base10()) {
                        ui.label(RichText::new(text).size(11.0));
                    }
                });
            }
        }
        // "Cambios" only means something for this scan, so it is not remembered.
        if before.mapping != self.settings.mapping && self.settings.mapping != Mapping::Change {
            self.prefs.mapping = colors::mapping_key(self.settings.mapping).into();
            self.prefs.save();
        }
        if before.palette != self.settings.palette {
            self.prefs.palette = colors::PALETTES[self.settings.palette].key.into();
            self.prefs.save();
        }
    }

    /// The 50 biggest files of the folder in view; a click finds one on the map.
    fn largest_tab(&mut self, ui: &mut egui::Ui) {
        self.ensure_map_ctx();
        let Some(t) = &self.tree else { return };
        let key = (self.visible, self.version);
        if self.largest.as_ref().map(|(k, _)| *k != key).unwrap_or(true) {
            self.largest = Some((key, t.largest_files(self.visible, LARGEST_COUNT)));
        }
        let list = self.largest.as_ref().map(|(_, l)| l.clone()).unwrap_or_default();
        let b10 = self.prefs.base10;
        let folder_size = t.entries[self.visible as usize].size.max(1);
        ui.label(RichText::new(format!("Los {} archivos más grandes de «{}»", list.len(), t.entries[self.visible as usize].name)).strong());
        if let Some(&first) = list.first() {
            let sum: u64 = list.iter().map(|&k| t.entries[k as usize].size).sum();
            ui.label(
                RichText::new(format!(
                    "Juntos ocupan {} ({:.0} % de la carpeta)",
                    util::format_size(sum, b10),
                    sum as f64 * 100.0 / folder_size as f64
                ))
                .small()
                .color(theme::TEXT_DIM),
            );
            ui.label(RichText::new("Clic: verlo en el mapa · Doble clic: mostrar en Finder").small().color(theme::TEXT_DIM));
            ui.add_space(6.0);
            let biggest = t.entries[first as usize].size.max(1) as f32;
            let selected = self.selected_entry();
            let mut clicked: Option<u32> = None;
            let mut reveal: Option<u32> = None;
            for (n, &k) in list.iter().enumerate() {
                let e = &t.entries[k as usize];
                let w = ui.available_width().min(PANEL_CONTENT_W);
                let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 34.0), Sense::click());
                let swatch = self.block_color(Block::Entry(k)).unwrap_or(theme::TEXT_DIM);
                let p = ui.painter();
                let is_sel = selected == Some(k);
                if is_sel {
                    p.rect_filled(r, 4.0, theme::RAISED);
                    p.rect_filled(Rect::from_min_size(r.min, Vec2::new(3.0, r.height())), 1.0, theme::ACCENT);
                } else if resp.hovered() {
                    p.rect_filled(r, 4.0, theme::RAISED);
                }
                let bar_w = (w - 34.0) * (e.size as f32 / biggest);
                let bar = Rect::from_min_size(Pos2::new(r.left() + 28.0, r.bottom() - 8.0), Vec2::new(bar_w.max(2.0), 4.0));
                p.rect_filled(bar, 2.0, if is_sel { theme::ACCENT } else { theme::LINE });
                p.rect_filled(Rect::from_min_size(Pos2::new(r.left() + 9.0, r.top() + 7.0), Vec2::splat(10.0)), 2.0, swatch);
                let _ = n;
                let size_text = util::format_size(e.size, b10);
                let size_g = p.layout_no_wrap(size_text, egui::FontId::proportional(theme::BODY), theme::TEXT);
                let name_max = (w - 40.0 - size_g.size().x).max(20.0);
                let mut job = egui::text::LayoutJob::single_section(
                    e.name.clone(),
                    egui::TextFormat { font_id: egui::FontId::proportional(theme::BODY), color: theme::TEXT, ..Default::default() },
                );
                job.wrap =
                    egui::text::TextWrapping { max_width: name_max, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
                let name_g = p.layout_job(job);
                p.galley(Pos2::new(r.left() + 28.0, r.top() + 4.0), name_g, theme::TEXT);
                let sx = r.right() - 4.0 - size_g.size().x;
                p.galley(Pos2::new(sx, r.top() + 4.0), size_g, theme::TEXT);
                let resp = resp.on_hover_text(t.relative_path(k, ROOT));
                if resp.double_clicked() {
                    reveal = Some(k);
                } else if resp.clicked() {
                    clicked = Some(k);
                }
            }
            if let Some(k) = clicked {
                self.show_on_map(k);
            }
            if let Some(k) = reveal {
                self.show_on_map(k);
                if let Some(p) = self.selected_path() {
                    util::reveal_item(&p);
                }
            }
        } else {
            ui.label(RichText::new("Esta carpeta no tiene archivos").color(theme::TEXT_DIM));
        }
    }

    /// Select and lock the block that shows `id` (the file itself, its
    /// group of files, or the nearest folder or package drawn as one block).
    fn show_on_map(&mut self, id: u32) {
        if let Some(t) = &self.tree {
            if !t.is_ancestor(self.visible, id) {
                self.visible = ROOT;
                self.settings.display_depth = None;
            }
        }
        let Some(t) = &self.tree else { return };
        let (w, h, _) = self.view_px;
        let parent = t.entries[id as usize].parent;
        let mut candidates = vec![Block::Entry(id)];
        if parent != tree::NONE {
            candidates.push(Block::Group(parent));
        }
        let mut cur = parent;
        while cur != tree::NONE && cur != self.visible {
            candidates.push(Block::Entry(cur));
            cur = t.entries[cur as usize].parent;
        }
        if let Some(b) = candidates.into_iter().find(|b| view::block_is_drawn(t, self.visible, &self.settings, w, h, *b)) {
            self.block = Some(b);
            self.focus_up = 0;
            self.locked = true;
            self.nav_point = None;
        }
    }

    // ---- cleanup: changes, known junk, duplicates, forgotten files --------

    fn is_demo(&self) -> bool {
        self.tree.as_ref().map(|t| t.info.demo).unwrap_or(true)
    }

    /// Select and lock a folder on the map: a block inside it, with the
    /// selection moved up to the folder itself. Files go to show_on_map.
    fn select_on_map(&mut self, id: u32) {
        let Some(t) = &self.tree else { return };
        if !t.entries[id as usize].is_dir {
            self.show_on_map(id);
            return;
        }
        // The folder must be inside the view, and not be the view itself.
        if t.is_ancestor(id, self.visible) {
            let p = t.entries[id as usize].parent;
            self.visible = if p == tree::NONE { ROOT } else { p };
            self.settings.display_depth = None;
        } else if !t.is_ancestor(self.visible, id) {
            self.visible = ROOT;
            self.settings.display_depth = None;
        }
        let (w, h, _) = self.view_px;
        let walker = view::Walker { tree: t, visible: self.visible, s: &self.settings };
        let mut found: Option<Block> = None;
        walker.root_rect_walk(R { x: 0.0, y: 0.0, w, h }, &mut |v| {
            if found.is_some() {
                return false;
            }
            match v {
                view::Visit::Folder(f, _) => t.is_ancestor(*f, id) || t.is_ancestor(id, *f),
                view::Visit::Leaf(b, _, _) => {
                    if let Block::Entry(i) | Block::Group(i) = b {
                        if t.is_ancestor(id, *i) {
                            found = Some(*b);
                        }
                    }
                    true
                }
            }
        });
        let Some(b) = found else { return };
        let leaf = match b {
            Block::Entry(i) | Block::Group(i) => i,
            _ => return,
        };
        let chain = t.chain(self.visible, leaf);
        if let Some(pos) = chain.iter().position(|&c| c == id) {
            self.block = Some(b);
            self.focus_up = chain.len() - 1 - pos;
            self.locked = true;
            self.nav_point = None;
        }
    }

    /// Ask before moving `ids` to the Trash.
    fn ask_trash(&mut self, ids: Vec<u32>, what: &str) {
        if ids.is_empty() || self.is_demo() || self.trash_job.is_some() {
            return;
        }
        self.pending_clean = Some(PendingClean { ids, what: what.to_string() });
    }

    fn start_trash(&mut self, ids: Vec<u32>) {
        let Some(t) = &self.tree else { return };
        let paths: Vec<PathBuf> = ids.iter().map(|&i| t.path_of(i)).collect();
        let handle = std::thread::spawn(move || util::trash_items(&paths));
        self.trash_job = Some(TrashJob { ids, handle });
    }

    /// Pick up finished helper threads (Trash moves, duplicate search).
    fn poll_jobs(&mut self, ctx: &egui::Context) {
        self.apply_live(ctx);
        if let Some((_, _, h)) = &self.compare_job {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            if h.is_finished() {
                let (_, _, h) = self.compare_job.take().unwrap();
                if let Some(b) = h.join().ok().flatten() {
                    self.set_compare(b)
                }
            }
        }
        if self.trash_job.is_some() || self.dup_job.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        if self.trash_job.as_ref().map(|j| j.handle.is_finished()).unwrap_or(false) {
            let job = self.trash_job.take().unwrap();
            let res = job.handle.join().unwrap_or_default();
            let b10 = self.base10();
            if let Some(t) = self.tree.as_mut() {
                let (mut moved, mut bytes, mut failed) = (0u64, 0u64, 0u64);
                let mut undo = Vec::new();
                for (&id, where_to) in job.ids.iter().zip(res) {
                    let Some(trashed) = where_to else {
                        failed += 1;
                        continue;
                    };
                    if !t.entries[id as usize].removed {
                        let e = &t.entries[id as usize];
                        let files = if e.is_dir { e.num_files } else { 1 };
                        let orig = t.path_of(id);
                        let size = t.remove(id);
                        bytes += size;
                        moved += 1;
                        if !trashed.as_os_str().is_empty() {
                            undo.push(Trashed { orig, trashed, size, files });
                        }
                    }
                }
                self.cart.retain(|&i| !t.entries[i as usize].removed);
                self.message_undo = !undo.is_empty();
                self.last_trash = if undo.is_empty() { None } else { Some(undo) };
                // The folder in view may have gone with them.
                let mut cur = self.visible;
                while cur != tree::NONE {
                    if t.entries[cur as usize].removed {
                        self.visible = ROOT;
                        break;
                    }
                    cur = t.entries[cur as usize].parent;
                }
                self.block = None;
                self.focus_up = 0;
                self.locked = false;
                self.version += 1;
                let mut msg = format!(
                    "Movido a la Papelera: {} ({} {}).",
                    util::format_size(bytes, b10),
                    moved,
                    if moved == 1 { "elemento" } else { "elementos" }
                );
                if failed > 0 {
                    msg += &format!(" No se pudieron mover {}: puede que estén en uso o que la app no tenga permiso.", failed);
                }
                msg += " El espacio se libera al vaciar la Papelera.";
                self.message = Some(msg);
            }
        }
        if self.dup_job.as_ref().map(|j| j.handle.is_finished()).unwrap_or(false) {
            let job = self.dup_job.take().unwrap();
            if let Ok(Some(groups)) = job.handle.join() {
                self.dups = Some((job.top, groups));
                self.dup_sel.clear();
            }
        }
    }

    /// Items highlighted on the map for the cleanup tab that is open.
    fn overlay_ids(&self) -> Option<HashSet<u32>> {
        let t = self.tree.as_ref()?;
        let alive = |i: &u32| !t.entries[*i as usize].removed;
        if !self.panel_open {
            return (!self.cart.is_empty()).then(|| self.cart.iter().copied().filter(alive).collect());
        }
        match self.tab {
            Tab::Clean => self.junk.as_ref().map(|(_, f)| f.iter().map(|f| f.id).filter(alive).collect()),
            Tab::Dupes => self.dups.as_ref().map(|(_, g)| g.iter().flat_map(|g| g.ids.iter().copied()).filter(alive).collect()),
            Tab::Forgotten => self.forg.as_ref().map(|(_, (l, _, _))| l.iter().copied().filter(alive).collect()),
            _ => None,
        }
        .or_else(|| (!self.cart.is_empty()).then(|| self.cart.iter().copied().filter(alive).collect()))
    }

    /// The item a cart action applies to: the selection, unless it is the
    /// loose files of a folder (they are not one thing on disk).
    fn cart_target(&self) -> Option<u32> {
        if self.focus_up == 0 && matches!(self.block, Some(Block::Group(_))) {
            return None;
        }
        let id = self.selected_entry()?;
        (id != ROOT).then_some(id)
    }

    /// Put an item in the cart or take it out. A folder replaces anything
    /// of its own already there; an item inside a folder in the cart is
    /// already covered.
    fn cart_toggle(&mut self, id: u32) {
        let Some(t) = &self.tree else { return };
        if t.info.demo && self.screenshot.is_none() {
            return;
        }
        if let Some(pos) = self.cart.iter().position(|&i| i == id) {
            self.cart.remove(pos);
            return;
        }
        if self.cart.iter().any(|&c| t.is_ancestor(c, id)) {
            return;
        }
        self.cart.retain(|&c| !t.is_ancestor(id, c));
        self.cart.push(id);
    }

    fn cart_tab(&mut self, ui: &mut egui::Ui) {
        let b10 = self.base10();
        let Some(t) = &self.tree else { return };
        ui.label(RichText::new("Carrito").size(theme::TITLE).strong());
        ui.label(
            RichText::new(
                "Junta aquí lo que quieres quitar y muévelo todo de una vez. Añade con ⌘clic en el mapa o con el menú del botón derecho.",
            )
            .small()
            .color(theme::TEXT_DIM),
        );
        ui.add_space(theme::S2);
        let items: Vec<u32> = self.cart.iter().copied().filter(|&i| !t.entries[i as usize].removed).collect();
        if items.is_empty() {
            ui.label(RichText::new("El carrito está vacío.").color(theme::TEXT_DIM));
            if self.last_trash.is_some() && ui.button("Deshacer el último «Mover a la Papelera»").clicked() {
                self.undo_trash();
            }
            return;
        }
        let total: u64 = items.iter().map(|&i| t.entries[i as usize].size).sum();
        let files: u64 = items.iter().map(|&i| if t.entries[i as usize].is_dir { t.entries[i as usize].num_files } else { 1 }).sum();
        ui.horizontal(|ui| {
            ui.label(RichText::new(util::format_size(total, b10)).size(theme::DISPLAY).strong().color(theme::ACCENT));
            ui.label(format!(
                "en {} {} ({} archivos)",
                items.len(),
                if items.len() == 1 { "elemento" } else { "elementos" },
                util::group_digits(files)
            ));
        });
        ui.add_space(theme::S2);
        let mut trash = false;
        let mut empty = false;
        let ok = !t.info.demo && self.trash_job.is_none();
        let resp = theme::action(ui, ok, "Mover todo a la Papelera");
        let resp = if t.info.demo { resp.on_disabled_hover_text("No disponible en la carpeta de ejemplo") } else { resp };
        if resp.clicked() {
            trash = true;
        }
        ui.horizontal(|ui| {
            if ui.small_button("Vaciar el carrito").clicked() {
                empty = true;
            }
        });
        ui.add_space(theme::S3);
        let sel = self.selected_entry();
        let mut remove: Option<u32> = None;
        let mut select: Option<u32> = None;
        for &k in &items {
            let e = &t.entries[k as usize];
            let mut on = true;
            let title = if e.is_dir { format!("{}/", e.name) } else { e.name.clone() };
            let (resp, toggled) =
                list_row(ui, &title, &parent_path(t, k), &util::format_size(e.size, b10), theme::TEXT, Some(&mut on), sel == Some(k));
            if toggled {
                remove = Some(k);
            } else if resp.on_hover_text(format!("{}\nQuita la marca para sacarlo del carrito", t.relative_path(k, ROOT))).clicked() {
                select = Some(k);
            }
        }
        if let Some(k) = remove {
            self.cart.retain(|&i| i != k);
        }
        if let Some(k) = select {
            self.select_on_map(k);
        }
        if empty {
            self.cart.clear();
        }
        if trash {
            self.ask_trash(items, "Carrito");
        }
    }

    fn choose_compare(&mut self) {
        if self.tree.is_none() || self.compare_job.is_some() {
            return;
        }
        if let Some(p) = rfd::FileDialog::new().set_title("Comparar con otra carpeta").pick_folder() {
            let progress = Progress::new();
            let p2 = progress.clone();
            let path = p.clone();
            let physical = self.prefs.physical;
            let h = std::thread::spawn(move || tree::scan(&path, physical, &p2));
            self.compare_job = Some((p, progress, h));
            self.panel_open = true;
            self.tab = Tab::Compare;
        }
    }

    /// Show `b` at the right of the main tree, both coloured by difference.
    fn set_compare(&mut self, mut b: Tree) {
        self.close_compare();
        let Some(a) = self.tree.as_mut() else { return };
        let diff_a = Diff::between(&Snapshot::from_tree(&b), a);
        let diff_b = Diff::between(&Snapshot::from_tree(a), &b);
        a.change = Some(diff_a.class.clone());
        b.change = Some(diff_b.class.clone());
        let mapping_before =
            if self.settings.mapping == Mapping::Change { colors::mapping_from_key(&self.prefs.mapping) } else { self.settings.mapping };
        self.settings.mapping = Mapping::Change;
        self.changes = None;
        self.visible = ROOT;
        self.version += 1;
        self.other = Some(Other { tree: b, visible: ROOT, texture: None, key: None, diff_a, diff_b, mapping_before });
    }

    fn close_compare(&mut self) {
        let Some(o) = self.other.take() else { return };
        if let Some(t) = self.tree.as_mut() {
            t.change = None;
        }
        self.settings.mapping = o.mapping_before;
        self.version += 1;
    }

    fn ensure_other_texture(&mut self, ctx: &egui::Context, w: usize, h: usize) {
        let settings = format!("{:?}", self.settings);
        let Some(o) = self.other.as_mut() else { return };
        let key = (w, h, o.visible, settings);
        if o.key.as_ref() == Some(&key) && o.texture.is_some() {
            return;
        }
        let r = view::render(&o.tree, o.visible, &self.settings, w, h);
        let img = egui::ColorImage::from_rgba_unmultiplied([r.w, r.h], &r.rgba);
        match &mut o.texture {
            Some(tex) => tex.set(img, egui::TextureOptions::NEAREST),
            None => o.texture = Some(ctx.load_texture("mapa-b", img, egui::TextureOptions::NEAREST)),
        }
        o.key = Some(key);
    }

    fn compare_tab(&mut self, ui: &mut egui::Ui) {
        let b10 = self.base10();
        ui.label(RichText::new("Comparar dos carpetas").size(theme::TITLE).strong());
        ui.label(
            RichText::new(
                "Por ejemplo tu carpeta y su copia de seguridad, o dos discos. Se comparan por ruta: mismo nombre en el mismo sitio.",
            )
            .small()
            .color(theme::TEXT_DIM),
        );
        ui.add_space(theme::S2);
        if let Some((p, progress, _)) = &self.compare_job {
            ui.label(format!("Escaneando {}…", p.display()));
            let w = ui.available_width().min(PANEL_CONTENT_W);
            let (bar, _) = ui.allocate_exact_size(Vec2::new(w, 6.0), Sense::hover());
            ui.painter().rect_filled(bar, 3.0, theme::RAISED);
            ui.painter().rect_filled(
                Rect::from_min_size(bar.min, Vec2::new(bar.width() * progress.fraction() as f32, bar.height())),
                3.0,
                theme::ACCENT,
            );
            ui.add_space(theme::S2);
            if ui.button("Cancelar").clicked() {
                progress.cancel.store(true, Ordering::Relaxed);
            }
            return;
        }
        let mut close = false;
        let mut pick = false;
        let mut select: Option<u32> = None;
        {
            let (Some(a), Some(o)) = (&self.tree, &self.other) else {
                if ui.add_enabled(self.tree.is_some(), theme::primary("Elegir la otra carpeta…")).clicked() {
                    pick = true;
                }
                if pick {
                    self.choose_compare();
                }
                return;
            };
            let b = &o.tree;
            egui::Grid::new("comparar-quien").num_columns(2).spacing([10.0, 4.0]).show(ui, |ui| {
                row(ui, "A (izquierda):", &format!("{} · {}", a.entries[0].name, util::format_size(a.entries[0].size, b10)));
                row(ui, "B (derecha):", &format!("{} · {}", b.entries[0].name, util::format_size(b.entries[0].size, b10)));
            });
            ui.add_space(theme::S2);
            let diff = a.entries[0].size as i64 - b.entries[0].size as i64;
            ui.horizontal(|ui| {
                ui.label(RichText::new(signed_size(diff, b10)).size(theme::DISPLAY).strong().color(theme::ACCENT));
                ui.label("A respecto a B");
            });
            let resized = o
                .diff_a
                .class
                .iter()
                .enumerate()
                .filter(|(i, c)| !a.entries[*i].is_dir && matches!(**c, snapshot::GREW | snapshot::SHRANK))
                .count();
            egui::Grid::new("comparar-resumen").num_columns(2).spacing([10.0, 4.0]).show(ui, |ui| {
                row(
                    ui,
                    "Solo en A:",
                    &format!("{} archivos · {}", util::group_digits(o.diff_a.new_files), util::format_size(o.diff_a.new_bytes, b10)),
                );
                row(
                    ui,
                    "Solo en B:",
                    &format!("{} archivos · {}", util::group_digits(o.diff_b.new_files), util::format_size(o.diff_b.new_bytes, b10)),
                );
                row(ui, "Distinto tamaño:", &format!("{} archivos", util::group_digits(resized as u64)));
            });
            ui.add_space(theme::S2);
            ui.horizontal_wrapped(|ui| {
                for (i, name) in ["Solo en este lado", "Más grande aquí", "Igual", "Más pequeño aquí"].iter().enumerate() {
                    let [r, g, bl] = colors::rgb_of(colors::CHANGE_COLORS[i]);
                    let (sw, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                    ui.painter().rect_filled(sw, 2.0, Color32::from_rgb(r, g, bl));
                    ui.label(RichText::new(*name).small());
                }
            });
            ui.add_space(theme::S2);
            if ui.button("Cerrar comparación").clicked() {
                close = true;
            }
            ui.add_space(theme::S3);
            let sel = self.selected_entry();
            let lists: [(&str, &snapshot::Diff); 2] = [("Solo en B (falta en A)", &o.diff_a), ("Solo en A (falta en B)", &o.diff_b)];
            for (title, d) in lists {
                if d.gone.is_empty() {
                    continue;
                }
                ui.label(RichText::new(title).strong());
                ui.add_space(theme::S1);
                for g in d.gone.iter().take(15) {
                    let (name, parent) = match g.path.rsplit_once('/') {
                        Some((p, n)) => (n.to_string(), p.to_string()),
                        None => (g.path.clone(), String::new()),
                    };
                    let name = if g.is_dir { format!("{}/", name) } else { name };
                    list_row(ui, &name, &parent, &util::format_size(g.size, b10), theme::TEXT, None, false);
                }
                ui.add_space(theme::S3);
            }
            if !o.diff_a.grew_files.is_empty() {
                ui.label(RichText::new("Más grandes en A que en B").strong());
                ui.add_space(theme::S1);
                for &k in o.diff_a.grew_files.iter().filter(|&&k| o.diff_a.class[k as usize] == snapshot::GREW).take(15) {
                    let e = &a.entries[k as usize];
                    let (resp, _) = list_row(
                        ui,
                        &e.name,
                        &parent_path(a, k),
                        &signed_size(o.diff_a.delta[k as usize], b10),
                        theme::ACCENT,
                        None,
                        sel == Some(k),
                    );
                    if resp.on_hover_text(a.relative_path(k, ROOT)).clicked() {
                        select = Some(k);
                    }
                }
            }
        }
        if close {
            self.close_compare();
        }
        if let Some(k) = select {
            self.show_on_map(k);
        }
    }

    /// Put the items of the last move to the Trash back where they were.
    fn undo_trash(&mut self) {
        let Some(items) = self.last_trash.take() else { return };
        let (mut back, mut failed) = (0u64, Vec::new());
        let mut parents: Vec<PathBuf> = Vec::new();
        for it in &items {
            match util::put_back(&it.trashed, &it.orig) {
                Ok(()) => {
                    back += 1;
                    if let Some(t) = self.tree.as_mut() {
                        t.info.freed_space = t.info.freed_space.saturating_sub(it.size);
                        t.info.deleted_files = t.info.deleted_files.saturating_sub(it.files);
                    }
                    if let Some(p) = it.orig.parent() {
                        if !parents.iter().any(|q| q == p) {
                            parents.push(p.to_path_buf());
                        }
                    }
                }
                Err(e) => {
                    failed.push(format!("{}: {}", it.orig.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(), e))
                }
            }
        }
        // Read the folders they went back to.
        for p in parents {
            let Some(t) = self.tree.as_ref() else { break };
            let Ok(rel) = p.strip_prefix(&t.info.root_path) else { continue };
            let rel: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect();
            let Some(id) = t.find_rel(&rel) else { continue };
            if let Some(l) = tree::list_folder(&p) {
                let new = self.tree.as_mut().unwrap().refresh_dir(id, l);
                for n in new {
                    let mut r = rel.clone();
                    r.push(n);
                    self.start_sub_scan(r);
                }
            }
        }
        self.version += 1;
        let mut msg = format!("Devuelto a su sitio: {} {}.", back, if back == 1 { "elemento" } else { "elementos" });
        if !failed.is_empty() {
            msg += &format!(" No se pudo devolver: {}.", failed.join("; "));
        }
        self.message = Some(msg);
        self.message_undo = false;
    }

    fn ensure_changes(&mut self) {
        let Some(t) = &self.tree else { return };
        if self.changes.is_some() {
            return;
        }
        let demo = t.info.demo;
        let snaps: Vec<SnapMeta> = if demo {
            Vec::new()
        } else {
            snapshot::list(&t.info.root_path).into_iter().filter(|m| m.scan_time < t.info.scan_time - 1.0).collect()
        };
        let has = !snaps.is_empty();
        self.changes = Some(Changes { snaps, chosen: None, diff: None, mapping_before: None });
        // Compare with the latest earlier scan straight away.
        if demo {
            self.compare(None);
        } else if has {
            self.compare(Some(0));
        }
    }

    /// Compare the tree with a saved scan (None: the demo's made-up one).
    fn compare(&mut self, idx: Option<usize>) {
        let base = match idx {
            None => match &self.tree {
                Some(t) => snapshot::demo_base(t),
                None => return,
            },
            Some(i) => {
                let Some(file) = self.changes.as_ref().and_then(|c| c.snaps.get(i)).map(|m| m.file.clone()) else { return };
                match Snapshot::load(&file) {
                    Some(s) => s,
                    None => {
                        self.message = Some("No se pudo leer ese escaneo guardado.".into());
                        return;
                    }
                }
            }
        };
        let Some(t) = &self.tree else { return };
        let diff = Diff::between(&base, t);
        let class = diff.class.clone();
        if let Some(t) = self.tree.as_mut() {
            t.change = Some(class);
        }
        self.version += 1;
        if let Some(c) = self.changes.as_mut() {
            c.chosen = idx;
            c.diff = Some(diff);
            if c.mapping_before.is_none() && self.settings.mapping != Mapping::Change {
                c.mapping_before = Some(self.settings.mapping);
                self.settings.mapping = Mapping::Change;
            }
        }
    }

    fn changes_tab(&mut self, ui: &mut egui::Ui) {
        if self.other.is_some() {
            ui.label(RichText::new("Qué cambió desde otro escaneo").size(theme::TITLE).strong());
            ui.label(
                RichText::new(
                    "Ahora el mapa compara dos carpetas. Cierra la comparación (pestaña Comparar) para ver los cambios en el tiempo.",
                )
                .color(theme::TEXT_DIM),
            );
            return;
        }
        self.ensure_changes();
        let b10 = self.base10();
        let mut pick: Option<Option<usize>> = None;
        let mut paint: Option<bool> = None;
        let mut select: Option<u32> = None;
        {
            let Some(t) = &self.tree else { return };
            let Some(c) = &self.changes else { return };
            ui.label(RichText::new("Qué cambió desde otro escaneo").size(theme::TITLE).strong());
            ui.add_space(theme::S1);
            if !t.info.demo && c.snaps.is_empty() {
                ui.label(RichText::new("Cada escaneo se guarda solo. Cuando vuelvas a escanear esta carpeta otro día, aquí verás qué creció, qué es nuevo y qué desapareció.").color(theme::TEXT_DIM));
                ui.add_space(theme::S2);
                ui.label(RichText::new(format!("Carpeta: {}", t.info.root_path.display())).small().color(theme::TEXT_DIM));
                return;
            }
            let now = t.info.scan_time;
            let ago = |when: f64| {
                let d = ((now - when) / 86_400.0).round() as i64;
                match d {
                    0 => "hoy".to_string(),
                    1 => "hace 1 día".to_string(),
                    d => format!("hace {} días", d),
                }
            };
            ui.horizontal(|ui| {
                ui.label("Comparar con:");
                let current = match (c.chosen, &c.diff) {
                    (Some(i), _) => {
                        c.snaps.get(i).map(|m| format!("{} · {}", util::format_date(m.scan_time), ago(m.scan_time))).unwrap_or_default()
                    }
                    (None, Some(d)) => format!("Ejemplo · {}", ago(d.base_time)),
                    _ => "—".into(),
                };
                egui::ComboBox::from_id_salt("comparar").selected_text(current).width(200.0).show_ui(ui, |ui| {
                    if t.info.demo && ui.selectable_label(true, "Escaneo de ejemplo de hace 30 días").clicked() {
                        pick = Some(None);
                    }
                    for (i, m) in c.snaps.iter().enumerate() {
                        let text =
                            format!("{} · {} · {}", util::format_date(m.scan_time), ago(m.scan_time), util::format_size(m.total, b10));
                        if ui.selectable_label(c.chosen == Some(i), text).clicked() {
                            pick = Some(Some(i));
                        }
                    }
                });
            });
            let Some(d) = &c.diff else { return };
            ui.add_space(theme::S3);
            let grow = d.now_total as i64 - d.base_total as i64;
            let col = if grow > 0 { theme::DANGER } else { theme::GOOD };
            ui.horizontal(|ui| {
                ui.label(RichText::new(signed_size(grow, b10)).size(theme::DISPLAY).strong().color(col));
                ui.label(
                    RichText::new(format!(
                        "antes {} · ahora {}",
                        util::format_size(d.base_total, b10),
                        util::format_size(d.now_total, b10)
                    ))
                    .color(theme::TEXT_DIM),
                );
            });
            ui.label(
                RichText::new(format!("desde el escaneo del {} ({})", util::format_date(d.base_time), ago(d.base_time)))
                    .small()
                    .color(theme::TEXT_DIM),
            );
            ui.add_space(theme::S2);
            egui::Grid::new("resumen-cambios").num_columns(2).spacing([10.0, 4.0]).show(ui, |ui| {
                row(ui, "Archivos nuevos:", &format!("{} · {}", util::group_digits(d.new_files), util::format_size(d.new_bytes, b10)));
                row(ui, "Ya no están:", &format!("{} · {}", util::group_digits(d.gone_count), util::format_size(d.gone_bytes, b10)));
            });
            ui.add_space(theme::S2);
            let mut on = self.settings.mapping == Mapping::Change;
            if ui.checkbox(&mut on, "Colorear el mapa por cambios").changed() {
                paint = Some(on);
            }
            ui.horizontal_wrapped(|ui| {
                for (i, name) in colors::CHANGE_NAMES.iter().enumerate() {
                    let [r, g, b] = colors::rgb_of(colors::CHANGE_COLORS[i]);
                    let (sw, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                    ui.painter().rect_filled(sw, 2.0, Color32::from_rgb(r, g, b));
                    ui.label(RichText::new(*name).small());
                    ui.add_space(theme::S1);
                }
            });
            ui.add_space(theme::S4);
            if !d.grew_dirs.is_empty() {
                ui.label(RichText::new("Dónde creció").strong());
                ui.label(RichText::new("Carpetas cuyo crecimiento no viene de una sola subcarpeta").small().color(theme::TEXT_DIM));
                ui.add_space(theme::S1);
                for &k in &d.grew_dirs {
                    let e = &t.entries[k as usize];
                    let detail = parent_path(t, k);
                    let new = d.class[k as usize] == snapshot::NEW;
                    let title = if new { format!("{} · nueva", e.name) } else { e.name.clone() };
                    let (resp, _) = list_row(
                        ui,
                        &title,
                        &detail,
                        &signed_size(d.delta[k as usize], b10),
                        theme::DANGER,
                        None,
                        self.selected_entry() == Some(k),
                    );
                    if resp.on_hover_text(t.relative_path(k, ROOT)).clicked() {
                        select = Some(k);
                    }
                }
                ui.add_space(theme::S3);
            }
            if !d.grew_files.is_empty() {
                ui.label(RichText::new("Archivos nuevos o que más crecieron").strong());
                ui.add_space(theme::S1);
                for &k in &d.grew_files {
                    let e = &t.entries[k as usize];
                    let new = d.class[k as usize] == snapshot::NEW;
                    let title = if new { format!("{} · nuevo", e.name) } else { e.name.clone() };
                    let (resp, _) = list_row(
                        ui,
                        &title,
                        &parent_path(t, k),
                        &signed_size(d.delta[k as usize], b10),
                        theme::DANGER,
                        None,
                        self.selected_entry() == Some(k),
                    );
                    if resp.on_hover_text(t.relative_path(k, ROOT)).clicked() {
                        select = Some(k);
                    }
                }
                ui.add_space(theme::S3);
            }
            if !d.gone.is_empty() {
                ui.label(RichText::new("Ya no están").strong());
                ui.add_space(theme::S1);
                for g in &d.gone {
                    let (name, parent) = match g.path.rsplit_once('/') {
                        Some((p, n)) => (n.to_string(), p.to_string()),
                        None => (g.path.clone(), String::new()),
                    };
                    let name = if g.is_dir { format!("{}/", name) } else { name };
                    list_row(ui, &name, &parent, &signed_size(-(g.size as i64), b10), theme::GOOD, None, false);
                }
            }
        }
        if let Some(p) = pick {
            self.compare(p);
        }
        if let Some(on) = paint {
            if on {
                if self.settings.mapping != Mapping::Change {
                    if let Some(c) = self.changes.as_mut() {
                        c.mapping_before = Some(self.settings.mapping);
                    }
                    self.settings.mapping = Mapping::Change;
                }
            } else {
                let back = self.changes.as_mut().and_then(|c| c.mapping_before.take());
                self.settings.mapping = back.unwrap_or_else(|| colors::mapping_from_key(&self.prefs.mapping));
            }
        }
        if let Some(k) = select {
            self.select_on_map(k);
        }
    }

    fn clean_tab(&mut self, ui: &mut egui::Ui) {
        let Some(t) = &self.tree else { return };
        let key = (self.visible, self.version);
        if self.junk.as_ref().map(|(k, _)| *k != key).unwrap_or(true) {
            let found = junk::find(t, self.visible);
            // Safe ones start ticked; "look first" ones do not.
            self.junk_sel = found
                .iter()
                .filter(|f| {
                    let r = &junk::RULES[f.rule];
                    r.safety == junk::Safety::Safe && r.can_clean
                })
                .map(|f| f.id)
                .collect();
            self.junk = Some((key, found));
        }
        let b10 = self.base10();
        let demo = t.info.demo;
        let found = self.junk.as_ref().map(|(_, f)| f.clone()).unwrap_or_default();
        let groups = junk::grouped(t, &found);
        let sel = self.selected_entry();
        let size = |id: u32| t.entries[id as usize].size;
        let mut select: Option<u32> = None;
        let mut trash: Option<Vec<u32>> = None;
        ui.label(RichText::new("Lo que se puede borrar sin perder nada tuyo").size(theme::TITLE).strong());
        ui.label(
            RichText::new(format!("Cachés, compilaciones e instaladores dentro de «{}»", t.entries[self.visible as usize].name))
                .small()
                .color(theme::TEXT_DIM),
        );
        ui.add_space(theme::S2);
        if groups.is_empty() {
            ui.label(RichText::new("No hay cachés ni compilaciones conocidas en esta carpeta.").color(theme::TEXT_DIM));
            return;
        }
        let safe: u64 = found
            .iter()
            .filter(|f| junk::RULES[f.rule].safety == junk::Safety::Safe && !t.entries[f.id as usize].removed)
            .map(|f| size(f.id))
            .sum();
        let review: u64 = found
            .iter()
            .filter(|f| junk::RULES[f.rule].safety == junk::Safety::Review && !t.entries[f.id as usize].removed)
            .map(|f| size(f.id))
            .sum();
        egui::Grid::new("resumen-limpieza").num_columns(2).spacing([10.0, 4.0]).show(ui, |ui| {
            ui.label(RichText::new(util::format_size(safe, b10)).size(theme::TITLE).strong().color(theme::GOOD));
            ui.label("se rehace solo si lo borras");
            ui.end_row();
            ui.label(RichText::new(util::format_size(review, b10)).size(theme::TITLE).strong().color(theme::ACCENT));
            ui.label("mira antes de borrar");
            ui.end_row();
        });
        ui.add_space(theme::S2);
        let chosen: Vec<u32> =
            found.iter().map(|f| f.id).filter(|i| self.junk_sel.contains(i) && !t.entries[*i as usize].removed).collect();
        let chosen_size: u64 = chosen.iter().map(|&i| size(i)).sum();
        let label = if chosen.is_empty() {
            "Marca lo que quieras quitar".to_string()
        } else {
            format!("Mover a la Papelera ({})", util::format_size(chosen_size, b10))
        };
        let ok = !chosen.is_empty() && !demo && self.trash_job.is_none();
        let resp = theme::action(ui, ok, &label);
        let resp = if demo { resp.on_disabled_hover_text("No disponible en la carpeta de ejemplo") } else { resp };
        if resp.clicked() {
            trash = Some(chosen.clone());
        }
        ui.add_space(theme::S3);
        for (gi, (title, items)) in groups.iter().enumerate() {
            let rule = &junk::RULES[items[0].rule];
            let total: u64 = items.iter().map(|f| size(f.id)).sum();
            ui.separator();
            ui.horizontal(|ui| {
                if rule.can_clean {
                    let n_on = items.iter().filter(|f| self.junk_sel.contains(&f.id)).count();
                    let mut all = n_on == items.len();
                    let cb = egui::Checkbox::new(&mut all, "").indeterminate(n_on > 0 && n_on < items.len());
                    if ui.add(cb).changed() {
                        for f in items {
                            if all {
                                self.junk_sel.insert(f.id);
                            } else {
                                self.junk_sel.remove(&f.id);
                            }
                        }
                    }
                }
                ui.label(RichText::new(*title).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(util::format_size(total, b10)).strong());
                });
            });
            let (badge, badge_col) = match rule.safety {
                junk::Safety::Safe => ("Seguro", theme::GOOD),
                junk::Safety::Review => ("Revisa antes", theme::ACCENT),
            };
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(badge).small().strong().color(badge_col));
                ui.label(RichText::new(rule.what).small().color(theme::TEXT_DIM));
            });
            ui.label(RichText::new(rule.comes_back).small());
            egui::CollapsingHeader::new(
                RichText::new(format!("{} {}", items.len(), if items.len() == 1 { "elemento" } else { "elementos" })).small(),
            )
            .id_salt(("junk", gi))
            .default_open(items.len() <= 3)
            .show(ui, |ui| {
                for f in items.iter().take(60) {
                    let e = &t.entries[f.id as usize];
                    let mut on = self.junk_sel.contains(&f.id);
                    let check = if rule.can_clean { Some(&mut on) } else { None };
                    let (resp, toggled) = list_row(
                        ui,
                        &e.name,
                        &parent_path(t, f.id),
                        &util::format_size(e.size, b10),
                        theme::TEXT,
                        check,
                        sel == Some(f.id),
                    );
                    if toggled {
                        if on {
                            self.junk_sel.insert(f.id);
                        } else {
                            self.junk_sel.remove(&f.id);
                        }
                    } else if resp.on_hover_text(t.relative_path(f.id, ROOT)).clicked() {
                        select = Some(f.id);
                    }
                }
                if items.len() > 60 {
                    ui.label(RichText::new(format!("y {} más", items.len() - 60)).small().color(theme::TEXT_DIM));
                }
            });
        }
        if let Some(k) = select {
            self.select_on_map(k);
        }
        if let Some(ids) = trash {
            self.ask_trash(ids, "Cachés y compilaciones");
        }
    }

    fn dupes_tab(&mut self, ui: &mut egui::Ui) {
        let b10 = self.base10();
        let Some(t) = &self.tree else { return };
        ui.label(RichText::new("Archivos repetidos").size(theme::TITLE).strong());
        ui.label(
            RichText::new("Compara el contenido, no el nombre: solo cuentan los que son idénticos byte a byte.")
                .small()
                .color(theme::TEXT_DIM),
        );
        ui.add_space(theme::S2);
        if t.info.demo {
            ui.label(
                RichText::new("La carpeta de ejemplo no tiene archivos reales que leer. Escanea una carpeta tuya para buscar duplicados.")
                    .color(theme::TEXT_DIM),
            );
            return;
        }
        if let Some(job) = &self.dup_job {
            let p = &job.progress;
            let phase = match p.phase.load(Ordering::Relaxed) {
                0 => "Comparando tamaños…",
                1 => "Leyendo el principio y el final…",
                _ => "Comparando el contenido completo…",
            };
            ui.label(phase);
            let w = ui.available_width().min(PANEL_CONTENT_W);
            let (bar, _) = ui.allocate_exact_size(Vec2::new(w, 6.0), Sense::hover());
            ui.painter().rect_filled(bar, 3.0, theme::RAISED);
            ui.painter().rect_filled(
                Rect::from_min_size(bar.min, Vec2::new(bar.width() * p.fraction() as f32, bar.height())),
                3.0,
                theme::ACCENT,
            );
            ui.add_space(theme::S2);
            if ui.button("Cancelar").clicked() {
                p.cancel.store(true, Ordering::Relaxed);
            }
            return;
        }
        let mut start = false;
        ui.horizontal(|ui| {
            ui.label("Archivos de más de");
            egui::ComboBox::from_id_salt("dupmin").selected_text(DUP_SIZES[self.dup_min].1).width(70.0).show_ui(ui, |ui| {
                for (i, (_, n)) in DUP_SIZES.iter().enumerate() {
                    ui.selectable_value(&mut self.dup_min, i, *n);
                }
            });
        });
        ui.add_space(theme::S1);
        if ui.add(theme::primary(&format!("Buscar en «{}»", t.entries[self.visible as usize].name))).clicked() {
            start = true;
        }
        let mut select: Option<u32> = None;
        let mut trash: Option<(Vec<u32>, &str)> = None;
        let sel = self.selected_entry();
        if let Some((top, groups)) = &self.dups {
            ui.add_space(theme::S3);
            let live: Vec<dupes::Group> = groups
                .iter()
                .map(|g| dupes::Group { len: g.len, ids: g.ids.iter().copied().filter(|&i| !t.entries[i as usize].removed).collect() })
                .filter(|g| g.ids.len() > 1)
                .collect();
            let wasted: u64 = live.iter().map(|g| g.wasted()).sum();
            if live.is_empty() {
                ui.label(
                    RichText::new(format!("No hay archivos repetidos en «{}».", t.entries[*top as usize].name)).color(theme::TEXT_DIM),
                );
            } else {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(util::format_size(wasted, b10)).size(theme::DISPLAY).strong().color(theme::ACCENT));
                    ui.label(format!("repetidos en {} grupos", util::group_digits(live.len() as u64)));
                });
                ui.label(
                    RichText::new("Si dos copias son clones de APFS ya comparten espacio, y borrar una libera poco.")
                        .small()
                        .color(theme::TEXT_DIM),
                );
                ui.add_space(theme::S2);
                // Keep the oldest copy of each (then the shortest path).
                let extra: Vec<u32> = live
                    .iter()
                    .flat_map(|g| {
                        let keep = *g
                            .ids
                            .iter()
                            .min_by(|a, b| {
                                let (ea, eb) = (&t.entries[**a as usize], &t.entries[**b as usize]);
                                ea.created
                                    .partial_cmp(&eb.created)
                                    .unwrap_or(std::cmp::Ordering::Equal)
                                    .then(t.relative_path(**a, ROOT).len().cmp(&t.relative_path(**b, ROOT).len()))
                            })
                            .unwrap();
                        g.ids.iter().copied().filter(move |&i| i != keep).collect::<Vec<_>>()
                    })
                    .collect();
                let busy = self.trash_job.is_some();
                if ui
                    .add_enabled(
                        !busy,
                        egui::Button::new(format!("Dejar solo la copia más antigua de cada ({} a la Papelera)", extra.len())).wrap(),
                    )
                    .clicked()
                {
                    trash = Some((extra, "Copias repetidas"));
                }
                let chosen: Vec<u32> = live.iter().flat_map(|g| g.ids.iter().copied()).filter(|i| self.dup_sel.contains(i)).collect();
                let all_of_one = live.iter().any(|g| g.ids.iter().all(|i| self.dup_sel.contains(i)));
                let resp = ui.add_enabled(
                    !chosen.is_empty() && !all_of_one && !busy,
                    egui::Button::new(format!("Mover las marcadas a la Papelera ({})", chosen.len())),
                );
                let resp = if all_of_one { resp.on_disabled_hover_text("Deja sin marcar al menos una copia de cada grupo") } else { resp };
                if resp.clicked() {
                    trash = Some((chosen, "Copias marcadas"));
                }
                ui.add_space(theme::S3);
                for (gi, g) in live.iter().take(DUP_SHOWN).enumerate() {
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("{} copias × {}", g.ids.len(), util::format_size(g.len, b10))).strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(format!("sobran {}", util::format_size(g.wasted(), b10))).color(theme::ACCENT));
                        });
                    });
                    ui.push_id(("dup", gi), |ui| {
                        for &k in &g.ids {
                            let e = &t.entries[k as usize];
                            let mut on = self.dup_sel.contains(&k);
                            let detail = format!("{} · creado {}", parent_path(t, k), util::format_date(e.created));
                            let (resp, toggled) = list_row(ui, &e.name, &detail, "", theme::TEXT, Some(&mut on), sel == Some(k));
                            if toggled {
                                if on {
                                    self.dup_sel.insert(k);
                                } else {
                                    self.dup_sel.remove(&k);
                                }
                            } else if resp.on_hover_text(t.relative_path(k, ROOT)).clicked() {
                                select = Some(k);
                            }
                        }
                    });
                }
                if live.len() > DUP_SHOWN {
                    ui.label(
                        RichText::new(format!("y {} grupos más, más pequeños", live.len() - DUP_SHOWN)).small().color(theme::TEXT_DIM),
                    );
                }
            }
        }
        // The screenshot check of a real folder runs the search by itself.
        let start = start || (self.screenshot.is_some() && self.dups.is_none() && self.dup_job.is_none());
        if start {
            let job = dupes::start(t, self.visible, DUP_SIZES[self.dup_min].0);
            self.dup_job = Some(job);
            self.dups = None;
        }
        if let Some(k) = select {
            self.show_on_map(k);
        }
        if let Some((ids, what)) = trash {
            self.ask_trash(ids, what);
        }
    }

    fn forgotten_tab(&mut self, ui: &mut egui::Ui) {
        let b10 = self.base10();
        let Some(t) = &self.tree else { return };
        ui.label(RichText::new("Archivos grandes que no usas").size(theme::TITLE).strong());
        ui.add_space(theme::S1);
        ui.horizontal(|ui| {
            ui.label("De más de");
            egui::ComboBox::from_id_salt("forgmin").selected_text(forgotten::MIN_SIZES[self.forg_min].1).width(70.0).show_ui(ui, |ui| {
                for (i, (_, n)) in forgotten::MIN_SIZES.iter().enumerate() {
                    ui.selectable_value(&mut self.forg_min, i, *n);
                }
            });
        });
        ui.horizontal(|ui| {
            ui.label("sin abrir ni cambiar en");
            egui::ComboBox::from_id_salt("forgage").selected_text(forgotten::AGES[self.forg_age].1).width(70.0).show_ui(ui, |ui| {
                for (i, (_, n)) in forgotten::AGES.iter().enumerate() {
                    ui.selectable_value(&mut self.forg_age, i, *n);
                }
            });
        });
        let key = (self.visible, self.version, self.forg_min, self.forg_age);
        if self.forg.as_ref().map(|(k, _)| *k != key).unwrap_or(true) {
            let r =
                forgotten::find(t, self.visible, forgotten::MIN_SIZES[self.forg_min].0, forgotten::AGES[self.forg_age].0, t.info.scan_time);
            self.forg_sel.retain(|i| r.0.contains(i));
            self.forg = Some((key, r));
        }
        let Some((_, (list, total, count))) = &self.forg else { return };
        ui.add_space(theme::S3);
        if list.is_empty() {
            ui.label(RichText::new("Nada: todos los archivos grandes de aquí se han usado hace poco.").color(theme::TEXT_DIM));
            return;
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new(util::format_size(*total, b10)).size(theme::DISPLAY).strong().color(theme::ACCENT));
            ui.label(format!("en {} {}", util::group_digits(*count as u64), if *count == 1 { "archivo" } else { "archivos" }));
        });
        ui.label(
            RichText::new(format!(
                "que nadie abre ni cambia desde hace más de {}. Último uso: lo más reciente entre abrirlo y cambiarlo.",
                forgotten::AGES[self.forg_age].1
            ))
            .small()
            .color(theme::TEXT_DIM),
        );
        if *count > list.len() {
            ui.label(RichText::new(format!("Se ven los {} más grandes.", list.len())).small().color(theme::TEXT_DIM));
        }
        ui.add_space(theme::S2);
        let list = list.clone();
        let mut select: Option<u32> = None;
        let mut trash: Option<Vec<u32>> = None;
        let chosen: Vec<u32> = list.iter().copied().filter(|i| self.forg_sel.contains(i)).collect();
        let chosen_size: u64 = chosen.iter().map(|&i| t.entries[i as usize].size).sum();
        {
            let ok = !chosen.is_empty() && !t.info.demo && self.trash_job.is_none();
            let label = if chosen.is_empty() {
                "Marca lo que quieras quitar".to_string()
            } else {
                format!("Mover a la Papelera ({})", util::format_size(chosen_size, b10))
            };
            let resp = theme::action(ui, ok, &label);
            let resp = if t.info.demo {
                resp.on_disabled_hover_text("No disponible en la carpeta de ejemplo")
            } else {
                resp.on_disabled_hover_text("Marca los archivos que quieras quitar")
            };
            if resp.clicked() {
                trash = Some(chosen.clone());
            }
        }
        ui.horizontal(|ui| {
            if ui.small_button("Marcar todos").clicked() {
                self.forg_sel.extend(list.iter().copied());
            }
            if ui.small_button("Ninguno").clicked() {
                self.forg_sel.clear();
            }
        });
        ui.add_space(theme::S2);
        for &k in &list {
            let e = &t.entries[k as usize];
            let mut on = self.forg_sel.contains(&k);
            let detail =
                format!("usado {} · {}", util::format_date(forgotten::last_use(t, k)).split(' ').next().unwrap_or(""), parent_path(t, k));
            let (resp, toggled) = list_row(
                ui,
                &e.name,
                &detail,
                &util::format_size(e.size, b10),
                theme::TEXT,
                Some(&mut on),
                self.selected_entry() == Some(k),
            );
            if toggled {
                if on {
                    self.forg_sel.insert(k);
                } else {
                    self.forg_sel.remove(&k);
                }
            } else if resp.on_hover_text(t.relative_path(k, ROOT)).clicked() {
                select = Some(k);
            }
        }
        if let Some(k) = select {
            self.show_on_map(k);
        }
        if let Some(ids) = trash {
            self.ask_trash(ids, "Archivos olvidados");
        }
    }

    fn focus_tab(&mut self, ui: &mut egui::Ui) {
        let Some(t) = &self.tree else { return };
        let b10 = self.base10();
        let v = &t.entries[self.visible as usize];
        ui.label(RichText::new("Carpeta en vista:").strong());
        ui.label(
            t.relative_path(self.visible, ROOT).chars().take(200).collect::<String>().to_string()
                + if self.visible == ROOT { &v.name } else { "" },
        );
        ui.label(format!("{}  ({})", util::format_size(v.size, b10), util::format_bytes(v.size)));
        ui.add_space(10.0);
        let Some(id) = self.selected_entry() else {
            ui.label(RichText::new("Nada seleccionado: pasa el ratón por el mapa").color(theme::TEXT_DIM));
            return;
        };
        let e = &t.entries[id as usize];
        let what = if e.is_package {
            "Paquete seleccionado:"
        } else if e.is_dir {
            "Carpeta seleccionada:"
        } else {
            "Archivo seleccionado:"
        };
        ui.label(RichText::new(what).strong());
        ui.label(t.relative_path(id, ROOT));
        let size_color = if e.hard_linked { theme::TEXT_DIM } else { theme::TEXT };
        ui.label(RichText::new(format!("{}  ({})", util::format_size(e.size, b10), util::format_bytes(e.size))).color(size_color));
        if !e.is_dir {
            let ext = e.extension();
            ui.label(format!("Tipo de archivo: {}", if ext.is_empty() { "desconocido".into() } else { ext }));
        }
        ui.add_space(6.0);
        egui::Grid::new("fechas").num_columns(2).show(ui, |ui| {
            row(ui, "Creado:", &util::format_date(e.created));
            row(ui, "Modificado:", &util::format_date(e.modified));
            row(ui, "Accedido:", &util::format_date(e.accessed));
        });
    }

    fn map_view(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::BG)).show(ctx, |ui| {
            let avail = ui.available_rect_before_wrap();
            let (rect, resp) = if self.other.is_some() {
                // Two maps side by side, each under a name line.
                const HEAD: f32 = 24.0;
                let left =
                    Rect::from_min_max(Pos2::new(avail.left(), avail.top() + HEAD), Pos2::new(avail.center().x - 3.0, avail.bottom()));
                let right = Rect::from_min_max(Pos2::new(avail.center().x + 3.0, avail.top() + HEAD), avail.max);
                let resp = ui.allocate_rect(left, Sense::click());
                self.other_map(ctx, ui, right);
                let b10 = self.base10();
                if let Some(t) = &self.tree {
                    let text = format!(
                        "A · {} · {}",
                        t.entries[self.visible as usize].name,
                        util::format_size(t.entries[self.visible as usize].size, b10)
                    );
                    ui.painter().text(
                        Pos2::new(left.left() + 6.0, avail.top() + 4.0),
                        egui::Align2::LEFT_TOP,
                        text,
                        egui::FontId::proportional(theme::BODY),
                        theme::TEXT,
                    );
                }
                (left, resp)
            } else {
                ui.allocate_exact_size(avail.size(), Sense::click())
            };
            let ppp = ctx.pixels_per_point();
            let wpx = (rect.width() * ppp).round().max(1.0) as usize;
            let hpx = (rect.height() * ppp).round().max(1.0) as usize;
            self.view_px = (wpx as f64, hpx as f64, ppp);
            self.ensure_texture(ctx, wpx, hpx);
            let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            if let Some(a) = &self.zoom_anim {
                let p = (a.start.elapsed().as_secs_f32() / ZOOM_TIME).min(1.0);
                let e = 1.0 - (1.0 - p).powi(3);
                let block = Rect::from_min_size(rect.min + a.rect.min.to_vec2() * rect.size(), a.rect.size() * rect.size());
                let painter = ui.painter();
                if a.grow {
                    // Old map underneath, the new one growing out of its block.
                    if let Some(prev) = &a.prev {
                        painter.image(prev.id(), rect, uv, Color32::from_gray(150));
                    }
                    if let Some(tex) = &self.texture {
                        painter.image(tex.id(), block.lerp_towards(&rect, e), uv, Color32::WHITE);
                    }
                } else {
                    if let Some(tex) = &self.texture {
                        painter.image(tex.id(), rect, uv, Color32::WHITE);
                    }
                    if let Some(prev) = &a.prev {
                        painter.image(prev.id(), rect.lerp_towards(&block, e), uv, Color32::WHITE);
                    }
                }
                if p >= 1.0 {
                    self.zoom_anim = None;
                }
                ctx.request_repaint();
                return;
            }
            if let Some(tex) = &self.texture {
                ui.painter().image(tex.id(), rect, uv, Color32::WHITE);
            }
            let Some(t) = &self.tree else { return };
            let to_px = |p: Pos2| (((p.x - rect.left()) * ppp) as f64, ((p.y - rect.top()) * ppp) as f64);
            let to_pt = |r: &R| {
                Rect::from_min_max(
                    Pos2::new(rect.left() + r.x as f32 / ppp, rect.top() + r.y as f32 / ppp),
                    Pos2::new(rect.left() + (r.x + r.w) as f32 / ppp, rect.top() + (r.y + r.h) as f32 / ppp),
                )
            };

            // Hover selects; a click locks or unlocks the selection.
            if !self.locked && self.pending_delete.is_none() {
                if let Some(pos) = resp.hover_pos() {
                    let (x, y) = to_px(pos);
                    if let Some((b, _, _)) = view::hit(t, self.visible, &self.settings, wpx as f64, hpx as f64, x, y) {
                        if self.block != Some(b) {
                            self.block = Some(b);
                            self.focus_up = self.focus_up.min(self.max_focus_up());
                        }
                    }
                }
            }
            let cmd_click = resp.clicked() && ctx.input(|i| i.modifiers.command);
            if cmd_click {
                // Applied once the map is drawn (the tree is in use here).
                self.cart_click = self.cart_target();
            } else if resp.clicked() {
                if self.locked {
                    self.locked = false;
                } else if self.block.is_some() {
                    self.locked = true;
                    self.nav_point = resp.interact_pointer_pos().map(to_px);
                }
            }

            // Pictures and name-and-size labels on the biggest blocks.
            if self.thumbs.poll(ctx) {
                ctx.request_repaint();
            }
            if self.thumbs.waiting() {
                ctx.request_repaint_after(std::time::Duration::from_millis(250));
            }
            if self.show_labels || self.show_thumbs {
                let b10 = self.prefs.base10;
                let blocks = view::big_blocks(
                    t,
                    self.visible,
                    &self.settings,
                    wpx as f64,
                    hpx as f64,
                    (LABEL_MIN_W * ppp) as f64,
                    (LABEL_MIN_H * ppp) as f64,
                    LABEL_LIMIT,
                );
                for (b, r) in blocks {
                    let mut label_rect = to_pt(&r);
                    if let (true, Block::Entry(i)) = (self.show_thumbs && !t.info.demo, b) {
                        let e = &t.entries[i as usize];
                        let pr = to_pt(&r);
                        if thumbs::wants(e) && pr.width() >= THUMB_MIN_W && pr.height() >= THUMB_MIN_H {
                            self.thumbs.request(i, t.path_of(i));
                            if let Some(tex) = self.thumbs.ready.get(&i) {
                                // Fit the picture above a band kept for the label.
                                let band = if self.show_labels { 40.0_f32.min(pr.height() * 0.3) } else { 0.0 };
                                let area = Rect::from_min_max(pr.min, Pos2::new(pr.max.x, pr.max.y - band)).shrink(6.0);
                                let [tw, th] = tex.size();
                                let k = (area.width() / tw as f32).min(area.height() / th as f32);
                                let img = Rect::from_center_size(area.center(), Vec2::new(tw as f32 * k, th as f32 * k));
                                let p = ui.painter();
                                p.rect_filled(img.expand(2.0), 3.0, Color32::from_black_alpha(120));
                                p.image(tex.id(), img, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                                label_rect = Rect::from_min_max(Pos2::new(pr.min.x, pr.max.y - band.max(36.0)), pr.max);
                            }
                        }
                    }
                    if !self.show_labels {
                        continue;
                    }
                    let (name, size) = match b {
                        Block::Entry(i) => (t.entries[i as usize].name.clone(), t.entries[i as usize].size),
                        Block::Group(i) => (format!("Archivos de {}", t.entries[i as usize].name), t.entries[i as usize].files_size),
                        _ => continue,
                    };
                    draw_label(ui.painter(), label_rect, &name, &util::format_size(size, b10));
                }
            }

            // The cleanup tab's items are outlined in amber.
            if let Some(ids) = self.overlay_ids() {
                use std::hash::{Hash, Hasher};
                let mut sorted: Vec<u32> = ids.iter().copied().collect();
                sorted.sort_unstable();
                let mut hs = std::collections::hash_map::DefaultHasher::new();
                (sorted, wpx, hpx, self.visible, self.version, format!("{:?}", self.settings)).hash(&mut hs);
                let key = hs.finish();
                if self.overlay.as_ref().map(|(k, _)| *k != key).unwrap_or(true) {
                    let rects = view::rects_for(t, self.visible, &self.settings, wpx as f64, hpx as f64, &ids);
                    self.overlay = Some((key, rects));
                }
                if let Some((_, rects)) = &self.overlay {
                    let p = ui.painter();
                    for r in rects {
                        let pr = to_pt(r);
                        p.rect_filled(pr, 0.0, theme::ACCENT.gamma_multiply(0.28));
                        p.rect_stroke(pr, 0.0, Stroke::new(1.5_f32, theme::ACCENT), StrokeKind::Inside);
                    }
                }
            }

            // Search matches are lit up.
            if !self.query.1.is_empty() {
                let rects = view::matches(
                    t,
                    self.visible,
                    &self.settings,
                    wpx as f64,
                    hpx as f64,
                    &self.query.1,
                    t.info.scan_time.max(colors::now()),
                    20000,
                );
                let tsec = self.start_time.elapsed().as_secs_f64();
                let a = (0.35 + 0.15 * (tsec * std::f64::consts::PI).sin()) as f32;
                for r in rects {
                    ui.painter().rect_filled(to_pt(&r), 0.0, Color32::from_white_alpha((a * 255.0) as u8));
                }
            }

            // Outline the folders on the path and the selected item
            // (ItemPathDrawer 0x100005060: strength 0.8 + 0.2·sin(t·π)).
            if let Some(target) = self.selected_target() {
                let rects = view::rects_on_path(t, self.visible, &self.settings, wpx as f64, hpx as f64, target);
                let tsec = self.start_time.elapsed().as_secs_f64();
                let strength = (0.8 + 0.2 * (tsec * std::f64::consts::PI).sin()) as f32;
                // [selectedControlColor highlightWithLevel: strength]: the system
                // selection colour (light blue #B3D7FF in light mode, estimated)
                // mixed toward white by `strength`.
                let base = [0xB3u8, 0xD7, 0xFF];
                let mix = |c: u8| (c as f32 + (255.0 - c as f32) * strength).round() as u8;
                let col = Color32::from_rgb(mix(base[0]), mix(base[1]), mix(base[2]));
                let n = rects.len();
                for (k, (_, r)) in rects.iter().enumerate() {
                    let pr = to_pt(r);
                    if pr.width() >= rect.width() - 1.0 && pr.height() >= rect.height() - 1.0 && k + 1 < n {
                        continue;
                    }
                    let w = if k + 1 == n { 3.0 } else { 2.0 };
                    let col = if k + 1 == n { col } else { col.gamma_multiply(0.7) };
                    ui.painter().rect_stroke(pr, 0.0, Stroke::new(w / ppp.max(1.0) * ppp.min(2.0), col), StrokeKind::Inside);
                }
                ctx.request_repaint_after(std::time::Duration::from_millis(40));
            }

            let cart_id = self.cart_target();
            let in_cart = cart_id.map(|i| self.cart.contains(&i)).unwrap_or(false);
            let demo = t.info.demo;
            // Right-click menu.
            let path = self.selected_path();
            let can_del = self.can_delete();
            resp.context_menu(|ui| {
                let ok = path.is_some();
                if ui.add_enabled(ok, egui::Button::new("Abrir")).clicked() {
                    util::open_item(path.as_ref().unwrap());
                    ui.close();
                }
                if ui.add_enabled(ok, egui::Button::new("Vista rápida")).clicked() {
                    util::quick_look(path.as_ref().unwrap());
                    ui.close();
                }
                if ui.add_enabled(ok, egui::Button::new("Revelar en Finder")).clicked() {
                    util::reveal_item(path.as_ref().unwrap());
                    ui.close();
                }
                if ui.add_enabled(ok, egui::Button::new("Copiar ruta")).clicked() {
                    ui.ctx().copy_text(path.as_ref().unwrap().to_string_lossy().to_string());
                    ui.close();
                }
                if ui.add_enabled(can_del, egui::Button::new("Borrar…")).clicked() {
                    self.request_delete();
                    ui.close();
                }
                if let Some(id) = cart_id {
                    ui.separator();
                    let label = if in_cart { "Quitar del carrito" } else { "Añadir al carrito   ⌘clic" };
                    if ui.add_enabled(!demo, egui::Button::new(label)).clicked() {
                        self.cart_toggle(id);
                        ui.close();
                    }
                }
            });

            self.keyboard(ctx, wpx as f64, hpx as f64);
            self.scroll(ctx, resp.hovered());
        });
    }

    /// The compared folder at the right: hover tells what a block is,
    /// double-click goes into a folder, right-click goes back out.
    fn other_map(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, rect: Rect) {
        let ppp = ctx.pixels_per_point();
        let wpx = (rect.width() * ppp).round().max(1.0) as usize;
        let hpx = (rect.height() * ppp).round().max(1.0) as usize;
        self.ensure_other_texture(ctx, wpx, hpx);
        let b10 = self.base10();
        let resp = ui.interact(rect, ui.id().with("mapa-b"), Sense::click());
        let settings = self.settings.clone();
        let Some(o) = self.other.as_mut() else { return };
        if let Some(tex) = &o.texture {
            ui.painter().image(tex.id(), rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        }
        let v = &o.tree.entries[o.visible as usize];
        let head = format!("B · {} · {}", v.name, util::format_size(v.size, b10));
        ui.painter().text(
            Pos2::new(rect.left() + 6.0, rect.top() - 20.0),
            egui::Align2::LEFT_TOP,
            head,
            egui::FontId::proportional(theme::BODY),
            theme::TEXT,
        );
        let Some(pos) = resp.hover_pos() else { return };
        let (x, y) = (((pos.x - rect.left()) * ppp) as f64, ((pos.y - rect.top()) * ppp) as f64);
        let Some((b, r, folders)) = view::hit(&o.tree, o.visible, &settings, wpx as f64, hpx as f64, x, y) else { return };
        let pr = Rect::from_min_size(
            Pos2::new(rect.left() + r.x as f32 / ppp, rect.top() + r.y as f32 / ppp),
            Vec2::new(r.w as f32 / ppp, r.h as f32 / ppp),
        );
        ui.painter().rect_stroke(pr, 0.0, Stroke::new(2.0_f32, Color32::WHITE), StrokeKind::Inside);
        let (path, size) = match b {
            Block::Entry(i) => (o.tree.relative_path(i, ROOT), o.tree.entries[i as usize].size),
            Block::Group(i) => (format!("{}/(archivos)", o.tree.relative_path(i, ROOT)), o.tree.entries[i as usize].files_size),
            _ => (String::new(), 0),
        };
        let tip = format!("{}\n{}", path, util::format_size(size, b10));
        let resp = resp.on_hover_text_at_pointer(tip);
        if resp.double_clicked() {
            if let Some((f, _)) = folders.get(1) {
                o.visible = *f;
            }
        } else if resp.secondary_clicked() && o.visible != ROOT {
            o.visible = o.tree.entries[o.visible as usize].parent;
        }
    }

    fn keyboard(&mut self, ctx: &egui::Context, w: f64, h: f64) {
        if ctx.wants_keyboard_input() {
            return;
        }
        if ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Z)) {
            self.undo_trash();
        }
        let (left, right, up, down, space, esc, cmd_lb, cmd_rb, plus, minus) = ctx.input(|i| {
            let cmd = i.modifiers.command;
            (
                i.key_pressed(egui::Key::ArrowLeft),
                i.key_pressed(egui::Key::ArrowRight),
                i.key_pressed(egui::Key::ArrowUp),
                i.key_pressed(egui::Key::ArrowDown),
                i.key_pressed(egui::Key::Space),
                i.key_pressed(egui::Key::Escape),
                cmd && i.key_pressed(egui::Key::OpenBracket),
                cmd && i.key_pressed(egui::Key::CloseBracket),
                cmd && (i.key_pressed(egui::Key::Plus) || i.key_pressed(egui::Key::Equals)),
                cmd && i.key_pressed(egui::Key::Minus),
            )
        });
        if cmd_lb {
            self.focus_up();
        }
        if cmd_rb {
            self.focus_down();
        }
        if plus {
            self.zoom_in();
        }
        if minus {
            self.zoom_out();
        }
        if esc {
            self.locked = false;
        }
        // Quick Look works on the block under the mouse too.
        if space {
            if let Some(p) = self.selected_path() {
                util::quick_look(&p);
            }
        }
        if !self.locked || !(left || right || up || down) {
            return;
        }
        let Some(t) = &self.tree else { return };
        let Some(block) = self.block else { return };
        let rects = view::rects_on_path(t, self.visible, &self.settings, w, h, block);
        let Some((_, r)) = rects.last() else { return };
        // Keep the remembered point while it is still inside the block.
        let (mut px, mut py) = match self.nav_point {
            Some((x, y)) if r.contains(x, y) => (x, y),
            _ => (r.x + r.w / 2.0, r.y + r.h / 2.0),
        };
        if left {
            px = r.x - KEY_NAV_DELTA;
        } else if right {
            px = r.x + r.w + KEY_NAV_DELTA;
        } else if up {
            py = r.y - KEY_NAV_DELTA;
        } else if down {
            py = r.y + r.h + KEY_NAV_DELTA;
        }
        if px < 0.0 || py < 0.0 || px >= w || py >= h {
            return;
        }
        if let Some((b, _, _)) = view::hit(t, self.visible, &self.settings, w, h, px, py) {
            self.block = Some(b);
            self.nav_point = Some((px, py));
            self.focus_up = self.focus_up.min(self.max_focus_up());
        }
    }

    fn scroll(&mut self, ctx: &egui::Context, hovered: bool) {
        if !hovered {
            return;
        }
        let dy = ctx.input(|i| i.raw_scroll_delta.y);
        if dy == 0.0 {
            return;
        }
        // DirectoryView scrollWheel 0x10000395c: scrolling down (negative)
        // moves the selection focus up, scrolling up moves it down; when the
        // move isn't possible the total is reset to 0.
        self.scroll_accum += dy;
        if self.scroll_accum <= 0.0 {
            if self.focus_up >= self.max_focus_up() {
                self.scroll_accum = 0.0;
            } else if self.scroll_accum < -SCROLL_STEP {
                self.focus_up += 1;
                self.scroll_accum = 0.0;
            }
        } else if self.focus_up == 0 {
            self.scroll_accum = 0.0;
        } else if self.scroll_accum > SCROLL_STEP {
            self.focus_up -= 1;
            self.scroll_accum = 0.0;
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        if let Some(pd) = &self.pending_delete {
            let id = pd.id;
            let (name, is_dir, is_pkg, linked) = match &self.tree {
                Some(t) => {
                    let e = &t.entries[id as usize];
                    (e.name.clone(), e.is_dir, e.is_package, e.hard_linked)
                }
                None => (String::new(), false, false, false),
            };
            let mut close = false;
            let mut go = false;
            egui::Modal::new(egui::Id::new("borrar")).show(ctx, |ui| {
                ui.set_width(380.0);
                let what = if is_pkg {
                    "el paquete"
                } else if is_dir {
                    "la carpeta"
                } else {
                    "el archivo"
                };
                ui.label(RichText::new(format!("¿Quieres borrar {} «{}»?", what, name)).strong());
                ui.add_space(6.0);
                if is_dir && !is_pkg {
                    ui.label("La carpeta irá a la Papelera con todo lo que contiene, también lo que no se ve en el mapa.");
                } else {
                    ui.label("Se moverá a la Papelera.");
                }
                if linked {
                    ui.label(
                        RichText::new("Nota: tiene enlaces permanentes; seguirá ocupando espacio hasta borrar todos sus enlaces.").small(),
                    );
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.button("Borrar").clicked() {
                        go = true;
                    }
                    if ui.button("Cancelar").clicked() {
                        close = true;
                    }
                });
            });
            if go {
                self.pending_delete = None;
                self.do_delete(id);
            } else if close {
                self.pending_delete = None;
            }
        }
        if let Some(pc) = &self.pending_clean {
            let b10 = self.base10();
            let (n, size) = match &self.tree {
                Some(t) => (pc.ids.len(), pc.ids.iter().map(|&i| t.entries[i as usize].size).sum::<u64>()),
                None => (0, 0),
            };
            let what = pc.what.clone();
            let (mut go, mut close) = (false, false);
            egui::Modal::new(egui::Id::new("limpiar")).show(ctx, |ui| {
                ui.set_width(380.0);
                ui.label(RichText::new(format!("¿Mover {} {} a la Papelera?", n, if n == 1 { "elemento" } else { "elementos" })).strong());
                ui.add_space(6.0);
                ui.label(format!("{}: {}.", what, util::format_size(size, b10)));
                ui.label("Podrás recuperarlos desde la Papelera hasta que la vacíes.");
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.add(theme::primary("Mover a la Papelera")).clicked() {
                        go = true;
                    }
                    if ui.button("Cancelar").clicked() {
                        close = true;
                    }
                });
            });
            if go {
                let ids = self.pending_clean.take().map(|p| p.ids).unwrap_or_default();
                self.start_trash(ids);
            } else if close {
                self.pending_clean = None;
            }
        }
        if let Some(job) = &self.trash_job {
            let n = job.ids.len();
            egui::Modal::new(egui::Id::new("moviendo")).show(ctx, |ui| {
                ui.set_width(300.0);
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(format!("Moviendo {} {} a la Papelera…", n, if n == 1 { "elemento" } else { "elementos" }));
                });
            });
        }
        if let Some(msg) = self.message.clone() {
            let mut ok = false;
            let mut undo = false;
            let can_undo = self.message_undo && self.last_trash.is_some();
            egui::Modal::new(egui::Id::new("aviso")).show(ctx, |ui| {
                ui.set_width(360.0);
                ui.label(msg);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("OK").clicked() {
                        ok = true;
                    }
                    if can_undo && ui.button("Deshacer").on_hover_text("Devolver lo movido a su sitio (⌘Z)").clicked() {
                        undo = true;
                    }
                });
            });
            if ok || undo {
                self.message = None;
                self.message_undo = false;
            }
            if undo {
                self.undo_trash();
            }
        }
        if self.prefs_open {
            let mut open = true;
            let before = self.prefs.clone();
            egui::Window::new("Preferencias").open(&mut open).resizable(false).show(ctx, |ui| {
                egui::Grid::new("prefs").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
                    ui.label("Permitir borrar:");
                    egui::ComboBox::from_id_salt("del")
                        .selected_text(match self.prefs.delete {
                            DeleteTargets::Nothing => "Ninguno",
                            DeleteTargets::OnlyFiles => "Archivos",
                            DeleteTargets::FilesAndFolders => "Archivos y carpetas",
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.prefs.delete, DeleteTargets::Nothing, "Ninguno");
                            ui.selectable_value(&mut self.prefs.delete, DeleteTargets::OnlyFiles, "Archivos");
                            ui.selectable_value(&mut self.prefs.delete, DeleteTargets::FilesAndFolders, "Archivos y carpetas");
                        });
                    ui.end_row();
                    ui.label("");
                    ui.checkbox(&mut self.prefs.confirm_delete, "Pedir confirmación antes de borrar");
                    ui.end_row();
                    ui.label("En vivo:");
                    ui.checkbox(&mut self.prefs.live, "Actualizar el mapa cuando cambie el disco");
                    ui.end_row();
                    ui.label("Tamaño de archivo:");
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut self.prefs.physical, true, "Físico");
                        ui.radio_value(&mut self.prefs.physical, false, "Lógico");
                    });
                    ui.end_row();
                    ui.label("Unidades:");
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut self.prefs.base10, false, "Binario (1024)");
                        ui.radio_value(&mut self.prefs.base10, true, "Decimal (1000)");
                    });
                    ui.end_row();
                    ui.label("Mostrar por defecto:");
                    egui::ComboBox::from_id_salt("drawdef")
                        .selected_text(match self.prefs.draw_items.as_str() {
                            "files" => "Archivos",
                            "folders" => "Paquetes y carpetas",
                            _ => "Paquetes y archivos",
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.prefs.draw_items, "files".to_string(), "Archivos");
                            ui.selectable_value(&mut self.prefs.draw_items, "packages and files".to_string(), "Paquetes y archivos");
                            ui.selectable_value(&mut self.prefs.draw_items, "folders".to_string(), "Paquetes y carpetas");
                        });
                    ui.end_row();
                    ui.label("Sombreado por defecto:");
                    ui.add(egui::Slider::new(&mut self.prefs.gradient, 0.0..=1.0));
                    ui.end_row();
                });
                ui.label(RichText::new("El tamaño físico/lógico se aplica al próximo escaneo.").small().color(theme::TEXT_DIM));
            });
            if !open {
                self.prefs_open = false;
            }
            if before.delete != self.prefs.delete
                || before.confirm_delete != self.prefs.confirm_delete
                || before.physical != self.prefs.physical
                || before.base10 != self.prefs.base10
                || before.draw_items != self.prefs.draw_items
                || before.gradient != self.prefs.gradient
                || before.live != self.prefs.live
            {
                if before.live != self.prefs.live {
                    self.restart_watcher();
                }
                self.prefs.save();
            }
        }
    }

    fn menu_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("menu").show(ctx, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button("Archivo", |ui| {
                    if ui.button("Escanear carpeta…").clicked() {
                        ui.close();
                        self.choose_folder();
                    }
                    if ui
                        .add_enabled(self.tree.is_some() && self.compare_job.is_none(), egui::Button::new("Comparar con otra carpeta…"))
                        .clicked()
                    {
                        ui.close();
                        self.choose_compare();
                    }
                    if ui.add_enabled(self.other.is_some(), egui::Button::new("Cerrar comparación")).clicked() {
                        ui.close();
                        self.close_compare();
                    }
                    if ui.add_enabled(self.tree.is_some(), egui::Button::new("Reescanear")).clicked() {
                        ui.close();
                        self.rescan();
                    }
                    if ui
                        .add_enabled(self.tree.as_ref().map(|t| !t.info.demo).unwrap_or(false), egui::Button::new("Exportar imagen…"))
                        .clicked()
                    {
                        ui.close();
                        self.save_image();
                    }
                    if ui.add_enabled(self.last_trash.is_some(), egui::Button::new("Deshacer «Mover a la Papelera»   ⌘Z")).clicked() {
                        ui.close();
                        self.undo_trash();
                    }
                    if ui.button("Ventana de bienvenida").clicked() {
                        ui.close();
                        self.screen = Screen::Welcome;
                    }
                    ui.separator();
                    if ui.button("Preferencias…").clicked() {
                        ui.close();
                        self.prefs_open = true;
                    }
                });
                let in_view = matches!(self.screen, Screen::View);
                ui.add_enabled_ui(in_view, |ui| {
                    ui.menu_button("Vista", |ui| {
                        if ui.add_enabled(self.can_zoom_in(), egui::Button::new("Aumentar zum   ⌘+")).clicked() {
                            self.zoom_in();
                            ui.close();
                        }
                        if ui.add_enabled(self.visible != ROOT, egui::Button::new("Disminuir zum   ⌘−")).clicked() {
                            self.zoom_out();
                            ui.close();
                        }
                        if ui.button("Reinicializar zum").clicked() {
                            self.reset_zoom();
                            ui.close();
                        }
                        ui.separator();
                        if ui.button("Foco arriba   ⌘[").clicked() {
                            self.focus_up();
                            ui.close();
                        }
                        if ui.button("Foco abajo   ⌘]").clicked() {
                            self.focus_down();
                            ui.close();
                        }
                        ui.separator();
                        let label = if self.panel_open { "Ocultar panel de control" } else { "Mostrar panel de control" };
                        if ui.button(label).clicked() {
                            self.panel_open = !self.panel_open;
                            ui.close();
                        }
                    });
                });
            });
        });
    }

    fn update_title(&mut self, ctx: &egui::Context) {
        let title = match (&self.screen, &self.tree) {
            (Screen::View, Some(t)) => format!("{} - {}", t.info.root_path.display(), util::format_date_secs(t.info.scan_time)),
            _ => "Tesela".to_string(),
        };
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }

    fn screenshot_step(&mut self, ctx: &egui::Context) {
        let Some(path) = self.screenshot.clone() else { return };
        ctx.request_repaint();
        // A real scan: wait for the map (and the panel's own searches).
        let busy = self.dup_job.is_some() || self.compare_job.is_some();
        if !matches!(self.screen, Screen::View) || busy {
            return;
        }
        self.frames += 1;
        // Lock a selection deep in the map so the path outline shows.
        if self.frames == 5 && self.block.is_none() {
            let (w, h, _) = self.view_px;
            if let Some(t) = &self.tree {
                if let Some((b, _, _)) = view::hit(t, self.visible, &self.settings, w, h, w * 0.30, h * 0.40) {
                    self.block = Some(b);
                    self.locked = true;
                }
            }
        }
        if self.frames >= 120 && !self.shot_requested {
            self.shot_requested = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        let shot = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(img) = shot {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let [w, h] = img.size;
            let mut bytes = Vec::with_capacity(w * h * 4);
            for p in &img.pixels {
                bytes.extend_from_slice(&p.to_array());
            }
            let _ = image::save_buffer(&path, &bytes, w as u32, h as u32, image::ColorType::Rgba8);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if self.frames > 600 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_jobs(ctx);
        self.update_title(ctx);
        self.menu_bar(ctx);
        match self.screen {
            Screen::Welcome => self.welcome(ctx),
            Screen::Scanning { .. } => self.scanning(ctx),
            Screen::View => {
                self.toolbar(ctx);
                self.status_bar(ctx);
                self.control_panel(ctx);
                self.map_view(ctx);
                if let Some(id) = self.cart_click.take() {
                    self.cart_toggle(id);
                }
            }
        }
        self.dialogs(ctx);
        self.screenshot_step(ctx);
    }
}

// ---- small widgets -----------------------------------------------------

const TOOL_W: f32 = 74.0;

fn row(ui: &mut egui::Ui, k: &str, v: &str) {
    ui.label(RichText::new(k).color(theme::TEXT_DIM));
    ui.label(v);
    ui.end_row();
}

fn divider(ui: &mut egui::Ui) {
    ui.add_space(theme::S2);
    let (r, _) = ui.allocate_exact_size(Vec2::new(1.0, 40.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, theme::LINE);
    ui.add_space(theme::S2);
}

fn group(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.vertical(|ui| {
        ui.set_width(96.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            add(ui);
        });
        ui.vertical_centered(|ui| {
            ui.label(RichText::new(label).size(theme::SMALL).color(theme::TEXT_DIM));
        });
    });
}

/// A small icon-only button (zoom, focus).
fn tool(ui: &mut egui::Ui, icon: theme::Icon, tip: &str, enabled: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(30.0, 26.0), if enabled { Sense::click() } else { Sense::hover() });
    let p = ui.painter();
    if enabled && resp.is_pointer_button_down_on() {
        p.rect_filled(r, 5.0, Color32::from_rgb(0x55, 0x50, 0x49));
    } else if enabled && resp.hovered() {
        p.rect_filled(r, 5.0, theme::RAISED);
    }
    let c = if enabled { theme::TEXT } else { theme::TEXT_OFF };
    theme::paint_icon(p, Rect::from_center_size(r.center(), Vec2::splat(16.0)), icon, c);
    resp.on_hover_text(tip).clicked() && enabled
}

/// An icon with its name under it (the actions).
fn big_tool(ui: &mut egui::Ui, icon: theme::Icon, label: &str, enabled: bool, why_off: &str) -> bool {
    big_tool_on(ui, icon, label, enabled, why_off, false)
}

fn big_tool_on(ui: &mut egui::Ui, icon: theme::Icon, label: &str, enabled: bool, why_off: &str, on: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(TOOL_W, 44.0), Sense::click());
    let p = ui.painter();
    if on {
        p.rect_filled(r, 6.0, theme::RAISED);
    } else if enabled && resp.is_pointer_button_down_on() {
        p.rect_filled(r, 6.0, Color32::from_rgb(0x55, 0x50, 0x49));
    } else if enabled && resp.hovered() {
        p.rect_filled(r, 6.0, theme::RAISED);
    }
    let c = if on {
        theme::ACCENT
    } else if enabled {
        theme::TEXT
    } else {
        theme::TEXT_OFF
    };
    theme::paint_icon(p, Rect::from_center_size(Pos2::new(r.center().x, r.top() + 14.0), Vec2::splat(18.0)), icon, c);
    let lc = if enabled { theme::TEXT_DIM } else { theme::TEXT_OFF };
    p.text(Pos2::new(r.center().x, r.bottom() - 4.0), egui::Align2::CENTER_BOTTOM, label, egui::FontId::proportional(theme::SMALL), lc);
    let resp = if !enabled && !why_off.is_empty() { resp.on_hover_text(why_off) } else { resp.on_hover_text(label) };
    resp.clicked() && enabled
}

/// The app's mark: three tiles, the biggest in amber (as assets/branding/icono.svg).
fn draw_logo(ui: &mut egui::Ui, size: f32) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let p = ui.painter();
    let gap = size * 0.07;
    let rad = size * 0.09;
    let left = (size - gap) * 0.58;
    let right = size - gap - left;
    let top = (size - gap) * 0.6;
    let bone = Color32::from_rgb(0xEC, 0xE6, 0xDA);
    let tile = |x: f32, y: f32, w: f32, h: f32, c: Color32| {
        p.rect_filled(Rect::from_min_size(r.min + Vec2::new(x, y), Vec2::new(w, h)), rad, c);
    };
    tile(0.0, 0.0, left, size, Color32::from_rgb(0xE8, 0xA8, 0x3E));
    tile(left + gap, 0.0, right, top, bone);
    tile(left + gap, top + gap, right, size - gap - top, bone.gamma_multiply(0.45));
}

/// Name (cut with "…" when too long) and size, centred on a block, on a
/// dark rounded backing so it reads on any colour.
fn draw_label(p: &egui::Painter, r: Rect, name: &str, size: &str) {
    let max_w = (r.width() - 12.0).max(10.0);
    let line = |text: &str, font: egui::FontId, rows: usize| {
        let mut job = egui::text::LayoutJob::single_section(
            text.to_string(),
            egui::TextFormat { font_id: font, color: Color32::WHITE, ..Default::default() },
        );
        job.wrap = egui::text::TextWrapping { max_width: max_w, max_rows: rows, break_anywhere: true, overflow_character: Some('…') };
        p.layout_job(job)
    };
    let name_size = if r.height() > 90.0 && r.width() > 180.0 {
        15.0
    } else if r.width() < 120.0 {
        11.0
    } else {
        12.0
    };
    // A long name wraps to a second line when the block is tall enough; a
    // label that could only show a stub like "archivo …" is left out.
    let rows = if r.height() >= 60.0 { 2 } else { 1 };
    let full = p.layout_no_wrap(name.to_string(), egui::FontId::proportional(name_size), Color32::WHITE);
    if full.size().x > max_w * rows as f32 * 1.35 {
        return;
    }
    let g_name = line(name, egui::FontId::proportional(name_size), rows);
    let g_size = line(size, egui::FontId::proportional(name_size + 1.0), 1);
    let w = g_name.size().x.max(g_size.size().x);
    let h = g_name.size().y + g_size.size().y + 2.0;
    let c = r.center();
    let bg = Rect::from_center_size(c, Vec2::new(w + 10.0, h + 6.0)).intersect(r.shrink(1.0));
    p.rect_filled(bg, 4.0, Color32::from_black_alpha(140));
    let top = c.y - h / 2.0;
    p.galley(Pos2::new(c.x - g_name.size().x / 2.0, top), g_name, Color32::WHITE);
    p.galley(Pos2::new(c.x - g_size.size().x / 2.0, top + h - g_size.size().y), g_size, Color32::WHITE);
}

/// "+1,23 GB" / "−456 MB".
fn signed_size(d: i64, base10: bool) -> String {
    let sign = if d < 0 { "−" } else { "+" };
    format!("{}{}", sign, util::format_size(d.unsigned_abs(), base10))
}

/// The folder an item is in, relative to the scanned folder ("" at the top).
fn parent_path(t: &Tree, id: u32) -> String {
    let p = t.entries[id as usize].parent;
    if p == tree::NONE || p == ROOT {
        t.entries[ROOT as usize].name.clone()
    } else {
        t.relative_path(p, ROOT)
    }
}

fn search_id() -> egui::Id {
    egui::Id::new("buscar")
}

/// A small dim heading inside the search menu.
fn menu_heading(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(theme::SMALL).color(theme::TEXT_DIM));
    ui.add_space(2.0);
}

/// A rounded filter button; amber while its filter is on.
fn chip(ui: &mut egui::Ui, text: &str, on: bool) -> egui::Response {
    let col = if on { theme::ACCENT } else { theme::TEXT };
    let g = ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(theme::BODY - 1.0), col);
    let size = Vec2::new(g.size().x + 20.0, 26.0);
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    let fill = if on {
        theme::WARN_BG
    } else if resp.hovered() {
        Color32::from_rgb(0x4A, 0x46, 0x40)
    } else {
        theme::RAISED
    };
    let p = ui.painter();
    p.rect_filled(r, 13.0, fill);
    if on {
        p.rect_stroke(r, 13.0, Stroke::new(1.0_f32, theme::ACCENT.gamma_multiply(0.6)), StrokeKind::Inside);
    }
    p.galley(r.center() - g.size() / 2.0, g, col);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The search text with `token` added, or taken out when it is there.
/// A filter of the same kind ("tam:", "antes:"…) is replaced.
fn toggle_token(search: &str, token: &str) -> String {
    let words: Vec<&str> = search.split_whitespace().collect();
    let mut out: Vec<&str> = Vec::new();
    if words.contains(&token) {
        out = words.into_iter().filter(|w| *w != token).collect();
    } else {
        let key = token.split(':').next().unwrap_or("");
        let same_kind = |w: &str| key != "tipo" && key != "ext" && w.split_once(':').map(|(k, _)| k == key).unwrap_or(false);
        out.extend(words.into_iter().filter(|w| !same_kind(w)));
        out.push(token);
    }
    let mut s = out.join(" ");
    if !s.is_empty() {
        s.push(' ');
    }
    s
}

/// Tabs side by side in one rounded bar; each as wide as its name plus an
/// equal share of the room left.
fn segmented(ui: &mut egui::Ui, tabs: &[Tab], current: &mut Tab, label: impl Fn(Tab) -> String) {
    let w = ui.available_width().min(PANEL_CONTENT_W);
    let (r, _) = ui.allocate_exact_size(Vec2::new(w, 30.0), Sense::hover());
    ui.painter().rect_filled(r, 7.0, theme::FIELD);
    let font = egui::FontId::proportional(theme::BODY - 0.5);
    let widths: Vec<f32> = tabs.iter().map(|&t| ui.painter().layout_no_wrap(label(t), font.clone(), theme::TEXT).size().x).collect();
    let extra = ((w - widths.iter().sum::<f32>()) / tabs.len() as f32).max(0.0);
    let mut x = r.left();
    for (i, &t) in tabs.iter().enumerate() {
        let seg = widths[i] + extra;
        let cell = Rect::from_min_size(Pos2::new(x, r.top()), Vec2::new(seg, r.height())).shrink(3.0);
        x += seg;
        let resp = ui.interact(cell, ui.id().with(("segmento", i)), Sense::click());
        let on = *current == t;
        let p = ui.painter();
        if on {
            p.rect_filled(cell, 5.0, theme::RAISED);
        } else if resp.hovered() {
            p.rect_filled(cell, 5.0, theme::RAISED.gamma_multiply(0.5));
        }
        let col = if on || resp.hovered() { theme::TEXT } else { theme::TEXT_DIM };
        let mut job =
            egui::text::LayoutJob::single_section(label(t), egui::TextFormat { font_id: font.clone(), color: col, ..Default::default() });
        job.wrap =
            egui::text::TextWrapping { max_width: cell.width() - 6.0, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
        let g = p.layout_job(job);
        p.galley(cell.center() - g.size() / 2.0, g, col);
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            *current = t;
        }
    }
}

/// One row of a cleanup list: a title cut with "…", a dim line under it
/// and a figure at the right. With `check`, a tick box at the left; the
/// second value says whether the click went to the box.
fn list_row(
    ui: &mut egui::Ui,
    title: &str,
    detail: &str,
    right: &str,
    right_col: Color32,
    check: Option<&mut bool>,
    selected: bool,
) -> (egui::Response, bool) {
    let w = ui.available_width().min(PANEL_CONTENT_W);
    list_row_w(ui, w, title, detail, right, right_col, check, selected)
}

#[allow(clippy::too_many_arguments)]
fn list_row_w(
    ui: &mut egui::Ui,
    w: f32,
    title: &str,
    detail: &str,
    right: &str,
    right_col: Color32,
    check: Option<&mut bool>,
    selected: bool,
) -> (egui::Response, bool) {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 38.0), Sense::click());
    let p = ui.painter();
    if selected {
        p.rect_filled(r, 4.0, theme::RAISED);
        p.rect_filled(Rect::from_min_size(r.min, Vec2::new(3.0, r.height())), 1.0, theme::ACCENT);
    } else if resp.hovered() {
        p.rect_filled(r, 4.0, theme::RAISED);
    }
    let mut x = r.left() + 8.0;
    let mut toggled = false;
    if let Some(c) = check {
        let bx = Rect::from_min_size(Pos2::new(x, r.center().y - 7.0), Vec2::splat(14.0));
        let on_box = resp.interact_pointer_pos().map(|q| q.x < bx.right() + 6.0).unwrap_or(false);
        if resp.clicked() && on_box {
            *c = !*c;
            toggled = true;
        }
        p.rect_stroke(bx, 3.0, Stroke::new(1.2_f32, if *c { theme::ACCENT } else { theme::TEXT_DIM }), StrokeKind::Inside);
        if *c {
            p.rect_filled(bx.shrink(3.0), 1.5, theme::ACCENT);
        }
        x += 22.0;
    }
    let right_g = p.layout_no_wrap(right.to_string(), egui::FontId::proportional(theme::BODY), right_col);
    let text_w = (r.right() - 8.0 - right_g.size().x - 8.0 - x).max(20.0);
    let cut = |text: &str, size: f32, col: Color32| {
        let mut job = egui::text::LayoutJob::single_section(
            text.to_string(),
            egui::TextFormat { font_id: egui::FontId::proportional(size), color: col, ..Default::default() },
        );
        job.wrap = egui::text::TextWrapping { max_width: text_w, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
        p.layout_job(job)
    };
    p.galley(Pos2::new(x, r.top() + 4.0), cut(title, theme::BODY, theme::TEXT), theme::TEXT);
    p.galley(Pos2::new(x, r.top() + 21.0), cut(detail, theme::SMALL, theme::TEXT_DIM), theme::TEXT_DIM);
    p.galley(Pos2::new(r.right() - 8.0 - right_g.size().x, r.top() + 4.0), right_g, right_col);
    (resp, toggled)
}
