//! Palettes, the 256-step shading of each palette colour, and the rules
//! that pick a colour for each file (docs/MECHANICS.md, "Colours").

use crate::tree::{Entry, Tree, NONE};

pub struct Palette {
    pub key: &'static str,
    pub name: &'static str,
    pub colors: &'static [u32],
}

/// Colours read from the original's palette files, in stored order.
pub const PALETTES: &[Palette] = &[
    Palette {
        key: "CoffeeBeans", name: "Granos de café", colors: &[0x666600, 0x993300, 0xCC6666, 0xCC6633, 0xFFCC66, 0xCC9933, 0xCC3333]
    },
    Palette {
        key: "BlueSkyTulips",
        name: "Tulipanes con cielo azul",
        colors: &[0xFFCC66, 0xFF3333, 0xFF99CC, 0xCC6666, 0x333399, 0x336600, 0x99CC66],
    },
    Palette { key: "Bujumbura", name: "Bujumbura", colors: &[0x4197E3, 0xA5BE0E, 0xE0D752, 0xCCA066, 0x6B4F2E, 0xBE6D0E, 0xBE420E] },
    Palette {
        key: "Daytona",
        name: "Playa de Daytona",
        colors: &[0x339900, 0x66FF33, 0x99FF99, 0x003399, 0x99CCFF, 0x3399FF, 0xFFFF99, 0xCCCC66, 0xCC9933, 0x996600],
    },
    Palette {
        key: "FengShui",
        name: "Feng Shui",
        colors: &[0x007CC6, 0x8FCDEA, 0x7CC6A2, 0xB7DD7E, 0xFEFA54, 0xF7C600, 0xD39907, 0xE87D18, 0xDF4527],
    },
    Palette {
        key: "FlyingGeese",
        name: "Magia magenta",
        colors: &[0xFAD843, 0xD9C447, 0xA29E57, 0x6A7469, 0x479FCF, 0x586EA0, 0x8A53D1, 0xDD43D9, 0xF948D7],
    },
    Palette {
        key: "GreenEggs",
        name: "Huevos verdes",
        colors: &[0x58A866, 0xAAE009, 0x9EFC7D, 0xFFF07A, 0xFBBF51, 0xFFFF00, 0x009ACD, 0xFF2626, 0xE85AAA, 0xD1C57E, 0xCE95C8, 0x5ABFC6],
    },
    Palette {
        key: "Heatmap-12",
        name: "Mapa térmico 12",
        colors: &[0x0000C0, 0x0010FF, 0x0060FF, 0x009EFF, 0x00F0FF, 0x3FFFBC, 0x8FFF6F, 0xCFFF2F, 0xFFDF00, 0xFF8E00, 0xFF4000, 0xFF0000],
    },
    Palette {
        key: "Heatmap-23",
        name: "Mapa térmico 23",
        colors: &[
            0x0000C0, 0x0000EE, 0x0010FF, 0x0030FF, 0x0060FF, 0x0080FF, 0x009EFF, 0x00CFFF, 0x00F0FF, 0x1FFFDF, 0x3FFFBC, 0x5FFF9F,
            0x8FFF6F, 0xAFFF4E, 0xCFFF2F, 0xFFFF00, 0xFFDF00, 0xFFAF00, 0xFF8E00, 0xFF6E00, 0xFF4000, 0xFF1E00, 0xFF0000,
        ],
    },
    Palette {
        key: "LagoonNebula",
        name: "Niebla lacustre",
        colors: &[0x325086, 0x9ED5AE, 0xD86562, 0x845D4E, 0xF4AD6F, 0x98C8D6, 0x5A272C, 0xCFAD4B],
    },
    Palette { key: "Monaco", name: "Mónaco", colors: &[0xEC8921, 0xDB4621, 0xD92130, 0x38B236, 0x3DBFCC, 0x2A91D2, 0x7378D4] },
    Palette {
        key: "MossAndLichen",
        name: "Musgo y liquen",
        colors: &[0x003333, 0x006666, 0x009999, 0x99CCCC, 0xFFFFCC, 0xCCCC99, 0x999966, 0x666633],
    },
    Palette {
        key: "OliveSunset",
        name: "Ocaso oliváceo",
        colors: &[0x990033, 0xCC0033, 0xFF9966, 0xFFFFCC, 0xCCCC99, 0xCCCC33, 0x999900, 0x666600, 0x003366, 0x006699, 0x3399CC, 0x99CCCC],
    },
    Palette {
        key: "OrigamiMice",
        name: "Ratón papiroflexia",
        colors: &[0xC6CB00, 0xDEB64A, 0x8479AD, 0x5ABA10, 0x006152, 0x8C8A6B, 0xC61400, 0x5AC3BD, 0xCE61A5],
    },
    Palette {
        key: "Rainbow",
        name: "Arcoíris",
        colors: &[
            0xFFB554, 0xFFA054, 0xFF8054, 0xFF5454, 0xE64C8D, 0xD145C1, 0x8C3FC0, 0x5240C3, 0x4262C7, 0x438CCB, 0x46ACD3, 0x45D2B0,
            0x4DC742, 0x8CD466, 0xC8E64C, 0xFFFF54,
        ],
    },
];

