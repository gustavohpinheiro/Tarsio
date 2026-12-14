export const forbidden = [
  ['propriedade CSS', /[{;]\s*(?:inset(?:-block|-inline)?(?:-start|-end)?|aspect-ratio|backdrop-filter|gap|row-gap|column-gap)\s*:/],
  ['função CSS', /(?:^|[;{])\s*[-\w]+\s*:[^;{}]*(?<![.\w])(?:clamp|min|max)\s*\(/],
  ['seletor CSS', /:focus-visible\b|:(?:is|where)\s*\(/],
  ['Object.fromEntries', /\bObject\s*\.\s*fromEntries\b/],
  ['String.matchAll', /\.\s*matchAll\s*\(/],
  ['globalThis', /\bglobalThis\b/],
  ['Promise.allSettled', /\bPromise\s*\.\s*allSettled\b/],
  ['queueMicrotask', /\bqueueMicrotask\b/],
  ['Array.at', /\.\s*at\s*\(/],
  ['structuredClone', /\bstructuredClone\b/],
  ['String.replaceAll', /\.\s*replaceAll\s*\(/],
];

export function incompatible(text) {
  const match = forbidden.find(([, pattern]) => pattern.test(text));
  return match ? match[0] : null;
}
