# Colaborar con Tesela

Gracias por querer ayudar. Tesela es pequeña a propósito: un solo binario, pocas dependencias y una interfaz en español.

## Preparar el entorno

```sh
cargo run --release          # la app, con la ventana de bienvenida
cargo test                   # pruebas (una, la de la Papelera, se lanza a mano con --ignored)
```

Antes de abrir un pull request:

```sh
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
```

## Capturas sin abrir la app

La app puede dibujarse sola con una carpeta de ejemplo y guardar una imagen. Sirve para revisar cambios de interfaz y para el README:

```sh
./target/release/tesela --screenshot salida.png --panel grandes
MAPA_BUSCAR="ext:mov tam:>100M" ./target/release/tesela --screenshot buscar.png
```

Paneles: `grandes`, `olvidados`, `limpieza`, `duplicados`, `cambios`, `carrito`, `comparar`.

Con una ruta al final, escanea esa carpeta real en vez de la de ejemplo (sin guardar el escaneo en el historial). Así se hicieron las capturas del README:

```sh
./target/release/tesela --screenshot mapa.png --panel grandes /Applications
```

## Normas de la casa

- **Nada se borra para siempre.** Todo lo que quita la app va a la Papelera y se puede devolver.
- **Nada sale del Mac.** Sin red, sin telemetría.
- **Textos en español**, cortos y concretos. El código y sus comentarios, en inglés.
- **Una función, una prueba.** La lógica nueva (reglas de limpieza, filtros del buscador…) va con su test.
- El estilo visual está en [`src/theme.rs`](src/theme.rs) y se explica en [`docs/DESIGN.md`](docs/DESIGN.md): usa sus colores y tamaños en vez de valores sueltos.

## Licencia

Al contribuir aceptas que tu código se publique bajo la misma licencia que el proyecto, [GPL-2.0-or-later](LICENSE).