/// Colours of the change mapping: new, grew, same, shrank.
pub const CHANGE_COLORS: &[u32] = &[0xE0533D, 0xE8A83E, 0x6B675F, 0x4FA36A];
pub const CHANGE_NAMES: &[&str] = &["Nuevo", "Creció", "Igual", "Encogió"];

/// The colours a mapping paints with: its own for changes, else the palette.
pub fn colors_for(m: Mapping, palette: usize) -> &'static [u32] {
    if m == Mapping::Change {
        CHANGE_COLORS
    } else {
        PALETTES[palette].colors
    }
}

pub fn palette_index(key: &str) -> usize {
    PALETTES.iter().position(|p| p.key == key).unwrap_or(0)
}

pub fn rgb_of(c: u32) -> [u8; 3] {
    [(c >> 16) as u8, (c >> 8) as u8, c as u8]
}

fn rgb_to_hsb(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let s = if max > 0.0 { d / max } else { 0.0 };
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        ((g - b) / d).rem_euclid(6.0) / 6.0
    } else if max == g {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    (h, s, max)
}

fn hsb_to_rgb(h: f32, s: f32, v: f32) -> [u8; 3] {
    let h6 = (h * 6.0).rem_euclid(6.0);
    let i = h6.floor();
    let f = h6 - i;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    let (r, g, b) = match i as i32 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    let c = |x: f32| (x.clamp(0.0, 1.0) * 255.0) as u8;
    [c(r), c(g), c(b)]
}

