# Mecánicas leídas del programa original

Cómo se leyó: el ejecutable abierto con core_target_open; textos buscados con
native_strings_find; funciones leídas con native_function_pseudocode y, donde
el pseudocódigo quedaba confuso, con su ensamblador (native_function_disassemble).
Ghidra no pudo arrancar en este Mac (le falta su parte nativa: hay que
compilarla con `./gradlew buildNatives`), así que todo el pseudocódigo viene
del descompilador propio de Craft Anything, menos exacto.

Fuente: el ejecutable del original (versión 3.6.4), leído con el descompilador,
sus ficheros de paletas (`Palettes/*.clr`), sus valores por defecto
(`Info.plist` → GPApplicationDefaults) y su ayuda. Ningún código copiado: todo
reescrito desde estas notas.

## Escaneo
- Tamaño por defecto: **físico** (bloques en disco), alternativa lógico.
  (`fileSizeMeasure = physical`, Info.plist)
- Unidades por defecto: **base 2** (`fileSizeUnitSystem = base-2`).
- Los archivos con enlaces permanentes se cuentan una sola vez (avisos en
  Localizable.strings sobre "hard-linked").
- Cada carpeta guarda por separado sus archivos y sus subcarpetas
  (`-[DirectoryItem setFileItems:directoryItems:]` 0x100013894) y su contenido
  es el par (archivos, subcarpetas) (`-[DirectoryItem childItems]` 0x100013d20).

## Equilibrado (TreeBalancer, 0x100005808)
- Los elementos de cada grupo se ordenan por tamaño y se combinan de dos en
  dos tomando siempre los dos más pequeños (dos colas: hojas ordenadas y pares
  ya creados), hasta quedar un solo árbol binario.
- Confirmado en el ensamblador (0x10000590c–0x1000059dc): la lista se ordena
  de menor a mayor; en cada paso se compara el siguiente elemento suelto con
  el siguiente par ya hecho y, si el par es **mayor o igual**, se toma el
  suelto. El **primero** que se toma (el más pequeño) pasa a ser `first`
  del nuevo par (`replaceFirst:second:` con x27 = primera elección).
- Archivos y subcarpetas se equilibran por separado
  (`-[DirectoryItem balanceTree:]` 0x100013af4).

## Disposición (TreeLayoutBuilder layoutItemTree, 0x100005b10)
- Si el rectángulo redondeado (floor(v+0.5)) tiene ancho o alto ≤ 0, no se
  sigue bajando.
- En un par: proporción = tamaño(primero)/tamaño(par); si el par mide 0 → 0,5.
- Se corta el lado más largo: si ancho > alto, el primero va a la **derecha**
  (NSMaxXEdge); si no, **abajo** (NSMinYEdge, vista no invertida).
  Resultado: lo más grande queda arriba a la izquierda.

## Sombreado (GradientRectangleDrawer)
- Gradiente por defecto: **0,5** (`defaultColorGradient`), válido 0..1
  (`setColorGradient:` 0x100016f78).
- Tabla de 256 tonos por color (`initGradientColors` 0x10001751c), en HSB:
  - tonos 0..127: brillo × (1 − gradiente·k/128), k = 128…1;
  - tonos 128..255: ajuste = gradiente·k/128·((1−brillo)+saturación), k=0…127;
    si ajuste < 1−brillo → brillo+ajuste; si no → brillo 1 y
    saturación (1−brillo)+saturación−ajuste.
- Relleno (`drawGradientFilledRect:colorIndex:` 0x1000172f0): el triángulo de
  abajo-izquierda usa el tono según la fila (más claro arriba), el de
  arriba-derecha según la columna (más claro a la izquierda): luz desde la
  esquina superior izquierda, con un pliegue en diagonal.

## Colores (FileItemMapping)
- Índice = hash mod nº de colores (`colorIndexForHash:numColors:` 0x10001e654).
- Por defecto: color por **carpeta**, paleta **CoffeeBeans**
  (`defaultColorMapping`, `defaultColorPalette`).
- Nivel: índice = min(nivel, n−1) (0x100017f58).
- Tamaño: hash = veces que se divide a la mitad el tamaño mayor hasta bajar
  del tamaño del archivo, sin bajar de 0x802 bytes (0x10002dd4c); índice =
  max(n−1−hash, 0) (0x10002dda8): los grandes usan el último color.
