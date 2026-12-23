# Aloja tu propio retransmisor

[Versão em português](README.md) | [English](README.en.md) | [Español](README.es.md)

Este Worker sirve la página del teléfono, retransmite tramas cifradas de extremo a extremo entre el teléfono y el televisor mediante WebSocket usando Durable Objects (`ROOMS` y `ADMISSION`) y también actúa como proxy sin caché para consultas a la API de TMDb. No descarga fuentes ni almacena listas; con los clientes oficiales, no puede ver su contenido. El código QR contiene una semilla secreta en el fragmento de la URL, que no se envía en las solicitudes; los clientes derivan las claves y cifran los datos. El servidor no puede obligar a los clientes no oficiales a cifrar sus tramas.

## Seguridad

El televisor registra la sala antes de mostrar el QR. El token de acceso, derivado por separado de la clave de cifrado, se envía en el subprotocolo WebSocket; la sala almacena su hash SHA-256. El televisor puede revocar la sala con otro secreto: el servidor cierra las conexiones e impide volver a abrirla. Si el televisor está desconectado, la clave anterior deja de funcionar en él de inmediato, pero el cierre remoto puede esperar a que se desconecte o expire. La sala caduca después de 90 días; para renovarla hay que generar otro QR.

El servidor ve metadatos, el token de acceso y los tamaños, pero no la semilla; quien lo administra puede interrumpir la sala u ocupar un papel. Quien controla la publicación también puede cambiar la página del teléfono y robar el secreto: confía en quien publica y verifica la integridad antes de abrir el QR. La página fija hashes SRI para los scripts, pero eso no protege frente a cambios en el propio HTML ni elimina los riesgos de repetición. Protege también el QR y los dispositivos vinculados.

Los límites del código incluyen 60 conexiones y 10 solicitudes de creación por minuto por IP y ubicación, 100 salas nuevas por minuto a nivel global, tramas de hasta 64 KiB y 120 mensajes por minuto por conexión. Cada sala acepta una conexión por papel. Las respuestas incluyen CSP restrictiva, HSTS, `no-store` y otras protecciones; la página del teléfono requiere un origen compatible; el rol TV también acepta el origen opaco `null` de la app Tizen empaquetada y `https://appassets.androidplatform.net` de la carcasa Android WebView fina, además de `http://tarsio.localhost` y `tarsio://localhost` de la app de computadora. La página del teléfono ofrece control remoto (flechas, OK, volver, reproducir/pausar, retroceder/avanzar, canal +/−), escritura en el campo enfocado de la TV y envío de fuentes, en portugués, inglés y español; la TV responde a texto y fuentes con confirmaciones cifradas. El volumen del sistema no se controla desde la app web.

## Requisitos

- Una cuenta de Cloudflare, incluido el plan gratuito, y acceso al panel para activar Workers.
- Node.js y npm compatibles con Wrangler instalado por el proyecto; `npx` viene con npm. No hace falta instalar Wrangler globalmente.
- Git y una copia de este repositorio.

