<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/branding/logotipo-oscuro.svg">
    <img alt="Tesela" src="assets/branding/logotipo-claro.svg" width="360">
  </picture>
</p>

<p align="center">
  <b>Qué ocupa tu disco, de un vistazo.</b><br>
  Cada bloque es un archivo y su tamaño en pantalla es su tamaño en disco.<br>
  Una app nativa para macOS, escrita en Rust, sin conexión y sin cuentas.
</p>

<p align="center">
  <img alt="100% Rust" src="https://img.shields.io/badge/100%25-Rust-b7410e?style=flat-square&logo=rust">
  <img alt="macOS" src="https://img.shields.io/badge/macOS-nativo-262523?style=flat-square&logo=apple">
  <img alt="Licencia: GPL-2.0-or-later" src="https://img.shields.io/badge/licencia-GPL--2.0--or--later-3a3a3a?style=flat-square">
  <img alt="Estado: alfa" src="https://img.shields.io/badge/estado-alfa-E8A83E?style=flat-square">
  <a href="https://github.com/mathireimer/tesela/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/mathireimer/tesela/actions/workflows/ci.yml/badge.svg"></a>
</p>

<p align="center">
  <a href="#qué-hace">Qué hace</a> ·
  <a href="#buscar">Buscar</a> ·
  <a href="#atajos">Atajos</a> ·
  <a href="#descargar">Descargar</a> ·
  <a href="#compilar">Compilar</a> ·
  <a href="#cómo-está-hecha">Cómo está hecha</a> ·
  <a href="ROADMAP.md">Hoja de ruta</a> ·
  <a href="#créditos">Créditos</a>
</p>

<br>

<p align="center">
  <img src="docs/images/mapa.webp" width="100%" alt="El mapa de bloques de la carpeta Aplicaciones de un Mac, con la lista de sus 50 archivos más grandes">
  <br>
  <sub>Un escaneo real de <code>/Applications</code> (68,5 GB): los 50 archivos más grandes ocupan 16,9 GB.</sub>
</p>

## Qué hace

<table>
  <tr>
    <td width="50%" valign="top">
      <h3>Ver</h3>
      <ul>
        <li><b>Mapa de bloques</b> de cualquier carpeta o disco, con zum, foco y once formas de colorear.</li>
        <li><b>Mapa en vivo</b> mientras escanea, y escaneo en paralelo.</li>
        <li><b>Se mantiene al día</b>: si cambia algo en el disco, el mapa lo refleja sin volver a escanear.</li>
        <li><b>Miniaturas</b> de fotos, vídeos y PDF en los bloques grandes, y <b>Vista rápida</b> con la barra espaciadora.</li>
      </ul>
    </td>
    <td width="50%" valign="top">
      <h3>Liberar espacio</h3>
      <ul>
        <li><b>Limpieza con nombre propio</b>: reconoce cachés, compilaciones (<code>node_modules</code>, <code>target/</code>, DerivedData…) e instaladores, y te dice si se rehacen solos.</li>
        <li><b>Duplicados reales</b>, comparando el contenido, no el nombre.</li>
        <li><b>Archivos olvidados</b>: lo grande que nadie abre desde hace meses.</li>
        <li><b>Carrito</b>: junta lo que quieras quitar y mándalo a la Papelera de una vez. <kbd>⌘Z</kbd> lo devuelve.</li>
      </ul>
    </td>
  </tr>
  <tr>
    <td valign="top">
      <h3>Historial</h3>
      <ul>
        <li><b>Cambios en el tiempo</b>: cada escaneo se guarda y el siguiente te dice qué creció, qué es nuevo y qué desapareció.</li>
        <li><b>Comparar dos carpetas</b> lado a lado, por ejemplo tu carpeta y su copia de seguridad.</li>
      </ul>
    </td>
    <td valign="top">
      <h3>Sin sorpresas</h3>
      <ul>
        <li>Nada se borra para siempre: todo va a la <b>Papelera</b>, con confirmación.</li>
        <li>Nada sale de tu Mac: sin red, sin cuentas, sin telemetría.</li>
      </ul>
    </td>
  </tr>
</table>

<p align="center">
  <img src="docs/images/duplicados.webp" width="49%" alt="Duplicados en Aplicaciones: 9,31 GB repetidos en 434 grupos">
  <img src="docs/images/olvidados.webp" width="49%" alt="Olvidados en Aplicaciones: 5,80 GB en 19 archivos sin usar desde hace más de un año">
  <br>
  <sub>En las mismas apps: 9,31 GB de archivos repetidos entre apps y 5,80 GB que nadie usa desde hace más de un año.</sub>
</p>

## Buscar

<kbd>⌘F</kbd> abre el buscador. Escribe parte del nombre y añade filtros: los resultados brillan en el mapa y los 8 más grandes aparecen en la lista.