- Fechas (creación/cambio/acceso): rango = ahora − fecha mínima (no antes del
  01/01/2001, `minimumTimeBoundForColorMapping`); hash = nº de veces que el
  rango se divide a la mitad mientras rango > 60 s y edad < rango
  (0x100034c8c); índice = min(hash, n−1) (0x100034d10): lo reciente, caliente.
- Tipo de archivo: orden película, audio, imagen, aplicación, paquete,
  archivo comprimido, ejecutable, datos, desconocido (`uniformTypesRanking`).
- Hash de texto: **estimado** (el original usa el hash del sistema).
- 15 paletas con sus colores exactos, leídas de `Palettes/*.clr`.

## Navegación (DirectoryView / ItemPathModelView / ItemPathDrawer)
- Pasar el ratón selecciona; un clic fija/suelta la selección (ayuda).
- Rueda (`scrollWheel:` 0x10000395c): se acumula. Si el total es ≤ 0 (rueda
  hacia abajo) y se puede subir el foco (`canMoveSelectionFocusUp`), al pasar
  de −6,5 se llama a `moveSelectionFocusUp:` (selector en 0x100074938); si el
  total es > 0 y se puede bajar, al pasar de 6,5 baja el foco. Si el
  movimiento no es posible, el total vuelve a 0. Equivalencia de 1 unidad de
  rueda a 10 puntos de egui: **estimado**.
- Foco de visualización: mínimo 1, máximo 8, "ilimitado" = 0xffff
  (constantes en 0x10005aab0/4/8).
  - Subir (`moveDisplayFocusUp:` 0x100003420): nuevo = min(maxDrawDepth,
    actual) − 1; solo si actual > 1 (`canMoveDisplayFocusUp` 0x10000339c).
  - Bajar (`moveDisplayFocusDown:` 0x100003480): actual + 1; si pasa de 8 o
    llega a maxDrawDepth, vuelve a ilimitado.
  - maxDrawDepth = profundidad máxima de carpetas, con tope 8
    (`maxDrawDepth` 0x100004fec → `maxDepth:packagesAsFiles:` 0x10001405c).
- Flechas con la selección fijada: se busca el elemento a 5 px del borde
  (`keyboardNavigationDelta = 5`, `moveSelectedItem:` 0x100018abc).
- Ruta seleccionada (`drawVisiblePath:…` 0x100005060): rectángulo
  (`bezierPathWithRect:`) de grosor 2, o 3 cuando se resalta el final; color
  `[selectedControlColor highlightWithLevel: n]` con n = 0,8 + 0,2·sin(t·π)
  (constantes 0x10005a9e8 = π, 0x10005aa28 = 0,2, 0x10005aa30 = 0,8): el
  color de selección del sistema mezclado hacia el blanco entre 60 % y 100 %.
  Valor del color de selección del sistema en modo claro (#B3D7FF):
  **estimado** (depende del Mac).
- Zum: entra en la siguiente carpeta hacia lo seleccionado / sale un nivel.
- Foco de visualización por defecto: ilimitado (`defaultDisplayFocus`).
- Mostrar por defecto: paquetes y archivos (`defaultDrawItems`).
- Borrar: desactivado por defecto (`fileDeletionTargets = delete nothing`),
  con confirmación (`confirmFileDeletion`, `confirmFolderDeletion`).
- Ventana por defecto 1168 × 688 (`defaultViewWindowWidth/Height`).

## Unidad completa (TreeDrawer)
- Espacio libre, usado misceláneo y liberado se pintan **lisos, sin
  sombreado** (`drawFreeSpaceAtRect:` 0x100022404, `drawUsedSpaceAtRect:`
  0x1000223e0 → `drawBasicFilledRect:intColor:`).
- Colores fijados en `initWithScanTree:treeDrawerSettings:` 0x1000220c8:
  libre = `blackColor` (#000000), usado = `darkGrayColor` (#555555),
  liberado = `grayColor` (#7F7F7F); cada canal × 255 truncado
  (`intValueForColor:` 0x100017174, constante 255,0 en 0x10005aa80).

## Estimado / no comprobado
- Orden exacto de los bloques libre / usado / liberado dentro de la unidad.
- Aspecto exacto de la ventana original (no se pudo capturar: falta permiso de
  grabación de pantalla).
