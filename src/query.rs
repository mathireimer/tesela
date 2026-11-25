//! The search box language: words in the name plus filters, e.g.
//! `viaje ext:mov,mp4 tam:>1G antes:6m tipo:video`.

use crate::colors::TYPE_RANKING;
use crate::tree::Entry;

/// Shown when the mouse rests on the search box.
pub const HELP: &str = "Palabras: partes del nombre (todas deben estar)\n\
ext:mov,mp4 — extensión\n\
tam:>1G  tam:<500M  tam:10M..2G — tamaño (k, M, G, T)\n\
antes:6m — sin cambios desde hace más de 6 meses\n\
despues:2s — cambiado en las últimas 2 semanas\n\
   (d días, s semanas, m meses, a años)\n\
tipo:video, audio, imagen, comprimido, app, documento\n\
También en inglés: size:, older:, newer:, type:";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Query {
    words: Vec<String>,
    exts: Vec<String>,
    min: Option<u64>,
    max: Option<u64>,
    /// Changed before this many seconds ago.
    older: Option<f64>,
    /// Changed within this many seconds.
    newer: Option<f64>,
    /// Indexes into TYPE_RANKING.
    kinds: Vec<usize>,
    /// Parts that could not be read.
    pub errors: Vec<String>,
}

fn parse_size(s: &str) -> Option<u64> {
    let s = s.trim().to_lowercase().replace(',', ".");
    let s = s.trim_end_matches('b');
    let (num, mul) = match s.chars().last()? {
        'k' => (&s[..s.len() - 1], 1u64 << 10),
        'm' => (&s[..s.len() - 1], 1 << 20),
        'g' => (&s[..s.len() - 1], 1 << 30),
        't' => (&s[..s.len() - 1], 1 << 40),
        _ => (s, 1),
    };
    let v: f64 = num.trim().parse().ok()?;
    (v >= 0.0).then_some((v * mul as f64) as u64)
}

fn parse_age(s: &str) -> Option<f64> {
    let s = s.trim().to_lowercase().replace(',', ".");
    let unit = s.chars().last()?;
    let days = match unit {
        'd' => 1.0,
        's' | 'w' => 7.0,
        'm' => 30.0,
        'a' | 'y' => 365.0,
        _ => return None,
    };
    let v: f64 = s[..s.len() - unit.len_utf8()].parse().ok()?;
    Some(v * days * 86_400.0)
}

fn kind_index(s: &str) -> Option<usize> {
    let s = s.to_lowercase();
    let i = match s.as_str() {
        "video" | "vídeo" | "videos" | "película" | "pelicula" | "peliculas" | "películas" | "movie" | "movies" => 0,
        "audio" | "música" | "musica" | "music" | "sonido" => 1,
        "imagen" | "imágenes" | "imagenes" | "foto" | "fotos" | "image" | "images" | "photo" => 2,
        "app" | "apps" | "aplicación" | "aplicacion" | "aplicaciones" => 3,
        "comprimido" | "comprimidos" | "zip" | "archivo" | "archive" | "dmg" => 5,
        "ejecutable" | "ejecutables" | "binario" | "binary" => 6,
        "documento" | "documentos" | "datos" | "doc" | "docs" | "data" | "document" => 7,
        _ => return None,
    };
    Some(i)
}

pub fn parse(text: &str) -> Query {
    let mut q = Query::default();
    for tok in text.split_whitespace() {
        let Some((key, val)) = tok.split_once(':') else {
            q.words.push(tok.to_lowercase());
            continue;
        };
        let ok = match key.to_lowercase().as_str() {
            "ext" | "extension" | "extensión" => {
                q.exts.extend(val.split(',').filter(|e| !e.is_empty()).map(|e| e.trim_start_matches('.').to_lowercase()));
                true
            }
            "tam" | "tamaño" | "size" => {
                if let Some((a, b)) = val.split_once("..") {
                    q.min = parse_size(a);
                    q.max = parse_size(b);
                    q.min.is_some() && q.max.is_some()
                } else if let Some(v) = val.strip_prefix(">=").or_else(|| val.strip_prefix('>')) {
                    q.min = parse_size(v);
                    q.min.is_some()
                } else if let Some(v) = val.strip_prefix("<=").or_else(|| val.strip_prefix('<')) {
                    q.max = parse_size(v);
                    q.max.is_some()
                } else {
                    q.min = parse_size(val);
                    q.min.is_some()
                }
            }
            "antes" | "older" | "viejo" => {
                q.older = parse_age(val);
                q.older.is_some()
            }
            "despues" | "después" | "newer" | "nuevo" => {
                q.newer = parse_age(val);
                q.newer.is_some()
            }
            "tipo" | "type" => {
                let mut ok = true;
                for k in val.split(',') {
                    match kind_index(k) {
                        Some(i) => q.kinds.push(i),
                        None => ok = false,
                    }
                }
                ok
            }
            _ => {
                // Not a filter after all: part of a name like "a:b".
                q.words.push(tok.to_lowercase());
                true
            }
        };
        if !ok {
            q.errors.push(tok.to_string());
        }
    }
    q
}

