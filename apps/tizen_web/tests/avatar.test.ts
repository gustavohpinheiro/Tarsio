import { afterEach, expect, it, vi } from 'vitest';
import { avatarImage } from '../src/ui/avatar';

afterEach(() => vi.unstubAllGlobals());

it('troca foto indisponível pelo avatar local', () => {
  const image = { className: '', alt: '', src: '', onerror: null as null | (() => void) };
  vi.stubGlobal('document', { createElement: () => image });
  avatarImage({ gallery: 7, tmdb_path: '/foto.jpg' });
  expect(image.src).toBe('https://image.tmdb.org/t/p/w185/foto.jpg');
  image.onerror!();
  expect(image.src).toBe('avatars/07.svg');
  expect(image.onerror).toBeNull();
});
