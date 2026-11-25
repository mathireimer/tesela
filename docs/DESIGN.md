# Diseño de Tesela

Revisión hecha con la guía *unslop-anything* (comando `treat`), adaptada a una
app de escritorio en Rust/egui.

## Diagnóstico (antes)

Caso **ligero**: el mapa ya funcionaba (contenido primero, color con
significado). Los fallos estaban alrededor:

- Emoji en vez de iconos en la barra (📂 👁 🔍 🗑 ⟳ ☰ ℹ), de tamaños y estilos
  distintos.
- Pantallas de bienvenida y de escaneo como tarjeta blanca centrada con borde
  gris: el aspecto "por defecto" de cualquier app generada.
- Un azul decorativo sin significado (botón, barra de progreso, barras de la
  lista).
- Textos grises de bajo contraste, botones desactivados sin decir por qué.
- Etiquetas del mapa que solo decían "archivo …" (ruido).

## Dirección

- **Producto.** Muestra qué ocupa espacio en tu Mac como un mapa de bloques,
  para decidir qué borrar.
- **Uso.** En el escritorio, de vez en cuando, cuando el disco se llena;
  sesiones cortas con ratón y teclado.
- **Carácter.** Exacto, directo, de taller.
- **Punto brillante.** El mapa y los tamaños. Todo lo demás es un marco
  grafito tranquilo para que los colores de los bloques se lean tal cual.
- **Firma.** El color de cada bloque viaja con él: la muestra en la barra de
  estado y la barra de cada fila de "Más grandes" usan el color que ese archivo
  tiene en el mapa.

## Sistema (`src/theme.rs`)

- Roles de color: fondo `#232220`, superficie `#2D2B28`, elevado `#3A3733`,
  texto `#ECE9E3` (13,6:1), texto secundario `#B0ABA2` (7,0:1), desactivado
  `#7C776F`, acento ámbar `#E8A83E` = "actúa aquí" (botón principal, progreso,
  selección, botón del panel abierto). Aviso: fondo `#4A3B1E`.
- Tipos: 11 / 13 / 16 / 22, dos pesos.
- Espaciado: 4 / 8 / 12 / 16 / 24.
- Iconos dibujados: un solo trazo de 1,6 pt, un tamaño, color del texto.

## Cambios

1. Barra: iconos de línea propios en lugar de emoji; mismo orden y mismos
   nombres (no se movió ningún control). Los desactivados explican por qué al
   pasar el ratón ("Haz clic en un bloque…", "Borrar está apagado…").
2. Bienvenida: sin tarjeta; texto a la izquierda; atajos a carpeta personal,
   Descargas, Documentos y todo el disco; un único botón principal.
3. Escaneo: porcentaje, tamaño y recuento en cifras grandes; barra ámbar fina;
   el aviso de carpeta colgada con causa y siguiente paso.
4. Barra de estado: estado vacío que enseña qué hacer; muestra de color del
   bloque; tamaño en negrita; "Fijado" en ámbar.
5. Etiquetas del mapa: solo en bloques donde cabe casi todo el nombre (hasta
   dos líneas), máximo 20.
6. Lista "Más grandes": fila seleccionada con borde ámbar; barras con el
   color del archivo en el mapa.

## Autocomprobación

1. **Tapar el logo:** el marco grafito con un mapa a color y una lista de
   archivos por tamaño solo encaja con esta app.
2. **Vecino:** otra app de discos daría la tarjeta blanca con azul; aquí la
   decisión distinta es el marco oscuro neutro + color del bloque como firma.
3. **Contenedores:** bajan (sin tarjetas en bienvenida ni escaneo).
4. **Colores:** el ámbar marca acción/selección; el resto del color está en
   el mapa y significa carpeta/tipo/tamaño/fecha.
5. **Puntos:** la única muestra de color es el color real del bloque y va
   siempre con su nombre y tamaño al lado.
6. **Tarea principal:** escanear sigue a un clic; los controles del mapa están
   donde estaban.
7. **Detector:** no se ejecutó; el detector de la guía lee proyectos web y
   móviles en JavaScript, no Rust.
8. **Mirada fresca:** no se pidió a un segundo revisor.
9. **Sin comprobar:** rendimiento con discos muy grandes, tamaño de texto
   grande del sistema, y modo claro (la app usa siempre el marco oscuro).
