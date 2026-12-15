# Seu próprio servidor

O servidor do projeto ajuda a TV e o celular a se comunicarem quando você pareia os aparelhos. As mensagens do pareamento são cifradas entre eles. Builds que incluem a integração também podem usar o servidor do projeto automaticamente para recursos do TMDb.

## Quando vale a pena ter um servidor próprio?

Na maioria dos casos, use a configuração que acompanha o app. Um servidor próprio é útil se você quer controlar a implantação, manter o serviço sob sua conta ou testar alterações. Você precisa de uma conta Cloudflare e deve acompanhar limites e custos do serviço.

## Passos resumidos

1. Obtenha uma cópia do repositório e instale Node.js, npm e Git.
2. Abra `apps/relay` e instale as dependências com `npm ci`.
3. Entre na Cloudflare com `npx wrangler login` e escolha o nome do Worker em `wrangler.toml`.
4. Publique com `npx wrangler deploy` e use o endereço HTTPS atribuído à sua implantação. Um exemplo fictício é `https://meu-servidor.exemplo.workers.dev`.
5. Teste o endereço no navegador e depois faça um pareamento entre a TV e o celular.

## Apontar o app para seu servidor

O endereço é definido durante a criação do app. No Tizen, configure `VITE_RELAY_URL`; no Android TV, configure `TARSIO_RELAY_URL`. Use somente a origem HTTPS, sem caminho nem barra final, por exemplo `https://meu-servidor.exemplo.workers.dev`. Depois gere e instale um novo build.

O guia técnico completo, com configuração, publicação, operação e custos, está em [apps/relay/README.md](../../apps/relay/README.md) e [README.en.md](../../apps/relay/README.en.md). Para preparar cada app, consulte também o [guia do Tizen](../../apps/tizen_web/README.md) e o [guia do Android TV](../../apps/android_tv/README.md).
