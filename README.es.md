# Tarsio

[Português](README.pt.md) | [English](README.md) | Español

**Reproductor IPTV libre, de código abierto y local-first para Samsung TV (Tizen), Android TV, teléfonos y tabletas.**

[![Licencia: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3--0--or--later-blue.svg)](LICENSE)
![Núcleo](https://img.shields.io/badge/core-Rust-orange.svg)
![Plataformas](https://img.shields.io/badge/platforms-Tizen%20%7C%20Android%20TV%20%7C%20Android-lightgrey.svg)
![Uso](https://img.shields.io/badge/use-non--commercial-green.svg)

Tarsio reproduce las listas M3U / Xtream y guías XMLTV **que ya tienes**. Por defecto todo permanece en tu dispositivo, rápido incluso en televisores antiguos de 1 GB, compartiendo la lógica en un único núcleo Rust (WebAssembly en web/Tizen/panel y UniFFI en Android).

> Tarsio es solo un reproductor. No proporciona canales, listas ni contenido. Consulta el [aviso legal](#aviso-legal).

## Por qué el servidor no guarda contraseñas ni datos legibles

La sincronización opcional entre varias TVs (`Ajustes -> Cuenta Tarsio`) y el panel estático (`painel/`) cifran todo en el propio dispositivo:

- **Tu usuario y contraseña nunca salen del dispositivo.** La TV o el navegador normaliza la contraseña en **NFC**, deriva localmente un secreto maestro con **Argon2id** (`m = 32 MiB`, `t = 3`, `p = 1`) y obtiene tres valores con **HKDF-SHA256**: la dirección opaca de la cuenta, la clave envolvente (KEK) y el token de escritura.
- **Límite frente a ataques offline:** como la dirección y el token se derivan del usuario y la contraseña mediante Argon2id, quien obtenga una copia completa de la base D1 podría probar pares `(usuario, contraseña)` offline. Lo que protege en ese escenario es la **política obligatoria de contraseña fuerte** (12+ caracteres o 4+ palabras, rechazando patrones comunes, repetidos o previsibles) junto con el coste de Argon2id.
- **Datos cifrados y metadatos técnicos:** el servidor guarda solo blobs cifrados (`XChaCha20-Poly1305` con DEK aleatoria), por lo que ni el mantenedor puede leer listas o perfiles. Aun así, D1 conserva **metadatos técnicos sin cifrar**: fechas (`updated_at`, `expires_at`, `replaced_at` en el historial), tamaños en bytes (`bytes`), versiones/reloj lógico (`version`, `logical_clock`) y los cajones registrados por cuenta.
- **Tratamiento de IP, registros de plataforma y retención:** el Worker recibe la IP en claro en el borde; el limitador por minuto la usa transitoriamente en memoria; en los contadores diarios de D1 va solo un **HMAC-SHA256** (IPv4 o `/48` IPv6), borrado automáticamente **al día siguiente (UTC)**; Cloudflare puede mantener logs propios de red/Worker según sus políticas. Los blobs cifrados caducan tras **180 días** sin uso (**30 días** en el historial).
- **Borrado activo vs. copias de recuperación:** eliminar la cuenta o una TV borra los registros de **forma inmediata en la base activa** (`db.batch`), pero Cloudflare puede mantener copias automáticas de recuperación (**Time Travel de D1**) durante unos días.
- **Claves y almacenamiento local:** perder la contraseña y también el código de recuperación de 128 bits supone perder los datos para siempre. En Android los secretos van al Keystore del sistema; en Tizen (sin almacén hardware) las sesiones recordadas quedan en `localStorage`, con opción de mantener la sesión solo en RAM.
- **Base legal y contacto del responsable:** prestación del servicio solicitado por el usuario e interés legítimo contra abusos. Puedes contactar mediante **GitHub Issues** o **Security Advisory privado** en el repositorio del proyecto.

## Cómo empezar y contribuir

Consulta [`README.en.md`](README.md) y [`CONTRIBUTING.md`](CONTRIBUTING.md) para configurar el entorno (Rust, Node 20+, JDK 17 / Android SDK) y ejecutar las comprobaciones.

## Licencia y aviso legal {#aviso-legal}

Copyright (C) 2026 gustavohpinheiro — software libre bajo [GNU General Public License v3.0 or later](LICENSE). Tarsio no provee, aloja ni recomienda canales o listas; utilízalo únicamente con fuentes legítimas.
