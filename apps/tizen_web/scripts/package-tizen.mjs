// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// Prepara build/wgt/ (conteúdo do widget Tizen). NÃO gera o .wgt: isso exige o certificado do usuário.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { incompatibleBundle, incompatibleCss } from './compat-chrome69.mjs';
import { findBlobMethods } from './compat-blob-source.mjs';

const PREVIEW_SNIPPET = `  <!-- Smart Hub Preview (exige certificado de parceiro Samsung; TARSIO_TIZEN_PREVIEW=1) -->
  <tizen:metadata key="http://samsung.com/tv/metadata/use.preview" value="bg_service"/>
  <tizen:service id="TarsioIPTV.bg_service" auto-restart="false">
    <tizen:content src="service/bg_service.js"/>
    <tizen:name>TarsioPreview</tizen:name>
    <tizen:category name="http://tizen.org/category/service"/>
  </tizen:service>
  <tizen:app-control>
    <tizen:src name="index.html" reload="disable"/>
    <tizen:operation name="http://samsung.com/appcontrol/operation/view"/>
    <tizen:uri name=""/>
  </tizen:app-control>`;

export function applySmartHubPreviewConfig(configXml, enabled) {
  if (!enabled || configXml.includes('use.preview')) return configXml;
  let snippet = PREVIEW_SNIPPET;
  if (!configXml.includes('privilege/filesystem.read')) {
    snippet = `  <tizen:privilege name="http://tizen.org/privilege/filesystem.read"/>\n${snippet}`;
  }
  if (!configXml.includes('privilege/filesystem.write')) {
    snippet = `  <tizen:privilege name="http://tizen.org/privilege/filesystem.write"/>\n${snippet}`;
  }
  return configXml.replace('</widget>', `${snippet}\n</widget>`);
}

/** O `dist` leva o mesmo núcleo gerado por `build:legacy` (o Vite só o embute se ele existir antes do build)? */
export function hasLegacyCore(root, dist) {
  const legacy = path.join(root, 'src', 'wasm-legacy', 'iptv_wasm_bg.wasm');
  if (!fs.existsSync(legacy)) return false;
  const bytes = fs.readFileSync(legacy);
  const assets = path.join(dist, 'assets');
  return fs.readdirSync(assets).some((f) => f.endsWith('.wasm') && fs.readFileSync(path.join(assets, f)).equals(bytes));
}

function main() {
  const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
  const dist = path.join(root, 'dist');
  const out = path.join(root, 'build', 'wgt');
  const withPreview = process.env.TARSIO_TIZEN_PREVIEW === '1' || process.argv.includes('--with-preview');

  if (!fs.existsSync(path.join(dist, 'index.html'))) {
    console.error('dist/ não existe: rode `npm run build` antes.');
    process.exit(1);
  }
  if (!process.argv.includes('--no-legacy') && !hasLegacyCore(root, dist)) {
    console.error('dist/ sem o núcleo legado atual (TVs anteriores ao Tizen 6.5 não abririam o app): rode `npm run build:legacy` e depois `npm run build`, nesta ordem. Só para TVs novas: `--no-legacy`.');
    process.exit(1);
  }
  // O CSS do Vite pode estar embutido em literais do bundle JS; examine ambos os tipos.
  // grid-gap é suportado no Chromium 69; gap genérico em flex só chegou no 84.
  for (const f of fs.readdirSync(path.join(dist, 'assets'))) {
    if (!/\.(css|js)$/.test(f)) continue;
    const txt = fs.readFileSync(path.join(dist, 'assets', f), 'utf8');
    const name = f.endsWith('.css') ? incompatibleCss(txt) : incompatibleBundle(txt);
    if (name) {
      console.error(`dist/assets/${f}: recurso incompatível com Chromium 69: ${name}.`);
      process.exit(1);
    }
  }
  const blobMethods = findBlobMethods(root);
  if (blobMethods.length) {
    console.error(`Métodos Blob ausentes no Chromium 69:\n${blobMethods.join('\n')}`);
    process.exit(1);
  }
  fs.rmSync(out, { recursive: true, force: true });
  fs.mkdirSync(out, { recursive: true });
  fs.cpSync(dist, out, { recursive: true });
  const rawConfig = fs.readFileSync(path.join(root, 'tizen', 'config.xml'), 'utf8');
  fs.writeFileSync(path.join(out, 'config.xml'), applySmartHubPreviewConfig(rawConfig, withPreview));
  if (withPreview) {
    fs.mkdirSync(path.join(out, 'service'), { recursive: true });
    fs.copyFileSync(path.join(root, 'tizen', 'service', 'bg_service.js'), path.join(out, 'service', 'bg_service.js'));
  }

  // file:// bloqueia <script type="module">: troca por script clássico (o bundle já é IIFE).
  const htmlPath = path.join(out, 'index.html');
  let html = fs.readFileSync(htmlPath, 'utf8');
  html = html.replace(/<script type="module" crossorigin src="([^"]+)"><\/script>/g, '<script defer src="$1"></script>');
  fs.writeFileSync(htmlPath, html);

  console.log(`Widget preparado em ${out}${withPreview ? ' (com Smart Hub Preview — exige certificado de parceiro)' : ''}\n`);
  console.log('Para gerar o .wgt (exige seu perfil de certificado Samsung criado no Certificate Manager):');
  console.log(`  tizen package -t wgt -s <perfil> -- "${out}"`);
  console.log('Para instalar: tizen install -n Tarsio.wgt -t <alvo>   (alvo: ver `sdb devices`)');
}

if (process.argv[1] && pathToFileURL(path.resolve(process.argv[1])).href === import.meta.url) {
  main();
}
