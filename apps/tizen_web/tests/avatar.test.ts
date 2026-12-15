import { afterEach, expect, it, vi } from 'vitest';
import { avatarImage, moveAvatarFocus } from '../src/ui/avatar';
import { ModalHost } from '../src/ui/modal';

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

it('navega a grade com as setas e respeita os limites', () => {
  let focus = 0;
  for (const key of ['right', 'down', 'down', 'left', 'up']) focus = moveAvatarFocus(focus, key);
  expect(focus).toBe(6);
  expect(moveAvatarFocus(0, 'left')).toBe(0);
  expect(moveAvatarFocus(23, 'down')).toBe(23);
});

it('seleciona uma célula da grade pelas teclas do controle', () => {
  class Element {
    className = ''; textContent = ''; children: unknown[] = []; style = {}; src = ''; alt = '';
    classList = { toggle: vi.fn() };
    appendChild(child: unknown) { this.children.push(child); return child; }
    addEventListener() {} setAttribute() {} remove() {}
  }
  vi.stubGlobal('document', { createElement: () => new Element(), createTextNode: (text: string) => text });
  const root = new Element();
  const host = new ModalHost(root as unknown as HTMLElement);
  const picked = vi.fn();
  host.avatarGrid(0, picked);
  host.onKey('right'); host.onKey('down'); host.onKey('ok');
  expect(picked).toHaveBeenCalledWith(7);
  expect(host.open).toBe(false);
});