impl Query {
    /// True when nothing would narrow the search (or only 1-letter words).
    pub fn is_empty(&self) -> bool {
        let words: usize = self.words.iter().map(|w| w.chars().count()).sum();
        words < 2
            && self.exts.is_empty()
            && self.min.is_none()
            && self.max.is_none()
            && self.older.is_none()
            && self.newer.is_none()
            && self.kinds.is_empty()
    }

    /// Whether a file (or a package drawn as one) matches.
    pub fn matches(&self, e: &Entry, now: f64) -> bool {
        if e.is_dir && !e.is_package {
            return false;
        }
        if !self.words.is_empty() {
            let name = e.name.to_lowercase();
            if !self.words.iter().all(|w| name.contains(w.as_str())) {
                return false;
            }
        }
        if !self.exts.is_empty() && !self.exts.contains(&e.extension()) {
            return false;
        }
        if self.min.map(|m| e.size < m).unwrap_or(false) || self.max.map(|m| e.size > m).unwrap_or(false) {
            return false;
        }
        if let Some(o) = self.older {
            if e.modified <= 0.0 || e.modified > now - o {
                return false;
            }
        }
        if let Some(n) = self.newer {
            if e.modified < now - n {
                return false;
            }
        }
        if !self.kinds.is_empty() {
            let ext = e.extension();
            let rank = TYPE_RANKING.iter().position(|(_, exts)| exts.contains(&ext.as_str()));
            let rank = if e.is_package {
                if ext == "app" {
                    Some(3)
                } else {
                    Some(4)
                }
            } else {
                rank
            };
            if !rank.map(|r| self.kinds.contains(&r)).unwrap_or(false) {
                return false;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_filters() {
        let q = parse("Viaje ext:MOV,.mp4 tam:>1G antes:6m tipo:video raro:x");
        assert_eq!(q.words, vec!["viaje".to_string(), "raro:x".to_string()]);
        assert_eq!(q.exts, vec!["mov".to_string(), "mp4".to_string()]);
        assert_eq!(q.min, Some(1 << 30));
        assert_eq!(q.older, Some(180.0 * 86_400.0));
        assert_eq!(q.kinds, vec![0]);
        assert!(q.errors.is_empty());
        let q = parse("tam:10M..2,5g despues:2s");
        assert_eq!(q.min, Some(10 << 20));
        assert_eq!(q.max, Some((2.5 * (1u64 << 30) as f64) as u64));
        assert_eq!(q.newer, Some(14.0 * 86_400.0));
        assert_eq!(parse("tam:enorme").errors, vec!["tam:enorme".to_string()]);
        assert!(parse("a").is_empty());
    }

    #[test]
    fn matches_the_demo() {
        let t = crate::tree::Tree::demo();
        let now = t.info.scan_time;
        let q = parse("ext:mov tam:>1M");
        let hits: Vec<&Entry> = t.entries.iter().filter(|e| !e.is_dir && q.matches(e, now)).collect();
        assert!(!hits.is_empty());
        assert!(hits.iter().all(|e| e.extension() == "mov" && e.size > 1 << 20));
        let q = parse("tipo:imagen");
        assert!(t.entries.iter().filter(|e| !e.is_dir).all(|e| !q.matches(e, now) || ["jpg", "png"].contains(&e.extension().as_str())));
    }
}
