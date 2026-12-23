# Painel da conta Tarsio

Página estática (Vite + TypeScript + o núcleo Rust em WebAssembly) para gerenciar as TVs, listas e perfis de uma
Conta Tarsio. Tudo é cifrado no navegador; o servidor só guarda blobs.

```
npm ci
npm run wasm        # núcleo para o navegador
npm run wasm:node   # núcleo para os testes
npm test
VITE_RELAY_URL=https://seu-servidor npm run build
```

## Segurança da página

O build acrescenta uma política de segurança (`csp.ts`) que só permite arquivos do próprio endereço, o WebAssembly
do núcleo e o servidor de `VITE_RELAY_URL`.

No GitHub Pages, todas as páginas de um mesmo usuário ou organização (`usuario.github.io/...`) têm a **mesma
origem**: outra página publicada ali alcança o armazenamento do painel, inclusive o registro de "Continuar
conectado" (a chave não pode ser exportada, mas pode ser usada). Publique o painel num domínio próprio, ou numa
conta que não publique outras páginas.

## Publicar um aviso

Os avisos ficam em [`public/announcements.json`](public/announcements.json), publicado junto com o painel. Edite o
arquivo pelo próprio GitHub (ícone de lápis), acrescente um item em `items` e confirme na branch `main`: a publicação
do painel roda sozinha.

```json
{
  "version": 1,
  "items": [
    {
      "id": "2026-12-manutencao",
      "level": "important",
      "starts_at": "2026-12-22T00:00:00Z",
      "expires_at": "2027-01-22T00:00:00Z",
      "platforms": ["tizen", "android", "desktop", "web"],
      "min_version": null,
      "max_version": null,
      "title": { "pt-BR": "Manutenção", "en": "Maintenance", "es": "Mantenimiento" },
      "body": { "pt-BR": "Texto do aviso.", "en": "Notice text.", "es": "Texto del aviso." }
    }
  ]
}
```

- `id` único; `level` é `info` ou `important`.
- O aviso aparece entre `starts_at` e `expires_at`, nas `platforms` listadas (`desktop` é o app de computador, `web` é este painel).
- `min_version` e `max_version` (ou `null`) limitam pela versão do programa que mostra o aviso.
- Título e texto nos três idiomas, só texto puro: HTML, links e código não são interpretados.
- Limites (os mesmos do app): arquivo de até 64 KiB, 20 itens, título de até 120 caracteres e texto de até 1.000.
- Item fora desse formato é ignorado. `npm test` aponta o problema antes da publicação.
