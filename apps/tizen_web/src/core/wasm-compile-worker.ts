/** Compila o módulo fora da UI; o módulo compilado é clonado para o contexto principal. */
self.onmessage = async (event: MessageEvent<ArrayBuffer>) => {
  try {
    const module = await WebAssembly.compile(event.data);
    self.postMessage({ module });
  } catch (error) {
    self.postMessage({ error: String(error) });
  }
};
