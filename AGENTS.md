# Notas para agentes de código

Tesela: app de macOS en Rust (eframe/egui 0.33) que dibuja el espacio en disco como un mapa de bloques. Un solo crate, binario `tesela`.

## Comandos

- Compilar: `cargo build --release`
- App y DMG: `scripts/empaquetar.sh` (→ `dist/`); `UNIVERSAL=1` para Apple Silicon + Intel. Una etiqueta `vX.Y.Z` igual a `version` de `Cargo.toml` publica la release (`.github/workflows/release.yml`).
- Antes de terminar: `cargo fmt`, `cargo clippy --all-targets -- -D warnings`, `cargo test`
- Ver la interfaz sin abrir ventana: `./target/release/tesela --screenshot salida.png --panel <grandes|olvidados|limpieza|duplicados|cambios|carrito|comparar>`; `MAPA_BUSCAR="…"` abre el buscador con ese texto. Sin ruta usa la carpeta de ejemplo (`Tree::demo()`); con una ruta al final escanea esa carpeta real.

## Mapa del código

- `tree.rs` escaneo y árbol; `view.rs`/`colors.rs` dibujo; `app.rs` la ventana entera; `theme.rs` colores, tamaños e iconos.
- Funciones con su módulo: `snapshot.rs`, `junk.rs`, `dupes.rs`, `forgotten.rs`, `query.rs`, `watch.rs`, `thumbs.rs`.
- `docs/MECHANICS.md` describe el algoritmo del mapa; `docs/DESIGN.md` las decisiones visuales.

## Reglas

- Nunca borrar de forma definitiva: todo va a la Papelera (`util::trash_items`) y se puede devolver.
- Nada de red ni telemetría.
- Textos de la interfaz en español; código y comentarios en inglés.
- Usa los tokens de `theme.rs` en vez de colores o tamaños sueltos.
- Los ids de `Tree` son estables: las entradas se marcan `removed`, no se borran del vector.
