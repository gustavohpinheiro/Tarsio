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
| macOS | en una ventana propia | pensado solo para compilar en el workflow; nunca ejecutado, vídeo dudoso |

Por qué no hay plano de vídeo fuera de Windows: WebKitGTK dibuja en la propia ventana, así que una ventana X11 hija
taparía la página (y Wayland no la tiene); en macOS libmpv no dibuja con fiabilidad en una vista ajena. Ambos
necesitan la [render API](https://github.com/mpv-player/mpv/blob/master/include/mpv/render.h) de mpv con una
superficie OpenGL bajo el WebView, que todavía no está escrita.

Todavía no hay: grabación (oculta), Chromecast, búsqueda por voz.

## Compilar

Requisitos: Rust estable, Node 22+, `wasm-pack`. En Windows, además, el runtime WebView2 (incluido en Windows 11). En
Linux, `libwebkit2gtk-4.1-dev librsvg2-dev libdbus-1-dev libxdo-dev patchelf` para compilar y `libmpv2` (o `libmpv1`)
para ejecutar.

```bash
cd apps/tizen_web && npm ci && npm run wasm && npm run build    # la interfaz (defina VITE_RELAY_URL de su servidor)
cd ../desktop && npm ci
npm run libmpv                  # Windows: descarga el libmpv fijado en vendor/ (SHA-256 comprobado)
cargo test
npm run build                   # instalador NSIS, .deb y AppImage, o .dmg
node scripts/package-zip.mjs    # Windows: .zip portátil
```

El workflow `Desktop packages` (manual, `.github/workflows/desktop.yml`) genera todos como artefactos y no publica
nada.

## Uso

Abra una lista desde el menú (`Ctrl+O`), arrastrando un archivo `.m3u`/`.m3u8` a la ventana o desde la pantalla de
fuentes de la app.

| Tecla | Acción |
| --- | --- |
| flechas, Enter, Backspace | mover, elegir, volver (la interfaz es la de la TV; el ratón también funciona) |
| Espacio | reproducir / pausar |
| F, F11, doble clic | pantalla completa |
| Esc | salir de pantalla completa; fuera de ella, volver |
| M, `+`, `-` | silencio y volumen, durante la reproducción |
| `[`, `]` | velocidad, en películas y series |

Los datos están en `%APPDATA%\io.github.gustavohpinheiro.tarsio`,
`~/.local/share/io.github.gustavohpinheiro.tarsio` o `~/Library/Application Support/io.github.gustavohpinheiro.tarsio`;
`TARSIO_DATA_DIR` cambia la carpeta. Las contraseñas van al Credential Manager, Secret Service o Keychain; sin almacén
la app avisa y no las guarda.

## Paquetes sin firma

Los paquetes no están firmados con un certificado de pago.

- **Windows:** SmartScreen muestra "Windows protegió su PC". Elija *Más información* > *Ejecutar de todas formas*.
- **macOS:** Gatekeeper no deja abrir la app. Muévala a Aplicaciones, intente abrirla y después use *Ajustes del
  Sistema* > *Privacidad y seguridad* > *Abrir igualmente*.

## Seguridad

La página no recibe ningún permiso de IPC de Tauri. Todo se sirve en el origen de la propia app (`tarsio`), se rechaza
navegar fuera y abrir ventanas, y la política de contenido solo admite scripts de la app. El reproductor abre
únicamente direcciones de red (nunca archivos locales citados en una lista), sin archivos de configuración, scripts ni
`ytdl` de mpv.

## Servidor (emparejamiento y cuenta)

El retransmisor todavía no acepta el origen de la app de escritorio. Para aceptarlo, añada `'http://tarsio.localhost'`
y `'tarsio://localhost'` a `TV_ORIGINS` en `apps/relay/src/index.js` y en `apps/relay/src/backup.js`.

## libmpv

Los paquetes de Windows incluyen `libmpv-2.dll` de las compilaciones de shinchiro indicadas en
<https://mpv.io/installation/> (versión y SHA-256 en [`scripts/fetch-libmpv.mjs`](scripts/fetch-libmpv.mjs)); es
software GPL, como Tarsio. Vea [`THIRD_PARTY_NOTICES.md`](../../THIRD_PARTY_NOTICES.md).
