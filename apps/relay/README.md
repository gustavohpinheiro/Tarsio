# Hospede seu retransmissor

[English](README.en.md) | [Español](README.es.md)

Este Worker serve a página do celular, retransmite quadros cifrados ponta a ponta entre celular e TV por WebSocket usando Durable Objects (`ROOMS` e `ADMISSION`) e também atua como proxy sem cache para consultas da API do TMDb. Ele não baixa fontes nem guarda playlists; com os clientes oficiais, não vê seu conteúdo. O QR leva uma semente secreta no fragmento da URL, que não é enviado nas requisições; os clientes derivam as chaves e cifram os dados. O servidor não consegue exigir que clientes não oficiais cifrem seus quadros.

## Segurança

A TV registra a sala antes de mostrar o QR. O token de entrada, derivado separadamente da chave de cifra, é enviado no subprotocolo WebSocket; a sala guarda seu hash SHA-256. A TV pode revogar com outro segredo: o servidor encerra as conexões e impede reabertura da sala. Se a TV estiver offline, a chave antiga deixa de valer nela imediatamente, mas o encerramento remoto pode esperar a desconexão ou expiração. A sala expira após 90 dias; renovar exige outro QR.

O servidor vê metadados, token de entrada e tamanhos, não a semente; quem o controla pode interromper a sala ou ocupar um papel. Quem controla a publicação também pode alterar a página do celular e roubar o segredo: confie no publicador e verifique a integridade antes de abrir o QR. A página fixa hashes SRI dos scripts, mas isso não protege contra alteração do próprio HTML nem elimina riscos de repetição. Proteja também o QR e os dispositivos pareados.

Os limites do código incluem 60 conexões e 10 criações por minuto por IP e localidade, 100 novas salas por minuto globalmente, quadros de até 64 KiB e 120 mensagens por minuto por conexão. Cada sala aceita uma conexão por papel. Respostas incluem CSP restritiva, HSTS, `no-store` e outras proteções; a página exige origem compatível; o papel TV também aceita a origem opaca `null` do app Tizen empacotado e `https://appassets.androidplatform.net` do casco Android WebView fino, além de `http://tarsio.localhost` e `tarsio://localhost` do app de computador. A página do celular oferece controle remoto (setas, OK, voltar, reproduzir/pausar, retroceder/avançar, canal +/−), digitação no campo em foco na TV e envio de fontes, em português, inglês e espanhol; a TV responde a texto e fontes com confirmações cifradas. O volume do sistema não é controlável pelo app web.

## Pré-requisitos

- Conta Cloudflare, inclusive plano gratuito, e acesso ao painel para ativar Workers.
- Node.js e npm compatíveis com o Wrangler instalado pelo projeto; `npx` acompanha o npm. Não é preciso instalar Wrangler globalmente.
- Git e uma cópia deste repositório.

