# Tarsio

[Português](README.pt.md) | [English](README.md) | Español

**Reproductor IPTV libre, de código abierto y local-first para Samsung TV (Tizen), Android TV, teléfonos y tabletas.**

[![Licencia: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue.svg)](LICENSE)
![Núcleo](https://img.shields.io/badge/core-Rust-orange.svg)
![Plataformas](https://img.shields.io/badge/platforms-Tizen%20%7C%20Android%20TV%20%7C%20Android-lightgrey.svg)

Tarsio reproduce las listas M3U / Xtream y guías XMLTV **que ya tienes**. Por defecto todo permanece en tu dispositivo, rápido incluso en televisores antiguos de 1 GB, compartiendo la lógica en un único núcleo Rust (WebAssembly en web/Tizen/panel y UniFFI en Android).

> **Aviso legal — Reproductor neutro:**
> - Tarsio es solo un reproductor: **no** proporciona, aloja, vende, indexa ni recomienda canales, listas ni contenido.
> - **No** tiene vínculo con ningún proveedor de IPTV.
> - Utiliza únicamente fuentes y listas a las que tengas derecho legal de acceso.
> - **No** elude DRM ni mecanismos de protección contra copia.
> - La grabación opcional está **desactivada por defecto** y se usa **bajo tu propia cuenta y riesgo**; grabar emisiones puede estar prohibido por las leyes de tu país y por los términos de tu proveedor.
> - Se distribuye **SIN GARANTÍA**, según las secciones 15 y 16 de la [GNU GPL v3.0 o posterior](LICENSE).
> - Todas las marcas citadas (Samsung, Tizen, Android, Android TV, Google Cast/Chromecast, TMDB, IMDb) pertenecen a sus respectivos titulares, sin respaldo ni afiliación.

<p align="center">
  <img src="docs/images/home.webp" alt="Pantalla de inicio con seguir viendo y recomendaciones" width="860">
</p>

| Películas | Detalles de la película |
| --- | --- |
| ![Películas](docs/images/movies.webp) | ![Detalles de la película](docs/images/movie-detail.webp) |
| **Guía de TV en directo** | **Perfiles** |
| ![Guía de TV en directo](docs/images/guide.webp) | ![Perfiles](docs/images/profiles.webp) |
| **Series** | **Modo anónimo** |
| ![Series](docs/images/series-detail.webp) | ![Modo anónimo](docs/images/anonymous.webp) |
| **Grabaciones** | **Cuenta Tarsio (varias TV)** |
| ![Grabaciones](docs/images/recordings.webp) | ![Cuenta Tarsio (varias TV)](docs/images/account.webp) |

Las capturas están en inglés y usan la [lista de demostración libre](apps/tizen_web/demo/CREDITS.md); todos los pósteres y logos son arte original del proyecto. La aplicación también está disponible en español y portugués.

## Por qué el servidor no guarda contraseñas ni datos legibles

La sincronización opcional entre varias TVs (`Ajustes -> Cuenta Tarsio`) y el panel estático (`painel/`) cifran todo en el propio dispositivo:

- **Tu usuario y contraseña nunca salen del dispositivo.** La TV o el navegador normaliza la contraseña en **NFC**, deriva localmente un secreto maestro con **Argon2id** (`m = 32 MiB`, `t = 3`, `p = 1`) y obtiene tres valores con **HKDF-SHA256**: la dirección opaca de la cuenta, la clave envolvente (KEK) y el token de escritura.
- **Límite frente a ataques offline:** como la dirección y el token se derivan del usuario y la contraseña mediante Argon2id, quien obtenga una copia completa de la base D1 podría probar pares `(usuario, contraseña)` offline. Lo que protege en ese escenario es la **política obligatoria de contraseña fuerte** (12+ caracteres o 4+ palabras, rechazando patrones comunes, repetidos o previsibles) junto con el coste de Argon2id.
- **Datos cifrados y metadatos técnicos:** el servidor guarda solo blobs cifrados (`XChaCha20-Poly1305` con DEK aleatoria), por lo que ni el mantenedor puede leer listas o perfiles. Aun así, D1 conserva **metadatos técnicos sin cifrar**: fechas (`updated_at`, `expires_at`, `replaced_at` en el historial), tamaños en bytes (`bytes`), versiones/reloj lógico (`version`, `logical_clock`) y los cajones registrados por cuenta.
- **Tratamiento de IP, registros de plataforma y retención:** el Worker recibe la IP en claro en el borde; el limitador por minuto la usa transitoriamente en memoria; en los contadores diarios de D1 va solo un **HMAC-SHA256** (IPv4 o `/48` IPv6), borrado automáticamente **al día siguiente (UTC)**; Cloudflare puede mantener logs propios de red/Worker según sus políticas. Los blobs cifrados caducan tras **180 días** sin uso (**30 días** en el historial).
- **Borrado activo vs. copias de recuperación:** eliminar la cuenta o una TV borra los registros de **forma inmediata en la base activa** (`db.batch`), pero Cloudflare puede mantener copias automáticas de recuperación (**Time Travel de D1**) durante unos días.
- **Claves y almacenamiento local:** perder la contraseña y también el código de recuperación de 128 bits supone perder los datos para siempre. En Android los secretos van al Keystore del sistema; en Tizen (sin almacén hardware) las sesiones recordadas quedan en `localStorage`, con opción de mantener la sesión solo en RAM.
- **"Mantener la sesión" en el panel:** viene desmarcado. Si lo marcas, ese navegador guarda solo lo necesario para reabrir la cuenta (dirección, token de escritura, clave de datos y usuario, nunca la contraseña), cifrado con una clave WebCrypto no exportable en IndexedDB. El registro deja de valer a los 30 días y se borra al abrir el panel después, o mientras está abierto. Quien use el navegador en ese periodo entra en la cuenta: no lo uses en un ordenador compartido. Salir o cambiar la contraseña lo borra.
- **Base legal y contacto del responsable:** prestación del servicio solicitado por el usuario e interés legítimo contra abusos. Puedes contactar mediante **GitHub Issues** o **Security Advisory privado** en el repositorio del proyecto.

## App de escritorio

Hay una primera versión para Windows, Linux y macOS; el vídeo detrás de la interfaz por ahora solo funciona en Windows. Vea [`apps/desktop`](apps/desktop/README.es.md).

## Avisos del proyecto

La app lee un archivo estático, [`announcements.json`](https://gustavohpinheiro.github.io/Tarsio/announcements.json) (se puede definir otra dirección al compilar con `VITE_ANNOUNCEMENTS_URL`), como máximo una vez al día y nunca durante la reproducción. No se envía ningún dato tuyo: solo se hace el acceso normal a esa dirección, como a cualquier archivo de la web. La consulta se puede desactivar en Ajustes > Avisos.

## Cómo empezar y contribuir

Consulta [README](README.md) y [`CONTRIBUTING.md`](CONTRIBUTING.md) para configurar el entorno (Rust, Node 20+, JDK 17 / Android SDK) y ejecutar las comprobaciones.

## Licencia y aviso legal {#aviso-legal}

Copyright (C) 2026 gustavohpinheiro — software libre bajo [GNU General Public License v3.0 or later](LICENSE), con permiso adicional según la sección 7 de la GPLv3 en [`LICENSE-EXCEPTION`](LICENSE-EXCEPTION) para enlazar con Google Play Services / Google Cast SDK en la variante Android `gms` (válido solo para el código del proyecto). Los datos de IMDb y la API de TMDb son servicios de terceros, con sus propios términos. Tarsio no provee, aloja, vende, indexa ni recomienda contenido, no tiene relación con proveedores, no elude DRM y no ofrece garantía (GPL-3.0-or-later, secciones 15 y 16); utilízalo únicamente con fuentes a las que tengas derecho. La grabación opcional está desactivada por defecto y es bajo tu propia cuenta y riesgo, pudiendo estar prohibida por ley o por los términos del proveedor. Samsung, Tizen, Android, Android TV, Google Cast/Chromecast, TMDB e IMDb son marcas de sus titulares, sin respaldo.
