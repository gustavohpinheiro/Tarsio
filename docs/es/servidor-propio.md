# Tu propio servidor

El servidor del proyecto ayuda al televisor y al teléfono a comunicarse cuando vinculas los dispositivos. Los mensajes de vinculación se cifran entre ellos. Las compilaciones que incluyen la integración también pueden usar automáticamente el servidor del proyecto para las funciones de TMDb.

## ¿Cuándo conviene tener un servidor propio?

Para la mayoría de las personas, basta con la configuración incluida en la app. Un servidor propio es útil si quieres controlar la publicación, mantener el servicio en tu cuenta o probar cambios. Necesitas una cuenta de Cloudflare y debes vigilar los límites y costes del servicio.

## Pasos resumidos

1. Obtén una copia del repositorio e instala Node.js, npm y Git.
2. Abre `apps/relay` e instala las dependencias con `npm ci`.
3. Inicia sesión en Cloudflare con `npx wrangler login` y elige el nombre del Worker en `wrangler.toml`.
4. Publica con `npx wrangler deploy` y usa la dirección HTTPS asignada a tu publicación. Un ejemplo ficticio es `https://meu-servidor.exemplo.workers.dev`.
5. Abre la dirección en el navegador y después prueba la vinculación entre un televisor y un teléfono.

## Indicarle a la app tu servidor

Configura la dirección al crear la app. Para Tizen, configura `VITE_RELAY_URL`; para Android TV, configura `TARSIO_RELAY_URL`. Usa solo el origen HTTPS, sin ruta ni barra final, por ejemplo `https://meu-servidor.exemplo.workers.dev`. Después, genera e instala una nueva compilación.

La guía técnica completa, con configuración, publicación, operación y costes, está en [apps/relay/README.md](../../apps/relay/README.md) y [README.en.md](../../apps/relay/README.en.md). Para preparar cada app, consulta también la [guía de Tizen](../../apps/tizen_web/README.md) y la [guía de Android TV](../../apps/android_tv/README.md).