<p align="center">
  <img src="docs/images/buscar.webp" width="80%" alt="El buscador con la consulta ext:dylib tam:>100M y las 6 bibliotecas encontradas">
</p>

| Filtro | Ejemplo | Significa |
| --- | --- | --- |
| palabras | `viaje 2024` | el nombre contiene todas |
| `ext:` | `ext:mov,mp4` | con esa extensión |
| `tipo:` | `tipo:video` | vídeo, audio, imagen, comprimido, app o documento |
| `tam:` | `tam:>1G`, `tam:10M..2G` | tamaño (k, M, G, T) |
| `antes:` | `antes:6m` | sin cambios desde hace más de ese tiempo (d, s, m, a) |
| `despues:` | `despues:2s` | cambiado en ese tiempo |

## Atajos

| Tecla | Acción |
| --- | --- |
| <kbd>⌘F</kbd> | buscar |
| <kbd>Espacio</kbd> | Vista rápida del bloque (otra vez para cerrar) |
| clic | fijar el bloque; las flechas lo mueven |
| <kbd>⌘+</kbd> / <kbd>⌘−</kbd> | entrar en la carpeta / salir |
| <kbd>⌘[</kbd> / <kbd>⌘]</kbd> | subir o bajar el foco |
| <kbd>⌘</kbd> + clic | añadir o quitar del carrito |
| <kbd>⌘Z</kbd> | devolver lo último que fue a la Papelera |

## Descargar

1. Descarga el último **`Tesela-x.y.z.dmg`** de [Releases](https://github.com/mathireimer/tesela/releases/latest).
2. Ábrelo y arrastra **Tesela** a **Aplicaciones**.
3. La primera vez macOS la bloquea, porque aún no está firmada por Apple. Ve a **Ajustes del Sistema → Privacidad y seguridad** y pulsa **Abrir igualmente**. En macOS 14 o anterior basta con clic derecho → **Abrir**.

Funciona en Macs con Apple Silicon e Intel, con macOS 11 o posterior.

## Compilar

Necesitas [Rust](https://rustup.rs) 1.88 o posterior.

```sh
git clone https://github.com/mathireimer/tesela
cd tesela
cargo run --release                   # abre la ventana de bienvenida
cargo run --release -- ~/Downloads    # escanea una carpeta al abrir
cargo test                            # pruebas
scripts/empaquetar.sh                 # crea dist/Tesela.app y el .dmg
```

Para publicar una versión: sube `version` en `Cargo.toml`, crea la etiqueta (`git tag v0.2.0 && git push --tags`) y GitHub Actions adjunta el DMG universal a la release.

Por ahora solo funciona en macOS: la vigilancia del disco usa FSEvents, y la Papelera, Quick Look y las miniaturas usan herramientas del sistema.

## Cómo está hecha

Un solo binario en Rust con [egui](https://github.com/emilk/egui). La lógica no depende de la interfaz:

| Módulo | Qué hace |
| --- | --- |
| [`tree.rs`](src/tree.rs) | escaneo en paralelo y árbol equilibrado de la carpeta |
| [`view.rs`](src/view.rs), [`colors.rs`](src/colors.rs) | disposición, sombreado y colores del mapa |
| [`snapshot.rs`](src/snapshot.rs) | escaneos guardados y diferencias entre dos |
| [`junk.rs`](src/junk.rs), [`dupes.rs`](src/dupes.rs), [`forgotten.rs`](src/forgotten.rs) | limpieza, duplicados y olvidados |
| [`query.rs`](src/query.rs) | el lenguaje del buscador |
| [`watch.rs`](src/watch.rs), [`thumbs.rs`](src/thumbs.rs) | vigilancia del disco y miniaturas |
| [`app.rs`](src/app.rs), [`theme.rs`](src/theme.rs) | la ventana y su estilo |

Más detalle en [`docs/MECHANICS.md`](docs/MECHANICS.md) (cómo se dibuja el mapa) y [`docs/DESIGN.md`](docs/DESIGN.md) (decisiones de diseño). Para colaborar, mira [`CONTRIBUTING.md`](CONTRIBUTING.md).

## Créditos

Tesela es una app independiente **inspirada en [GrandPerspective](https://grandperspectiv.sourceforge.net/)**, de Erwin Bonsma, también software libre bajo la GPL. El código es propio, pero el diseño del mapa (equilibrado, disposición, sombreado y paletas de colores) sigue el comportamiento de GrandPerspective, tal como se describe en [`docs/MECHANICS.md`](docs/MECHANICS.md). No tiene relación con GrandPerspective ni con su autor, y no cuenta con su respaldo.

El logo se hizo con [VectorCraft](https://getartcraft.com/apps/vectorcraft); el script que lo genera está en [`assets/branding/generar-logo.py`](assets/branding/generar-logo.py).

## Licencia

[GNU General Public License, versión 2](LICENSE) o, a tu elección, cualquier versión posterior (`GPL-2.0-or-later`).