El proyecto usa Durable Objects con almacenamiento SQLite y bindings de Rate Limiting. Comprueba la disponibilidad en el plan gratuito, las cuotas diarias de solicitudes, los límites de Durable Objects, WebSockets y almacenamiento, y los precios actuales en la documentación oficial de [Workers](https://developers.cloudflare.com/workers/platform/pricing/), [Durable Objects](https://developers.cloudflare.com/durable-objects/platform/pricing/) y [Rate Limiting](https://developers.cloudflare.com/workers/runtime-apis/bindings/rate-limit/). Las cuotas de la plataforma son independientes de los límites de abuso anteriores y pueden cambiar.

## Publicar desde cero

1. Clona el repositorio con la URL que se te haya proporcionado y entra en el directorio:

   ```sh
   git clone <URL-DEL-REPOSITORIO>
   cd <DIRECTORIO-CLONADO>/apps/relay
   npm ci
   ```

2. Ejecuta `npx wrangler login` y autoriza tu cuenta en el navegador. Cambia `name` en `wrangler.toml` por un nombre adecuado para tu instalación. Comprueba los valores de `namespace_id` como se explica en la sección de configuración.
3. Ejecuta `npm test` y `npm run build` para probar y comprobar el paquete sin publicarlo. Publica con `npx wrangler deploy`.
4. En el panel de Cloudflare, activa el subdominio `workers.dev` de tu cuenta si hace falta, o configura un dominio propio y la ruta correspondiente según la [documentación de rutas](https://developers.cloudflare.com/workers/configuration/routing/). Usa HTTPS. Un ejemplo ficticio es `https://meu-servidor.exemplo.workers.dev`.
5. Abre el origen HTTPS en el navegador: `GET /` debe mostrar la página del teléfono. No hay una ruta de estado específica. Que la página cargue confirma que se publicaron los archivos, pero no que la vinculación funcione: pruébala también con un televisor y un teléfono.

## Configuración de Wrangler

| Elemento | Función |
| --- | --- |
| `name` | Nombre del Worker; elígelo antes de publicar. Cambiarlo después puede crear otro Worker y otro origen: actualiza las apps y comprueba el estado y las rutas de la cuenta. |
| `main` | Punto de entrada `src/index.js`. |
| `compatibility_date` | Fija el comportamiento de compatibilidad del entorno; actualízalo deliberadamente y prueba. |
| `rules` | Importa HTML, `phone.js` y `protocol.js` como texto; `fallthrough` permite aplicar las reglas siguientes. |
| `durable_objects.bindings` | `ROOMS` apunta a la clase `Room`, una sala por identificador; `ADMISSION` apunta a `Admission`, el contador global de salas nuevas. El código usa estos nombres. |
| `migrations` | `v1` crea `Room` y `v2` crea `Admission` como clases SQLite. Conserva las etiquetas publicadas y el historial de migraciones; los cambios de clase requieren una migración adecuada. |
| `ratelimits` | `CONNECTION_LIMIT` y `CREATION_LIMIT` son bindings usados por el código; sus límites y períodos están en `simple`. Cada `namespace_id` identifica contadores: elige IDs distintos de los otros bindings de la cuenta para evitar que se compartan por accidente. |

Cambiar los nombres de bindings o clases requiere cambios correspondientes en el código y, para clases ya publicadas, una migración adecuada; editar solo TOML no basta. Cambiar los IDs de limitación altera los contadores utilizados. `name` no es una contraseña y este archivo no contiene credenciales.

## Conectar las aplicaciones

Usa el origen HTTPS público, sin ruta ni barra final, por ejemplo `https://meu-servidor.exemplo.workers.dev`. Es una configuración pública; no pongas secretos en ella. Sin una URL válida, la función queda desactivada; genera e instala una nueva compilación después de cambiar el origen.

En `apps/tizen_web`, después de cumplir los requisitos y preparar el entorno según el [README de Tizen](../tizen_web/README.md), en una consola POSIX:

```sh
export VITE_RELAY_URL=https://meu-servidor.exemplo.workers.dev
npm run build
npm run package:tizen
```

En `apps/android_tv`, después de preparar el entorno según el [README de Android](../android_tv/README.md):

```sh
export TARSIO_RELAY_URL=https://meu-servidor.exemplo.workers.dev
./gradlew assembleDebug
```

Android lee `TARSIO_RELAY_URL` del entorno de compilación, no de una propiedad de Gradle. En PowerShell, define `$env:VITE_RELAY_URL = 'https://meu-servidor.exemplo.workers.dev'` o `$env:TARSIO_RELAY_URL = 'https://meu-servidor.exemplo.workers.dev'`; en Windows usa `./gradlew.bat assembleDebug`.

## Operación y costes

Para actualizar, obtén la revisión deseada del repositorio y ejecuta `npm ci`, `npm test` y `npx wrangler deploy` en `apps/relay`. Para consultar los registros, ejecuta `npx wrangler tail` en el mismo directorio; trata los registros y metadatos como información sensible. Para eliminar la instalación, ejecuta `npx wrangler delete` y sigue las instrucciones de confirmación; comprueba también las rutas, el dominio y los datos de Durable Objects en el panel y en la documentación de Cloudflare. Eliminar el servicio interrumpe las vinculaciones.

Controla el uso y la facturación en el panel. Las solicitudes, los mensajes, las alarmas y el almacenamiento pueden consumir cuotas; la hibernación no elimina todos los costes. Si se agota una cuota, identifica cuál es, espera a que se renueve o considera el plan de pago y sus precios, e investiga el tráfico abusivo. Las respuestas HTTP 429 también pueden indicar los límites propios descritos arriba; en ese caso, reduce los intentos y espera.

## Próximos servicios

El proxy de TMDb reenvía consultas sin almacenar caché de respuestas en D1 y guarda la clave como secreto del Worker.

## Integridad de la página del teléfono

`public/index.html` fija el hash SRI (sha384) de `protocol.js` y `phone.js`. Al cambiar cualquiera de esos archivos, vuelve a calcular el hash (por ejemplo, `openssl dgst -sha384 -binary public/protocol.js | openssl base64 -A`) y actualiza el atributo `integrity`; `npm test` (`test/integrity.test.js`) falla si no coinciden. Nunca publiques si esa prueba falla: el navegador rechazará el módulo y la página del teléfono dejará de funcionar. `node scripts/integrity.mjs` escribe los hashes. La fuente y la mascota van incrustadas en el HTML porque la CSP impide cargarlas por URL; `python scripts/embed_assets.py` (fonttools y brotli) las genera a partir de los archivos de la app.

## Cuentas sin contraseña guardada y varias TVs

Sobre la misma base D1 `BACKUP_DB` (`migrations_backup/0003_account_drawers.sql`), las rutas `/backup/:accountId`, `/backup/:id/rotate`, `/backup/:accountId/:drawerId` y `/backup/:accountId/:drawerId/history` almacenan sobres cifrados (hasta 128 KiB), cajones por TV (hasta 600 KiB cada uno, límite de 8 MiB y 20 cajones por cuenta) e historial de 30 días (hasta 10 versiones), usando `db.batch([...])` transaccional en borrados, rotaciones y grabaciones. Nota de despliegue: la migración `0003_account_drawers.sql` se editó en la revisión (`fail_count`) porque nunca se aplicó todavía — **aplicar solo en D1 nuevo** (sin `0003` previa). Protección contra fuerza bruta: respuesta idéntica (`404`), piso temporal mínimo (`25 ms`), límites diarios por IP (`120` lecturas y `25` fallos por IP/día) y desaceleración global aplicada solo en errores (máximo `2000 ms`, nunca en respuestas exitosas). Los orígenes CORS del panel se configuran vía `PAINEL_ORIGINS`.

### Por qué el servidor no guarda contraseñas ni datos legibles

- **Modelo frente a ataques offline:** el cliente deriva localmente (`Argon2id` `32 MiB`, `t = 3`, `p = 1` sobre contraseña en **NFC** + `HKDF-SHA256`) la dirección de la cuenta, la KEK y el token de escritura. Quien tenga el banco D1 completo puede probar `(usuario, contraseña)` offline; la protección se basa en contraseñas fuertes obligatorias y Argon2id.
- **Datos cifrados y metadatos técnicos:** el servidor guarda blobs cifrados (`XChaCha20-Poly1305`) más metadatos técnicos sin cifrar en D1: fechas (`updated_at`, `expires_at`, `replaced_at` en historial), tamaños (`bytes`), versiones/reloj lógico (`version`, `logical_clock`) y los cajones registrados por cuenta.
- **IP en claro, logs de plataforma y HMAC diario:** el Worker recibe la IP en claro en el borde; el limitador por minuto la usa transitoriamente en memoria; D1 conserva solo un **HMAC-SHA256** diario (IPv4 o `/48` IPv6), eliminado **al día siguiente (UTC)**; Cloudflare puede mantener logs propios según su política.
- **Borrado activo y Time Travel:** las cuentas caducan tras **180 días** sin uso (**30 días** en historial), y el borrado por el titular es inmediato en la base activa, aunque Cloudflare puede retener copias de recuperación (**Time Travel de D1**) durante algunos días.
- **Pérdida irreversible y contacto:** perder la contraseña y el código de 128 bits supone perder los datos. Contacto del responsable: GitHub Issues o Security Advisory privado en el repositorio del proyecto.
