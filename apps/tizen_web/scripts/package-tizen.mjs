// Prepara build/wgt/ (conteúdo do widget Tizen). NÃO gera o .wgt: isso exige o certificado do usuário.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { incompatibleBundle, incompatibleCss } from './compat-chrome69.mjs';
import { findBlobMethods } from './compat-blob-source.mjs';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const dist = path.join(root, 'dist');
const out = path.join(root, 'build', 'wgt');

if (!fs.existsSync(path.join(dist, 'index.html'))) {
  console.error('dist/ não existe: rode `npm run build` antes.');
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
fs.copyFileSync(path.join(root, 'tizen', 'config.xml'), path.join(out, 'config.xml'));

// file:// bloqueia <script type="module">: troca por script clássico (o bundle já é IIFE).
const htmlPath = path.join(out, 'index.html');
let html = fs.readFileSync(htmlPath, 'utf8');
html = html.replace(/<script type="module" crossorigin src="([^"]+)"><\/script>/g, '<script defer src="$1"></script>');
fs.writeFileSync(htmlPath, html);

console.log(`Widget preparado em ${out}\n`);
console.log('Para gerar o .wgt (exige seu perfil de certificado Samsung criado no Certificate Manager):');
console.log(`  tizen package -t wgt -s <perfil> -- "${out}"`);
console.log('Para instalar: tizen install -n Tarsio.wgt -t <alvo>   (alvo: ver `sdb devices`)');