O projeto usa Durable Objects com armazenamento SQLite e bindings Rate Limiting. Verifique disponibilidade no plano gratuito, cotas diárias de requisições, limites de Durable Objects, WebSockets, armazenamento e preços atuais na documentação oficial de [Workers](https://developers.cloudflare.com/workers/platform/pricing/), [Durable Objects](https://developers.cloudflare.com/durable-objects/platform/pricing/) e [Rate Limiting](https://developers.cloudflare.com/workers/runtime-apis/bindings/rate-limit/). As cotas da plataforma são independentes dos limites de abuso acima e podem mudar.

## Publicar do zero

1. Clone o repositório usando a URL disponibilizada para ele e entre no diretório:

   ```sh
   git clone <URL-DO-REPOSITORIO>
   cd <DIRETORIO-CLONADO>/apps/relay
   npm ci
   ```

2. Execute `npx wrangler login` e autorize a sua conta no navegador. Edite `name` em `wrangler.toml` para um nome adequado à sua implantação. Confira os `namespace_id` conforme a seção de configuração.
3. Execute `npm test` para testar e `npm run build` para verificar o pacote sem publicá-lo. Publique com `npx wrangler deploy`.
4. No painel Cloudflare, ative o subdomínio `workers.dev` da sua conta se necessário, ou configure um domínio próprio e a rota apropriada conforme a [documentação de rotas](https://developers.cloudflare.com/workers/configuration/routing/). Use HTTPS. Um endereço de exemplo fictício é `https://meu-servidor.exemplo.workers.dev`.
5. Abra a origem HTTPS no navegador: `GET /` deve mostrar a página do celular. Não há rota de saúde dedicada. Uma página acessível confirma a publicação dos arquivos, não o pareamento: teste também com uma TV e um celular.

## Configuração do Wrangler

| Item | Função |
| --- | --- |
| `name` | Nome do Worker; escolha antes de publicar. Renomear depois pode criar outro Worker e outra origem: atualize os apps e confira o estado e as rotas na conta. |
| `main` | Ponto de entrada `src/index.js`. |
| `compatibility_date` | Fixa o comportamento de compatibilidade do runtime; atualize conscientemente e teste. |
| `rules` | Importa HTML, `phone.js` e `protocol.js` como texto; `fallthrough` permite aplicar regras seguintes. |
| `durable_objects.bindings` | `ROOMS` aponta para a classe `Room`, uma sala por identificador; `ADMISSION` aponta para `Admission`, contador global de novas salas. Os nomes são usados pelo código. |
| `migrations` | `v1` cria `Room` e `v2` cria `Admission` como classes SQLite. Preserve tags e histórico de migração já publicados; alterações de classes exigem migração apropriada. |
| `ratelimits` | `CONNECTION_LIMIT` e `CREATION_LIMIT` são bindings usados pelo código; seus limites e períodos estão em `simple`. Cada `namespace_id` identifica contadores: escolha IDs distintos dos usados por outros bindings na conta para evitar compartilhamento acidental. |

Renomear bindings ou classes exige mudanças correspondentes no código e, para classes implantadas, migração apropriada; não basta editar o TOML. Alterar IDs de rate limit muda os contadores usados. O `name` não é uma senha, e não há credenciais neste arquivo.

## Conectar os aplicativos

Use a origem HTTPS pública, sem caminho nem barra final, por exemplo `https://meu-servidor.exemplo.workers.dev`. É configuração pública, não coloque segredos nela. Sem URL válida o recurso fica desligado; gere e instale novo build após mudar a origem.

No diretório `apps/tizen_web`, depois dos pré-requisitos e preparação descritos no [README do Tizen](../tizen_web/README.md), em shell POSIX:

```sh
export VITE_RELAY_URL=https://meu-servidor.exemplo.workers.dev
npm run build
npm run package:tizen
```

No diretório `apps/android_tv`, após preparar o ambiente conforme o [README do Android](../android_tv/README.md):

```sh
export TARSIO_RELAY_URL=https://meu-servidor.exemplo.workers.dev
./gradlew assembleDebug
```

O Android lê `TARSIO_RELAY_URL` do ambiente no build, não de propriedade Gradle. No PowerShell, defina as variáveis com `$env:VITE_RELAY_URL = 'https://meu-servidor.exemplo.workers.dev'` ou `$env:TARSIO_RELAY_URL = 'https://meu-servidor.exemplo.workers.dev'`; no Windows use `./gradlew.bat assembleDebug`.

## Operação e custos

Para atualizar, obtenha a revisão desejada do repositório, execute `npm ci`, `npm test` e `npx wrangler deploy` em `apps/relay`. Para acompanhar logs, use `npx wrangler tail` no mesmo diretório; trate logs e metadados como sensíveis. Para remover a implantação, use `npx wrangler delete` e confirme as instruções apresentadas; confira também rotas, domínio e dados de Durable Objects no painel e na documentação Cloudflare. Remover o serviço interrompe os pareamentos.

Monitore uso e cobrança no painel. Requisições, mensagens, alarmes e armazenamento podem consumir cotas; hibernação não elimina todos os custos. Se atingir um limite, confira o tipo de cota, aguarde sua renovação ou avalie o plano pago e seus preços, e investigue tráfego abusivo. Respostas HTTP 429 também podem indicar os limites próprios acima; reduzir tentativas e aguardar ajuda nesses casos.

## Próximos serviços

O proxy TMDb encaminha consultas sem armazenar cache de respostas e mantém a chave como segredo do Worker; consulte a seção abaixo.

## Integridade da página do celular

A página `public/index.html` fixa o hash SRI (sha384) de `protocol.js` e `phone.js`. Ao alterar um desses arquivos, recalcule o hash (por exemplo `openssl dgst -sha384 -binary public/protocol.js | openssl base64 -A`) e atualize o atributo `integrity`; `npm test` (`test/integrity.test.js`) falha enquanto houver divergência. Nunca publique com esse teste falhando: o navegador recusaria o módulo e a página do celular deixaria de funcionar. `node scripts/integrity.mjs` grava os hashes. A fonte e o mascote vão embutidos no HTML, porque a CSP bloqueia carregá-los por URL; `python scripts/embed_assets.py` (fonttools e brotli) os gera a partir dos arquivos do app.

## TMDb

O proxy encaminha consultas textuais diretamente ao TMDb sem cache de respostas no D1; imagens também continuam no TMDb. Crie o banco com `npx wrangler d1 create tarsio-tmdb`, copie `wrangler.toml` para `wrangler.local.toml` (ignorado pelo Git), preencha nele o `database_id` retornado e aplique o esquema com `npx wrangler d1 migrations apply tarsio-tmdb --remote --config wrangler.local.toml` (usado apenas para o contador global por minuto `tmdb_rate`; a migração `0003_drop_tmdb_cache.sql` remove as antigas tabelas de cache). Use `--config wrangler.local.toml` também nos comandos de publicação e segredo. Configure a chave apenas como segredo com `npx wrangler secret put TMDB_API_KEY`. Não publique o identificador nem a chave no repositório.

Os limites por minuto são 30 consultas interativas por IP por localidade e 600 globalmente; varreduras usam limites separados de 24 por IP por localidade e 200 globalmente; pedidos sem IP compartilham o limite de 5 consultas por minuto por localidade. Endereços IPv6 são agrupados por /64; respostas têm no máximo 1 MiB e retornam com `Cache-Control: no-store`. Confira as [cotas e preços atuais do D1](https://developers.cloudflare.com/d1/platform/pricing/) e do plano Workers antes de ativar. Para desligar o serviço, remova o segredo com `npx wrangler secret delete TMDB_API_KEY`; ele responderá 503.

Prefira token v4 (Bearer): com chave v3 o parâmetro `api_key` integra a URL enviada ao TMDb, e ferramentas de observabilidade ou rastreamento podem registrar essa URL. Este produto usa a API do TMDB, mas não é endossado nem certificado pelo TMDB; verifique os termos de uso não comercial do TMDb.

## Backup das configurações na nuvem

Os endpoints `GET/PUT/DELETE /backup/:id` guardam blobs cifrados no aparelho em um banco D1 separado (`BACKUP_DB`). Crie o banco com `npx wrangler d1 create tarsio-backup`, preencha o `database_id` no `wrangler.local.toml` e aplique o esquema com `npx wrangler d1 migrations apply tarsio-backup --remote --config wrangler.local.toml` (usa `migrations_backup/`). Configure também o segredo de hash dos endereços com `npx wrangler secret put BACKUP_IP_PEPPER --config wrangler.local.toml` (valor aleatório forte, nunca versionado no repositório; sem ele gravações `PUT` são recusadas).

O servidor nunca recebe dados legíveis nem o código completo: recebe apenas o identificador público de 10 caracteres, o hash SHA-256 do token de escrita (`Authorization: Bearer tbk....` em `PUT` e `DELETE`) e o blob opaco de até 600 KiB. Registros ficam protegidos contra substituição ou remoção sem o token correspondente e expiram após 180 dias sem acesso (prazo renovado ao regravar ou ler), com limpeza diária às 04:17 UTC (`scheduled`) para backups vencidos e contadores de dias anteriores (que também são limpos nas gravações `PUT`). Endereços IPv6 são agrupados por `/48` no backup; limites por `/48` (ou IPv4): 30 leituras, 10 gravações/remoções e 5 pedidos sem IP por minuto por localidade, além de cota diária atômica no D1 via HMAC-SHA256 com `BACKUP_IP_PEPPER` (até 5 novos backups ou 2 MiB novos por IP/dia, teto global diário de 20 MiB novos por dia e cota global de armazenamento de 400 MiB).

## Conta Tarsio e várias TVs (conhecimento zero)

As rotas `/backup/:accountId`, `/backup/:id/rotate`, `/backup/:accountId/:drawerId` e `/backup/:accountId/:drawerId/history` (migração `0003_account_drawers.sql` no mesmo `BACKUP_DB`) guardam o envelope da conta (até 128 KiB), as gavetas individuais por TV (até 600 KiB cada, teto de 8 MiB e 20 gavetas por conta) e até 10 versões anteriores por gaveta por 30 dias. Todas as alterações críticas (`DELETE` de conta, `POST /rotate`, `PUT` de gaveta + histórico e `DELETE` de gaveta + histórico) usam `db.batch([...])` transacional. Nota de implantação: a migração `0003_account_drawers.sql` foi editada na revisão (adição de `fail_count`) porque ainda não havia sido aplicada — **aplicar apenas em D1 novo** (sem `0003` aplicada anteriormente).

- **Defesa contra força bruta:** leituras e falhas de conta têm piso mínimo de tempo (`25 ms`), resposta idêntica (`404 {"error":"not found"}`) para endereço inexistente ou credencial errada, limite diário por IP/dia (`120` leituras e `25` falhas de escrita/rotação por IP/dia no `account_ip_daily`) e desaceleração global aplicada apenas em respostas de falha após 30 falhas em janelas de 5 minutos (teto de `2000 ms` de atraso adicional; respostas de sucesso não recebem atraso). Os hashes de IP (`HMAC-SHA256` diário) são apagados no dia seguinte (UTC).
- **CORS do painel estático:** configurável via variável de ambiente `PAINEL_ORIGINS` (lista separada por vírgulas), além das origens das TVs (`TV_ORIGINS`). Não há origem de painel fixada no código.

### Por que o servidor não guarda senhas nem dados legíveis

- **Segredo não sai do cliente, mas ataque offline existe:** o cliente deriva localmente (`Argon2id` `32 MiB`, `t = 3`, `p = 1` sobre senha em **NFC** + `HKDF-SHA256`) o endereço opaco da conta, a KEK e o token de escrita. Como o endereço e o hash do token derivam da senha, alguém com acesso ao banco D1 completo poderia testar pares `(usuário, senha)` offline — o que protege é a política obrigatória de senha forte aliada ao Argon2id.
- **Conteúdo cifrado e metadados técnicos:** o D1 guarda blobs cifrados no aparelho (`XChaCha20-Poly1305`) mais metadados técnicos sem criptografia: datas (`updated_at`, `expires_at`, `replaced_at` no histórico), tamanhos em bytes (`bytes`), versões/relógios lógicos (`version`, `logical_clock`) e as gavetas ligadas à conta. Nem o mantenedor lê listas, perfis ou favoritos.
- **IP em claro, logs da plataforma e HMAC diário:** o Worker recebe o IP em claro na borda; o limitador por minuto o utiliza transitoriamente em memória; nos contadores diários do D1 vai apenas um **HMAC-SHA256** (IPv4 ou `/48` IPv6), apagado **no dia seguinte (UTC)**. A Cloudflare pode manter logs próprios de rede/Worker segundo sua política.
- **Exclusão ativa e Time Travel:** a exclusão solicitada pelo usuário ou pela limpeza diária de **180 dias** (**30 dias** no histórico) remove os registros **imediatamente do banco ativo**, porém a Cloudflare pode manter cópias automáticas de recuperação (**Time Travel do D1**) por alguns dias antes da remoção definitiva.
- **Perda definitiva das chaves e contato:** perder a senha e também o código de recuperação de 128 bits significa perder os dados para sempre. Base legal (LGPD): execução de serviço solicitado pelo titular e legítimo interesse contra abusos. Contato do controlador via **Issues** ou **Security Advisory privado** no repositório GitHub do projeto.
