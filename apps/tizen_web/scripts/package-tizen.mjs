// Prepara build/wgt/ (conteúdo do widget Tizen). NÃO gera o .wgt: isso exige o certificado do usuário.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const dist = path.join(root, 'dist');
const out = path.join(root, 'build', 'wgt');

if (!fs.existsSync(path.join(dist, 'index.html'))) {
  console.error('dist/ não existe: rode `npm run build` antes.');
  process.exit(1);
}
// Trava: propriedades CSS que os Chromium das TVs (56-85) não entendem e o minificador pode gerar.
// `inset` (Chromium 87) deixava o player com tamanho zero na Tizen 6.5.
for (const f of fs.readdirSync(path.join(dist, 'assets'))) {
  if (!/\.(css|js)$/.test(f)) continue;
  const txt = fs.readFileSync(path.join(dist, 'assets', f), 'utf8');
  const bad = /[{;]\s*(inset|aspect-ratio)\s*:/.exec(txt);
  if (bad) {
    console.error(`dist/assets/${f}: CSS com \`${bad[1]}\`, que as TVs não suportam (confira build.cssTarget).`);
    process.exit(1);
  }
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
