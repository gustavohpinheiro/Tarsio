// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

export const forbidden = [
  ['propriedade CSS', /[{;]\s*(?:inset(?:-block|-inline)?(?:-start|-end)?|aspect-ratio|backdrop-filter|gap|row-gap|column-gap)\s*:/],
  ['função CSS', /(?:^|[;{])\s*[-\w]+\s*:[^;{}]*(?<![.\w])(?:clamp|min|max)\s*\(/],
  ['seletor CSS', /:focus-visible\b|(?<![\w$\]\)]):(?:is|where)\s*\(/],
  ['Object.fromEntries', /\bObject\s*\.\s*fromEntries\b/],
  ['String.matchAll', /\.\s*matchAll\s*\(/],
  ['globalThis', /\bglobalThis\b/],
  ['Promise.allSettled', /\bPromise\s*\.\s*allSettled\b/],
  ['queueMicrotask', /\bqueueMicrotask\b/],
  ['Array.at', /\b(?:Array|String)\s*\.\s*prototype\s*\.\s*at\b|\[[^\]\n]*\]\s*\.\s*at\s*\(/],
  ['structuredClone', /\bstructuredClone\b/],
  ['String.replaceAll', /\.\s*replaceAll\s*\(/],
  ['método de Blob', /\b(?:Blob|File)\s*\.\s*prototype\s*\.\s*(?:arrayBuffer|text|stream)\b|\b(?:blob|file)\s*\.\s*(?:arrayBuffer|text|stream)\s*\(|\.slice\([^;{}]{0,160}\)\s*\.\s*(?:arrayBuffer|text|stream)\s*\(/i],
];

export function incompatible(text) {
  const match = forbidden.find(([, pattern]) => pattern.test(text));
  return match ? match[0] : null;
}

/** Examina seletores com contexto inequívoco de CSS, inclusive dentro do bundle do Vite. */
export function incompatibleCss(text) {
  // Chromium 69 desenha outline retangular, mesmo com border-radius.
  const css = text.replace(/\/\*[\s\S]*?\*\//g, '');
  const focusRule = /([^{}]+)\{([^{}]*)\}/g;
  let rule;
  while ((rule = focusRule.exec(css))) {
    if (!/(?::focus(?![\w-])|\.(?:focused|focus)(?![\w-]))/i.test(rule[1])) continue;
    // Pseudo-elementos não são pintados em algumas TVs Tizen 5.5.
    if (/::?(?:before|after)\b/i.test(rule[1])) return 'pseudo-elemento de foco';
    for (const declaration of rule[2].split(';')) {
      const shadow = /^\s*box-shadow\s*:\s*(.*?)\s*$/i.exec(declaration);
      if (shadow && !/^(?:none|0)(?:\s*!important)?$/i.test(shadow[1])) return 'box-shadow de foco';
      const outline = /^\s*outline(?:-color)?\s*:\s*(.*?)\s*$/i.exec(declaration);
      if (outline && !/^(?:none|0|transparent)(?:\s*!important)?$/i.test(outline[1])) return 'outline de foco';
    }
  }
  return incompatible(text) || (/:(?:is|where)\s*\(/.test(text) ? 'seletor CSS' : null);
}

export function incompatibleBundle(text) {
  // Evita `gap` em objetos de estilo JavaScript, inclusive depois da minificação.
  if (/["']?style["']?\s*:\s*\{\s*(?:[^{}]{0,500},\s*)?["']?(?:gap|rowGap|columnGap)["']?\s*:/.test(text)) return 'propriedade CSS';
  // Sintaxe de objeto JS pode parecer uma declaração CSS; cheque CSS só nos literais do Vite.
  const jsMatch = forbidden.find(([name, pattern]) => !name.endsWith(' CSS') && pattern.test(text));
  if (jsMatch) return jsMatch[0];
  const css = /`([^`]*\/\*\$vite\$:\d+\*\/)`/g;
  let match;
  while ((match = css.exec(text))) {
    const found = incompatibleCss(match[1]);
    if (found) return found;
  }
  return null;
}
