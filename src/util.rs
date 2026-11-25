//! Small helpers: sizes, dates, saved preferences and Finder actions.

use std::path::{Path, PathBuf};

/// "6,23 MB": three significant digits, decimal comma.
pub fn format_size(bytes: u64, base10: bool) -> String {
    let k = if base10 { 1000.0 } else { 1024.0 };
    let units = ["B", "kB", "MB", "GB", "TB", "PB"];
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1000.0 && u < units.len() - 1 {
        v /= k;
        u += 1;
    }
    if u == 0 {
        return format!("{} B", bytes);
    }
    let s = if v < 10.0 {
        format!("{:.2}", v)
    } else if v < 100.0 {
        format!("{:.1}", v)
    } else {
        format!("{:.0}", v)
    };
    format!("{} {}", s.replace('.', ","), units[u])
}

/// "1.234.567"
pub fn group_digits(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(c);
    }
    out
}

/// "1.234.567 bytes"
pub fn format_bytes(bytes: u64) -> String {
    let s = bytes.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(c);
    }
    format!("{} bytes", out)
}

/// Local date and time as "dd/mm/aaaa hh:mm".
pub fn format_date(secs: f64) -> String {
    if secs <= 0.0 {
        return "—".into();
    }
    let t = secs as libc::time_t;
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() {
            return "—".into();
        }
        format!("{:02}/{:02}/{:04} {:02}:{:02}", tm.tm_mday, tm.tm_mon + 1, tm.tm_year + 1900, tm.tm_hour, tm.tm_min)
    }
}

pub fn format_date_secs(secs: f64) -> String {
    if secs <= 0.0 {
        return "—".into();
    }
    let t = secs as libc::time_t;
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() {
            return "—".into();
        }
        format!("{:02}/{:02}/{:04} {:02}:{:02}:{:02}", tm.tm_mday, tm.tm_mon + 1, tm.tm_year + 1900, tm.tm_hour, tm.tm_min, tm.tm_sec)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DeleteTargets {
    Nothing,
    OnlyFiles,
    FilesAndFolders,
}

#[derive(Clone, Debug)]
pub struct Prefs {
    pub mapping: String,
    pub palette: String,
    pub gradient: f32,
    pub draw_items: String,
    pub physical: bool,
    pub base10: bool,
    pub delete: DeleteTargets,
    pub confirm_delete: bool,
    pub show_entire_volume: bool,
    /// Follow changes on disk after a scan.
    pub live: bool,
    pub recent: Vec<String>,
}

impl Default for Prefs {
    fn default() -> Self {
        // Defaults from the original's Info.plist (GPApplicationDefaults).
        Prefs {
            mapping: "folder".into(),
            palette: "CoffeeBeans".into(),
            gradient: 0.5,
            draw_items: "packages and files".into(),
            physical: true,
            base10: false,
            delete: DeleteTargets::Nothing,
            confirm_delete: true,
            show_entire_volume: false,
            live: true,
            recent: Vec::new(),
        }
    }
}

/// Where the app keeps its preferences and snapshots. The folder of the
/// app's old name ("MapaDeDisco") is moved over the first time.
pub fn data_dir() -> Option<PathBuf> {
    let support = PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support");
    let dir = support.join("Tesela");
    let old = support.join("MapaDeDisco");
    if !dir.exists() && old.is_dir() {
        let _ = std::fs::rename(&old, &dir);
    }
    Some(dir)
}

fn prefs_path() -> Option<PathBuf> {
    Some(data_dir()?.join("preferencias.txt"))
}

impl Prefs {
    pub fn load() -> Prefs {
        let mut p = Prefs::default();
        let Some(path) = prefs_path() else { return p };
        let Ok(text) = std::fs::read_to_string(path) else { return p };
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            match k {
                "mapping" => p.mapping = v.into(),
                "palette" => p.palette = v.into(),
                "gradient" => p.gradient = v.parse().unwrap_or(0.5),
                "draw_items" => p.draw_items = v.into(),
                "physical" => p.physical = v == "true",
                "base10" => p.base10 = v == "true",
                "delete" => {
                    p.delete = match v {
                        "files" => DeleteTargets::OnlyFiles,
                        "all" => DeleteTargets::FilesAndFolders,
                        _ => DeleteTargets::Nothing,
                    }
                }
                "confirm_delete" => p.confirm_delete = v == "true",
                "show_entire_volume" => p.show_entire_volume = v == "true",
                "live" => p.live = v == "true",
                "recent" => p.recent.push(v.into()),
                _ => {}
            }
        }
        p
    }

    pub fn save(&self) {
        let Some(path) = prefs_path() else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let mut s = String::new();
        s += &format!("mapping={}\n", self.mapping);
        s += &format!("palette={}\n", self.palette);
        s += &format!("gradient={}\n", self.gradient);
        s += &format!("draw_items={}\n", self.draw_items);
        s += &format!("physical={}\n", self.physical);
        s += &format!("base10={}\n", self.base10);
        s += &format!(
            "delete={}\n",
            match self.delete {
                DeleteTargets::Nothing => "nothing",
                DeleteTargets::OnlyFiles => "files",
                DeleteTargets::FilesAndFolders => "all",
            }
        );
        s += &format!("confirm_delete={}\n", self.confirm_delete);
        s += &format!("show_entire_volume={}\n", self.show_entire_volume);
        s += &format!("live={}\n", self.live);
        for r in &self.recent {
            s += &format!("recent={}\n", r);
        }
        let _ = std::fs::write(path, s);
    }

    pub fn add_recent(&mut self, p: &Path) {
        let s = p.to_string_lossy().to_string();
        self.recent.retain(|r| r != &s);
        self.recent.insert(0, s);
        self.recent.truncate(10);
        self.save();
    }
}

