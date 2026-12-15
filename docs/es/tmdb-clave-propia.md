# Usa tu propia clave de TMDb

La app puede consultar TMDb para mostrar descripciones, reparto, fotos y puntuaciones de películas y series. Esto ayuda a identificar los títulos y completar la información del catálogo.

De forma predeterminada, si la versión instalada se preparó con un servidor del proyecto que ofrece esta función, la app lo usa automáticamente. En ese caso, no necesitas crear una cuenta ni introducir una clave. Si la compilación no incluye ese servidor o prefieres usar tu propia clave, sigue estos pasos. Usar una clave propia es opcional.

## Obtener una clave

1. Crea una cuenta gratuita en TMDb.
2. En la configuración de tu cuenta, solicita una clave de API. Elige el uso no comercial y proporciona los datos que te solicite TMDb.
3. Si aparece la opción, prefiere el **Token de lectura de la API** (API Read Access Token, versión 4). Trata la clave como una contraseña: no la publiques ni la compartas.

## Introducir la clave en el televisor

1. Abre **Ajustes**.
2. Selecciona **TMDb (opcional)**.
3. Selecciona **Clave de TMDb (opcional)** e introduce la clave con el teclado del televisor.
4. Guarda. Si aparece, selecciona **Probar clave** para comprobarla.

La clave queda oculta después de guardarla. Se almacena solamente en este dispositivo. La app la usa para consultar TMDb; la app sigue funcionando sin ella, aunque esta función puede no estar disponible.

## Android TV

1. Abre **Ajustes** en la app.
2. Pulsa **TMDb (opcional)**.
3. Elige **Clave de TMDb (opcional)**, introduce la clave y guarda.
4. Selecciona **Probar clave**, si aparece, para comprobarla.

En Android TV, la clave se guarda en el almacenamiento seguro del dispositivo. No se incluye en las exportaciones de la app.

## Cambiar o eliminar la clave

Para cambiarla, vuelve a **Ajustes > TMDb (opcional) > Clave de TMDb** e introduce la nueva. Para eliminarla, abre la misma pantalla y elige **Eliminar la clave de TMDb**. Sin una clave propia, la app vuelve al comportamiento disponible en esa compilación, que puede incluir el servidor del proyecto.

La app usa la API de TMDb, pero TMDb no la respalda ni certifica.
