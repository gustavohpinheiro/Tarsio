# Tarsio para Windows, Linux y macOS

[Português](README.pt.md) | [English](README.md) | Español

Una capa ligera en [Tauri 2](https://tauri.app), con el mismo modelo que la app de Android: la interfaz web de
[`apps/tizen_web`](../tizen_web), el núcleo Rust nativo detrás del puente `TarsioCore` (dependencia por ruta de
`iptv_ffi`, sin UniFFI) y [libmpv](https://mpv.io) detrás del puente `TarsioNative`. Aquí no se escribe ninguna
pantalla ni regla de negocio.

## Estado

| Sistema | Vídeo | Estado |
| --- | --- | --- |
| Windows 10/11 x64 | detrás de la interfaz transparente | compilado y probado a mano |
| Linux | en una ventana propia (teclas de mpv) | pensado solo para compilar en el workflow; nunca ejecutado |
| macOS 15+, solo Apple Silicon | en una ventana propia | pensado solo para compilar en el workflow; nunca ejecutado, vídeo dudoso |

Por qué no hay plano de vídeo fuera de Windows: WebKitGTK dibuja en la propia ventana, así que una ventana X11 hija
taparía la página (y Wayland no la tiene); en macOS libmpv no dibuja con fiabilidad en una vista ajena. Ambos
necesitan la [render API](https://github.com/mpv-player/mpv/blob/master/include/mpv/render.h) de mpv con una
superficie OpenGL bajo el WebView, que todavía no está escrita.

Los Mac Intel quedan fuera: no hay un libmpv fijado para ellos (Homebrew no publica paquetes Intel del mpv actual).
Fuera de Windows (libmpv sin libcurl), buscar en una película puede dejar una conexión extra un instante, mientras que
reproducir HLS en directo en un servidor que ignora `Connection: close` mantiene esa conexión extra durante toda la
reproducción (HTTP de FFmpeg); los cambios normales de canal reutilizan la ventana de mpv sin recrearla. En Windows
(libcurl), películas, series y HLS en directo del mismo origen reutilizan una única conexión persistente, y la instancia
de mpv se retira tras error, fin normal, parada o cambio de canal para cerrar el grupo inactivo de libcurl. Los flujos
TS en directo y URLs ilegibles u opacas mantienen el HTTP sin búsqueda de FFmpeg (`curl-enabled=no`) para no buscar
nunca. Antes de abrir HLS en directo, el núcleo lee la lista secuencialmente — y, cuando una maestra elige una
variante, lee también la variante elegida — cerrando cada conexión y siguiendo redirecciones; entrega a mpv la dirección
final (conservando la original como respaldo único ante cualquier fallo antes del primer cuadro, abierta directamente sin
volver a leerla) y activa libcurl solo si segmentos, claves y mapa de inicialización comparten esquema, host y puerto con
esa dirección final. Las variantes y listas con distinto origen o ilegibles — así como las maestras abiertas sin
variante elegida (subtítulos, cámaras, variables o audio solo en pista aparte) — siguen en HTTP de FFmpeg para que servidores normales
cierren cada lista antes de los segmentos. Para películas y series solo se predescarga la maestra (sin sondear
variantes aparte). Límites conocidos: películas y series no se predescargan como medio directo (para no contar dos
accesos en el panel), por lo que una película redirigida a otro host/puerto mantiene ambas conexiones; del mismo modo,
un segmento HLS que redirija por sí solo a otro host/puerto abre una segunda conexión con libcurl activo. HLS y DASH se
descargan un segmento cada vez. La lista maestra HLS elige la calidad de mayor ancho de banda que cabe en la pantalla,
con códec admitido y el audio dentro. En caso de duda (pistas de subtítulos o de cámara, variables) la app abre la
propia maestra: en servidores normales que respetan `Connection: close`, las listas y subtítulos secuenciales se cierran
antes del siguiente pedido (una conexión); en servidores que ignoran `Connection: close`, en servidores lentos que
siguen enviando video cuando se piden los subtítulos o cuando el audio solo existe en una pista aparte hacen falta
dos, como en cualquier reproductor.

Todavía no hay: grabación (oculta), Chromecast, búsqueda por voz.

## Compilar

Requisitos: Rust estable, Node 22+, `wasm-pack`. En Windows, además, el runtime WebView2 (incluido en Windows 11). En
Linux, `libwebkit2gtk-4.1-dev librsvg2-dev libdbus-1-dev libxdo-dev patchelf` para compilar y `libmpv2` (o `libmpv1`)
para ejecutar.

```bash
cd apps/tizen_web && npm ci && npm run wasm && npm run build    # la interfaz (defina VITE_RELAY_URL de su servidor)
cd ../desktop && npm ci
npm run libmpv                  # Windows: descarga el libmpv fijado en vendor/ (SHA-256 comprobado)
cargo test                      # en Windows, incluye pruebas con el libmpv real
npm test                        # el script inyectado, los archivos de bloqueo, el workflow
# macOS: python3 scripts/macos_libmpv.py fetch "$PWD/vendor/macos" y añada --config vendor/tauri.frameworks.json
npm run build                   # instalador NSIS, .deb y AppImage, o .dmg
node scripts/package-zip.mjs    # Windows: .zip portátil
```

El workflow `Desktop packages` (manual, `.github/workflows/desktop.yml`) genera todos como artefactos y no publica
nada.

## Uso

Abra una lista con `Ctrl+O`, arrastrando un archivo `.m3u`/`.m3u8` a la ventana, desde la pantalla de fuentes de la
app o desde la pantalla de primer uso. La ventana dibuja su propia barra de título (sin menú; macOS mantiene el menú
mínimo del sistema).

| Tecla | Acción |
| --- | --- |
| flechas, Enter, Backspace | mover, elegir, volver (Alt+Izquierda y el botón atrás del ratón también vuelven) |
| Espacio | reproducir / pausar |
| F, F11, doble clic | pantalla completa |
| Esc | salir de pantalla completa; fuera de ella, volver |
| Tab, Shift+Tab | pasar entre los controles |
| Ctrl+Q | salir |
| M, `+`, `-` | silencio y volumen, durante la reproducción |
| `[`, `]` | velocidad, en películas y series |

Las letras quedan para la página donde esta espera texto (búsqueda, catálogo, diálogos y campos de texto).

Los datos están en `%APPDATA%\io.github.gustavohpinheiro.tarsio`,
`~/.local/share/io.github.gustavohpinheiro.tarsio` o `~/Library/Application Support/io.github.gustavohpinheiro.tarsio`;
`TARSIO_DATA_DIR` cambia la carpeta. Las contraseñas van al Credential Manager, Secret Service o Keychain; sin almacén
la app avisa y no las guarda.

## Paquetes sin firma

Los paquetes no están firmados con un certificado de pago.

- **Windows:** SmartScreen muestra "Windows protegió su PC". Elija *Más información* > *Ejecutar de todas formas*.
- **macOS:** Gatekeeper no deja abrir la app. Muévala a Aplicaciones, intente abrirla y después use *Ajustes del
  Sistema* > *Privacidad y seguridad* > *Abrir igualmente*.

## Desinstalar (Windows)

El desinstalador conserva sus datos, salvo que marque la casilla que los borra. En ambos casos las contraseñas ya
guardadas siguen en el Credential Manager (entradas de `io.github.gustavohpinheiro.tarsio`): bórrelas allí si ya no las
quiere. La versión `.zip` usa la misma carpeta de datos que la instalada, así que borrar los datos también elimina sus
fuentes y ajustes. Una carpeta indicada con `TARSIO_DATA_DIR` no se toca nunca.

## Seguridad

La página no recibe ningún permiso de IPC de Tauri. Todo se sirve en el origen de la propia app (`tarsio`), se rechaza
navegar fuera y abrir ventanas, y la política de contenido solo admite scripts de la app. El reproductor abre
únicamente direcciones de red, sin archivos de configuración, scripts ni `ytdl` de mpv. FFmpeg recibe una lista de
protocolos sin `file`, para que una lista HLS, DASH o M3U remota no lea archivos locales ni llegue a un recurso de red.
El único archivo local que se lee es la lista que usted elige, y la lee el núcleo, no el reproductor.

## Servidor (emparejamiento y cuenta)

Compile con `VITE_RELAY_URL` apuntando a su servidor (`https`). El servidor acepta el origen de la app de escritorio en
el papel de TV.

## libmpv

El **`.dmg` todavía no puede publicarse**: hay que adjuntar también el código de las bibliotecas de Homebrew que van
dentro, y ningún script lo reúne. En el paquete de fuentes de Windows la mayoría de los commits son una mejor
estimación, `amf-headers` y `angle-headers` llevan solo las cabeceras, y `subrandr` va con sus crates de Rust.

Antes de publicar los paquetes de Windows, adjunte el código fuente: `python scripts/libmpv_sources.py bundle <carpeta>`
(el workflow también lo genera). Si la descarga desaparece, apunte `TARSIO_LIBMPV_ARCHIVE` a la copia archivada del
`.7z` de esa carpeta. Los textos de licencia se instalan junto al programa y se citan en *Ajustes* > *Acerca de*.

Los paquetes de Windows incluyen `libmpv-2.dll` de las compilaciones de shinchiro indicadas en
<https://mpv.io/installation/> (versión y SHA-256 en [`scripts/fetch-libmpv.mjs`](scripts/fetch-libmpv.mjs)); es
software GPL, como Tarsio. Vea [`THIRD_PARTY_NOTICES.md`](../../THIRD_PARTY_NOTICES.md).
