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

- **Tu usuario y contraseña nunca salen del dispositivo.** La TV o el navegador deriva localmente un secreto maestro con **Argon2id** (`m = 32 MiB`, `t = 3`, `p = 1`) y obtiene tres valores distintos con **HKDF-SHA256**: la dirección opaca de la cuenta, la clave envolvente (KEK) y el token de escritura.
- **El servidor solo guarda blobs cifrados en el dispositivo**, en direcciones que no identifican a nadie (`XChaCha20-Poly1305` con clave aleatoria DEK). No conoce tu usuario, no tiene tu contraseña ni su hash, y no puede leer el contenido — ni siquiera quien mantiene el servicio.
- **Para autorizar escrituras**, el servidor guarda únicamente el **hash SHA-256** del token derivado (comparación en tiempo constante) y devuelve la misma respuesta y tiempo si la cuenta no existe o la credencial es incorrecta.
- **Datos mínimos y borrado automático:** solo se procesa el hash de IP (HMAC-SHA256 diario por IPv4 o `/48` IPv6), borrado automáticamente al cambiar el día UTC, junto con los blobs cifrados, que se eliminan tras **180 días** sin uso (**30 días** en el historial de versiones) o inmediatamente cuando los borras en el panel.
- **Perder la contraseña y el código de recuperación significa perder los datos**, porque la DEK solo queda envuelta por esas dos claves y nadie más tiene copia.
- **Base legal y contacto del responsable:** prestación del servicio solicitado por el usuario e interés legítimo contra abusos. Puedes contactar mediante **GitHub Issues** o **Security Advisory privado** en el repositorio del proyecto.

## Cómo empezar y contribuir

Consulta [`README.en.md`](README.md) y [`CONTRIBUTING.md`](CONTRIBUTING.md) para configurar el entorno (Rust, Node 20+, JDK 17 / Android SDK) y ejecutar las comprobaciones.

## Licencia y aviso legal {#aviso-legal}

Copyright (C) 2026 gustavohpinheiro — software libre bajo [GNU General Public License v3.0 or later](LICENSE). Tarsio no provee, aloja ni recomienda canales o listas; utilízalo únicamente con fuentes legítimas.
