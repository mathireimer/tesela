//! Known space-eaters with a name: build output, caches, old installers.
//! Each rule says what the thing is and how it comes back if removed.

use crate::tree::Tree;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Safety {
    /// Rebuilt or downloaded again on its own: safe to remove.
    Safe,
    /// May hold something of yours: look before removing.
    Review,
}

#[derive(Clone, Copy)]
enum Match {
    /// A folder with this exact name.
    Dir(&'static str),
    /// A folder with this name next to a file with that name.
    DirBeside(&'static str, &'static str),
    /// A folder with this name holding a file with that name.
    DirHolding(&'static str, &'static str),
    /// A folder whose full path ends with this.
    PathEnds(&'static str),
    /// Files with one of these extensions directly inside a folder so named.
    FilesIn(&'static str, &'static [&'static str]),
}

pub struct Rule {
    pub title: &'static str,
    /// What it is.
    pub what: &'static str,
    /// What happens if it is removed.
    pub comes_back: &'static str,
    pub safety: Safety,
    /// False when moving it to the Trash makes no sense (the Trash itself).
    pub can_clean: bool,
    m: Match,
}

const fn rule(title: &'static str, what: &'static str, comes_back: &'static str, safety: Safety, m: Match) -> Rule {
    Rule { title, what, comes_back, safety, can_clean: true, m }
}

use Match::*;
use Safety::*;

/// Checked in order; the first match wins and its insides are not checked.
pub const RULES: &[Rule] = &[
    rule(
        "Compilaciones de Xcode",
        "DerivedData: índices y compilaciones intermedias de Xcode.",
        "Xcode lo rehace al compilar; la primera vez tarda más.",
        Safe,
        PathEnds("/Library/Developer/Xcode/DerivedData"),
    ),
    rule(
        "Símbolos de dispositivos para Xcode",
        "Copias de los símbolos de cada versión de iOS que conectaste.",
        "Xcode los vuelve a copiar al conectar el dispositivo.",
        Safe,
        PathEnds("/Library/Developer/Xcode/iOS DeviceSupport"),
    ),
    rule(
        "Cachés del simulador",
        "Cachés de los simuladores de iOS.",
        "Se regeneran al abrir el simulador.",
        Safe,
        PathEnds("/Library/Developer/CoreSimulator/Caches"),
    ),
    rule(
        "Archivos de Xcode",
        "Apps archivadas para publicar (Product → Archive).",
        "No vuelven: bórralos solo si ya no necesitas esas versiones.",
        Review,
        PathEnds("/Library/Developer/Xcode/Archives"),
    ),
    rule(
        "Cachés de apps",
        "Datos temporales que cada app guarda para ir más rápido.",
        "Cada app los regenera; puede ir algo más lenta la primera vez.",
        Safe,
        PathEnds("/Library/Caches"),
    ),
    rule(
        "Registros",
        "Archivos de registro (logs) de apps y del sistema.",
        "Se vuelven a crear; solo sirven para diagnosticar fallos.",
        Safe,
        PathEnds("/Library/Logs"),
    ),
    rule(
        "Copias de iPhone y iPad",
        "Copias de seguridad locales de tus dispositivos.",
        "No vuelven: comprueba que tienes otra copia (iCloud) antes.",
        Review,
        PathEnds("/Library/Application Support/MobileSync/Backup"),
    ),
    rule(
        "Disco de Docker",
        "Imágenes, contenedores y volúmenes de Docker.",
        "Mejor limpiar con `docker system prune` que borrarlo a mano.",
        Review,
        PathEnds("/Library/Containers/com.docker.docker"),
    ),
    rule(
        "Dependencias de JavaScript",
        "node_modules: paquetes descargados por npm, yarn o pnpm.",
        "`npm install` los vuelve a descargar.",
        Safe,
        Dir("node_modules"),
    ),
    rule(
        "Compilaciones de Rust",
        "Carpeta target/ de un proyecto de Cargo.",
        "`cargo build` la rehace.",
        Safe,
        DirBeside("target", "Cargo.toml"),
    ),
    rule(
        "Entornos de Python",
        "Entornos virtuales (venv) con paquetes instalados.",
        "Se recrean con `python -m venv` y `pip install`.",
        Safe,
        DirHolding(".venv", "pyvenv.cfg"),
    ),
    rule(
        "Entornos de Python",
        "Entornos virtuales (venv) con paquetes instalados.",
        "Se recrean con `python -m venv` y `pip install`.",
        Safe,
        DirHolding("venv", "pyvenv.cfg"),
    ),
    rule("Cachés de Python", "__pycache__: código de Python ya compilado.", "Python lo rehace al ejecutar.", Safe, Dir("__pycache__")),
    rule(
        "Compilaciones de webs",
        "Salida de Next.js, Nuxt, Parcel o Turborepo.",
        "Se rehace en el siguiente `build` o `dev`.",
        Safe,
        Dir(".next"),
    ),
    rule(
        "Compilaciones de webs",
        "Salida de Next.js, Nuxt, Parcel o Turborepo.",
        "Se rehace en el siguiente `build` o `dev`.",
        Safe,
        Dir(".nuxt"),
    ),
    rule(
        "Compilaciones de webs",
        "Salida de Next.js, Nuxt, Parcel o Turborepo.",
        "Se rehace en el siguiente `build` o `dev`.",
        Safe,
        Dir(".parcel-cache"),
    ),
    rule(
        "Compilaciones de webs",
        "Salida de Next.js, Nuxt, Parcel o Turborepo.",
        "Se rehace en el siguiente `build` o `dev`.",
        Safe,
        Dir(".turbo"),
    ),
    rule(
        "Cachés de herramientas",
        "Paquetes descargados por Gradle, Maven, npm o Cargo.",
        "Se vuelven a descargar cuando hacen falta.",
        Safe,
        PathEnds("/.gradle/caches"),
    ),
    rule(
        "Cachés de herramientas",
        "Paquetes descargados por Gradle, Maven, npm o Cargo.",
        "Se vuelven a descargar cuando hacen falta.",
        Safe,
        PathEnds("/.m2/repository"),
    ),
    rule(
        "Cachés de herramientas",
        "Paquetes descargados por Gradle, Maven, npm o Cargo.",
        "Se vuelven a descargar cuando hacen falta.",
        Safe,
        PathEnds("/.npm/_cacache"),
    ),
    rule(
        "Cachés de herramientas",
        "Paquetes descargados por Gradle, Maven, npm o Cargo.",
        "Se vuelven a descargar cuando hacen falta.",
        Safe,
        PathEnds("/.cargo/registry"),
    ),
    rule(
        "Caché general (~/.cache)",
        "Modelos, paquetes y datos que guardan herramientas de terminal.",
        "Casi todo se descarga otra vez, pero puede tardar (p. ej. modelos de IA).",
        Review,
        PathEnds("/.cache"),
    ),
    rule(
        "Instaladores descargados",
        "Imágenes de disco e instaladores (.dmg, .pkg, .iso) en Descargas.",
        "No vuelven solos: bórralos si la app ya está instalada.",
        Review,
        FilesIn("Downloads", &["dmg", "pkg", "iso", "mpkg"]),
    ),
    Rule {
        title: "Papelera",
        what: "Lo que ya está en la Papelera sigue ocupando espacio.",
        comes_back: "Vacíala desde el Finder para liberar el espacio.",
        safety: Review,
        can_clean: false,
        m: Dir(".Trash"),
    },
];

/// One item found by a rule.
#[derive(Clone, Copy, Debug)]
pub struct Found {
    pub rule: usize,
    pub id: u32,
}

/// The items below `top` that match a rule, biggest first.
pub fn find(t: &Tree, top: u32) -> Vec<Found> {
    let mut out = Vec::new();
    let top_path = t.path_of(top).to_string_lossy().to_string();
    let mut stack: Vec<(u32, String)> = vec![(top, top_path)];
    while let Some((dir, path)) = stack.pop() {
        let kids = &t.children[dir as usize];
        let has_child = |name: &str| kids.iter().any(|&k| !t.entries[k as usize].removed && t.entries[k as usize].name == name);
        let dir_name = t.entries[dir as usize].name.as_str();
        for &k in kids {
            let e = &t.entries[k as usize];
            if e.removed {
                continue;
            }
            if !e.is_dir {
                for (ri, r) in RULES.iter().enumerate() {
                    if let FilesIn(folder, exts) = r.m {
                        if dir_name == folder && exts.contains(&e.extension().as_str()) {
                            out.push(Found { rule: ri, id: k });
                            break;
                        }
                    }
                }
                continue;
            }
            let full = format!("{}/{}", path, e.name);
            let holds =
                |name: &str| t.children[k as usize].iter().any(|&c| !t.entries[c as usize].removed && t.entries[c as usize].name == name);
            let hit = RULES.iter().position(|r| match r.m {
                Dir(n) => e.name == n,
                DirBeside(n, f) => e.name == n && has_child(f),
                DirHolding(n, f) => e.name == n && holds(f),
                PathEnds(s) => full.ends_with(s),
                FilesIn(..) => false,
            });
            match hit {
                Some(ri) => out.push(Found { rule: ri, id: k }),
                None => {
                    // Apps and other packages hold nothing to clean.
                    if !e.is_package {
                        stack.push((k, full));
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| t.entries[b.id as usize].size.cmp(&t.entries[a.id as usize].size));
    out
}

/// Rule groups in display order: the titles, with their items.
pub fn grouped(t: &Tree, found: &[Found]) -> Vec<(&'static str, Vec<Found>)> {
    let mut groups: Vec<(&'static str, Vec<Found>)> = Vec::new();
    for f in found {
        if t.entries[f.id as usize].removed {
            continue;
        }
        let title = RULES[f.rule].title;
        match groups.iter_mut().find(|(g, _)| *g == title) {
            Some((_, v)) => v.push(*f),
            None => groups.push((title, vec![*f])),
        }
    }
    let size = |v: &Vec<Found>| v.iter().map(|f| t.entries[f.id as usize].size).sum::<u64>();
    groups.sort_by_key(|g| std::cmp::Reverse(size(&g.1)));
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_known_folders_in_the_demo() {
        let t = Tree::demo();
        let found = find(&t, crate::tree::ROOT);
        let titles: Vec<&str> = found.iter().map(|f| RULES[f.rule].title).collect();
        assert!(titles.contains(&"Dependencias de JavaScript"), "{:?}", titles);
        assert!(titles.contains(&"Compilaciones de Rust"), "{:?}", titles);
        // A plain folder called "target" without Cargo.toml is left alone.
        assert_eq!(titles.iter().filter(|t| **t == "Compilaciones de Rust").count(), 1);
    }
}