/// 256 shades per palette colour: 0 = darkest, 255 = lightest.
/// Built as in GradientRectangleDrawer initGradientColors (0x10001751c).
pub fn gradient_table(colors: &[u32], gradient: f32) -> Vec<[[u8; 3]; 256]> {
    colors
        .iter()
        .map(|&c| {
            let [r, g, b] = rgb_of(c);
            let (h, s, v) = rgb_to_hsb(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
            let mut out = [[0u8; 3]; 256];
            // Darker half: 128 steps going down to brightness * (1 - gradient).
            for e in 0..128usize {
                let k = (128 - e) as f32;
                let f = 1.0 - gradient * k / 128.0;
                out[e] = hsb_to_rgb(h, s, v * f);
            }
            // Lighter half: brightness rises first, then saturation drops.
            for k in 0..128usize {
                let adj = gradient * (k as f32) / 128.0 * ((1.0 - v) + s);
                out[128 + k] = if adj < 1.0 - v { hsb_to_rgb(h, s, v + adj) } else { hsb_to_rgb(h, (1.0 - v) + s - adj, 1.0) };
            }
            out
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mapping {
    Folder,
    TopFolder,
    Extension,
    Name,
    Level,
    Size,
    Creation,
    Modification,
    Access,
    FileType,
    /// Compared with an earlier scan (see snapshot.rs).
    Change,
    Nothing,
}

pub const MAPPINGS: &[(Mapping, &str)] = &[
    (Mapping::Folder, "Carpeta"),
    (Mapping::TopFolder, "Carpeta superior"),
    (Mapping::Extension, "Extensión"),
    (Mapping::Name, "Nombre"),
    (Mapping::Level, "Nivel"),
    (Mapping::Size, "Tamaño"),
    (Mapping::Creation, "Creación"),
    (Mapping::Modification, "Último cambio"),
    (Mapping::Access, "Último acceso"),
    (Mapping::FileType, "Tipo de archivo"),
    (Mapping::Change, "Cambios desde otro escaneo"),
    (Mapping::Nothing, "Ninguno"),
];

pub fn mapping_name(m: Mapping) -> &'static str {
    MAPPINGS.iter().find(|(k, _)| *k == m).map(|(_, n)| *n).unwrap_or("")
}

pub fn mapping_key(m: Mapping) -> &'static str {
    match m {
        Mapping::Folder => "folder",
        Mapping::TopFolder => "top folder",
        Mapping::Extension => "extension",
        Mapping::Name => "name",
        Mapping::Level => "level",
        Mapping::Size => "size",
        Mapping::Creation => "creation",
        Mapping::Modification => "modification",
        Mapping::Access => "access",
        Mapping::FileType => "uniform type",
        Mapping::Change => "change",
        Mapping::Nothing => "nothing",
    }
}

pub fn mapping_from_key(k: &str) -> Mapping {
    MAPPINGS.iter().map(|(m, _)| *m).find(|m| mapping_key(*m) == k).unwrap_or(Mapping::Folder)
}

/// File-type ranking from the original's defaults (most specific first).
pub const TYPE_RANKING: &[(&str, &[&str])] = &[
    ("Películas", &["mov", "mp4", "m4v", "avi", "mkv", "mpg", "mpeg", "wmv", "webm", "3gp", "flv"]),
    ("Audio", &["mp3", "m4a", "aac", "wav", "aif", "aiff", "flac", "ogg", "wma", "caf", "alac", "opus"]),
    (
        "Imágenes",
        &["jpg", "jpeg", "png", "gif", "tif", "tiff", "heic", "bmp", "raw", "cr2", "nef", "dng", "psd", "svg", "webp", "ico", "icns"],
    ),
    ("Aplicaciones", &["app"]),
    ("Paquetes", &[]),
    ("Archivos comprimidos", &["zip", "gz", "tgz", "bz2", "xz", "7z", "rar", "tar", "dmg", "iso", "pkg", "jar", "sparseimage"]),
    ("Ejecutables", &["exe", "dylib", "so", "o", "a", "bin", "sh", "command"]),
    (
        "Datos",
        &[
            "pdf", "txt", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "json", "xml", "csv", "html", "db", "sqlite", "plist", "log", "dat",
            "rtf", "md",
        ],
    ),
    ("Otros tipos", &[]),
];

fn type_rank(e: &Entry) -> usize {
    let ext = e.extension();
    if e.is_dir {
        if ext == "app" {
            return 3;
        }
        return 4;
    }
    for (i, (_, exts)) in TYPE_RANKING.iter().enumerate() {
        if exts.contains(&ext.as_str()) {
            return i;
        }
    }
    TYPE_RANKING.len() - 1
}

/// String hash used to spread names over the palette (estimated: the
/// original uses the system's string hash).
pub fn str_hash(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h ^ (h >> 29)
}

/// Bounds the size and time mappings need, measured over the tree in view.
pub struct MappingContext {
    pub max_size: u64,
    pub min_time: f64,
    pub max_time: f64,
}

/// Earliest time the time mappings use: 01/01/2001 00:00 (original default).
pub const MIN_TIME_BOUND: f64 = 978_307_200.0;

pub fn context_for(tree: &Tree, top: u32, mapping: Mapping) -> MappingContext {
    let mut ctx = MappingContext { max_size: 0, min_time: f64::MAX, max_time: now() };
    let mut stack = vec![top];
    while let Some(d) = stack.pop() {
        for &k in &tree.children[d as usize] {
            let e = &tree.entries[k as usize];
            if e.removed {
                continue;
            }
            if e.is_dir {
                stack.push(k);
            } else {
                ctx.max_size = ctx.max_size.max(e.size);
                let t = time_value(e, mapping);
                if t > 0.0 {
                    ctx.min_time = ctx.min_time.min(t);
                }
            }
        }
    }
    if ctx.min_time == f64::MAX || ctx.min_time < MIN_TIME_BOUND {
        ctx.min_time = ctx.min_time.max(MIN_TIME_BOUND).min(ctx.max_time);
    }
    ctx
}

pub fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

fn time_value(e: &Entry, m: Mapping) -> f64 {
    match m {
        Mapping::Creation => e.created,
        Mapping::Access => e.accessed,
        _ => e.modified,
    }
}

/// What is being coloured: an item, plus where it sits.
pub struct Painted<'a> {
    /// The item's id (for a grouped block: the folder's).
    pub id: u32,
    pub entry: &'a Entry,
    /// The folder it is in (for a grouped block: the folder itself).
    pub folder: u32,
    /// Folder levels between the folder in view and the item.
    pub depth: u32,
    /// First folder below the folder in view on the way to the item.
    pub top_folder: u32,
}

/// Palette colour index for an item (FileItemMapping colorIndexForHash
/// 0x10001e654 = hash % n; level/time clamp; size counts down).
pub fn color_index(tree: &Tree, p: &Painted, m: Mapping, ctx: &MappingContext, n: usize) -> usize {
    let n64 = n as u64;
    match m {
        Mapping::Folder => (str_hash(&tree.entries[p.folder as usize].name) % n64) as usize,
        Mapping::TopFolder => {
            if p.top_folder == NONE {
                0
            } else {
                (str_hash(&tree.entries[p.top_folder as usize].name) % n64) as usize
            }
        }
        Mapping::Extension => (str_hash(&p.entry.extension()) % n64) as usize,
        Mapping::Name => (str_hash(&p.entry.name) % n64) as usize,
        Mapping::Level => (p.depth as usize).min(n - 1),
        Mapping::Size => {
            // Halve the largest size until it drops below the item's size.
            let mut hash = 0usize;
            let mut bound = ctx.max_size;
            while bound >= 0x802 && p.entry.size <= bound / 2 {
                hash += 1;
                bound /= 2;
            }
            (n - 1).saturating_sub(hash)
        }
        Mapping::Creation | Mapping::Modification | Mapping::Access => {
            let age = ctx.max_time - time_value(p.entry, m);
            let mut range = ctx.max_time - ctx.min_time;
            let mut hash = 0usize;
            while range > 60.0 && age < range {
                hash += 1;
                range *= 0.5;
            }
            hash.min(n - 1)
        }
        Mapping::FileType => type_rank(p.entry).min(n - 1),
        Mapping::Change => tree.change.as_ref().and_then(|c| c.get(p.id as usize).copied()).unwrap_or(crate::snapshot::SAME) as usize % n,
        Mapping::Nothing => 0,
    }
}

/// Text shown next to each palette colour, when the mapping has a meaning.
pub fn legend(m: Mapping, i: usize, n: usize, ctx: &MappingContext, base10: bool) -> Option<String> {
    match m {
        Mapping::Level => Some(if i == 0 {
            "Nivel exterior".to_string()
        } else if i == n - 1 {
            "Niveles inferiores".to_string()
        } else {
            format!("Nivel {}", i)
        }),
        Mapping::Size => {
            let hash = n - 1 - i;
            let upper = ctx.max_size >> hash;
            let lower = upper / 2;
            Some(if i == 0 {
                format!("< {}", crate::util::format_size(upper, base10))
            } else {
                format!("{} – {}", crate::util::format_size(lower, base10), crate::util::format_size(upper, base10))
            })
        }
        Mapping::Creation | Mapping::Modification | Mapping::Access => {
            let range = ctx.max_time - ctx.min_time;
            let hi = range / f64::powi(2.0, i as i32);
            let days = |s: f64| (s / 86400.0).round() as i64;
            Some(if i == n - 1 {
                "Más reciente".to_string()
            } else if i == 0 {
                format!("Hace {} días o más", days(hi / 2.0))
            } else {
                format!("Hace {} – {} días", days(hi / 2.0), days(hi))
            })
        }
        Mapping::Change => CHANGE_NAMES.get(i).map(|s| s.to_string()),
        Mapping::FileType => {
            if i < TYPE_RANKING.len() {
                if i == n - 1 && n < TYPE_RANKING.len() {
                    Some("Otros tipos".into())
                } else {
                    Some(TYPE_RANKING[i].0.to_string())
                }
            } else {
                None
            }
        }
        _ => None,
    }
}