pub fn open_item(p: &Path) {
    let _ = std::process::Command::new("open").arg(p).spawn();
}

pub fn reveal_item(p: &Path) {
    let _ = std::process::Command::new("open").arg("-R").arg(p).spawn();
}

/// The Quick Look window on screen, if any.
static QUICK_LOOK: std::sync::Mutex<Option<std::process::Child>> = std::sync::Mutex::new(None);

/// Show `p` in Quick Look; like the Finder, asking again closes it.
pub fn quick_look(p: &Path) {
    let Ok(mut open) = QUICK_LOOK.lock() else { return };
    if let Some(mut c) = open.take() {
        if matches!(c.try_wait(), Ok(None)) {
            let _ = c.kill();
            let _ = c.wait();
            return;
        }
    }
    *open = std::process::Command::new("qlmanage")
        .arg("-p")
        .arg(p)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok();
}

/// Move items to the Trash through Finder (so "Put Back" works there too).
/// For each path: where it ended up in the Trash, or None if it was not moved.
pub fn trash_items(paths: &[PathBuf]) -> Vec<Option<PathBuf>> {
    const SCRIPT: &str = r#"on run argv
    set out to {}
    repeat with p in argv
        try
            set a to (POSIX file (contents of p)) as alias
            tell application "Finder" to set r to delete a
            set end of out to POSIX path of (r as alias)
        on error
            set end of out to ""
        end try
    end repeat
    set AppleScript's text item delimiters to linefeed
    return out as text
end run"#;
    let mut result = Vec::with_capacity(paths.len());
    for chunk in paths.chunks(200) {
        let out = std::process::Command::new("osascript")
            .arg("-e")
            .arg(SCRIPT)
            .args(chunk)
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
            .unwrap_or_default();
        let mut lines = out.lines();
        for p in chunk {
            let line = lines.next().unwrap_or("").trim_end_matches('/');
            let moved = !present(p);
            result.push(if moved && !line.is_empty() {
                Some(PathBuf::from(line))
            } else if moved {
                // Gone, but the Trash location is unknown: cannot be undone.
                Some(PathBuf::new())
            } else {
                None
            });
        }
    }
    result
}

/// Bring an item back from the Trash to where it was.
pub fn put_back(trashed: &Path, orig: &Path) -> Result<(), String> {
    if trashed.as_os_str().is_empty() || !present(trashed) {
        return Err("ya no está en la Papelera".into());
    }
    if present(orig) {
        return Err("ya hay algo con ese nombre".into());
    }
    std::fs::rename(trashed, orig).map_err(|e| e.to_string())
}

/// Whether something is at `p` (a broken link counts).
pub fn present(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok()
}

#[cfg(test)]
mod trash_tests {
    use super::*;

    /// Touches the real Trash through Finder: run by hand with
    /// `cargo test -- --ignored trash_and_put_back`.
    #[test]
    #[ignore]
    fn trash_and_put_back() {
        let dir = std::env::temp_dir().join("tesela-papelera");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("prueba papelera \"comillas\".txt");
        std::fs::write(&f, b"hola").unwrap();
        let r = trash_items(std::slice::from_ref(&f));
        let trashed = r[0].clone().expect("moved");
        assert!(!present(&f));
        assert!(present(&trashed), "{:?}", trashed);
        put_back(&trashed, &f).unwrap();
        assert!(present(&f));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
