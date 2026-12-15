import { describe, expect, it, vi } from 'vitest';

vi.mock('../src/ui/img', () => ({ lazyImg: (url: string) => ({ url }), releaseImages: () => {} }));
vi.mock('../src/ui/dom', () => ({ h: (tag: string, props: unknown, ...children: unknown[]) => ({ tag, props, children, appendChild(child: unknown) { this.children.push(child); } }) }));
import { fillCard } from '../src/ui/cards';

describe('fillCard', () => {
  it('mantém capa no modo leve e usa iniciais só quando falta imagem', () => {
    const makeCard = () => ({ textContent: '', children: [] as any[], classList: { add() {}, toggle() {} }, appendChild(child: any) { this.children.push(child); } });
    const card = makeCard();
    fillCard(card as unknown as HTMLElement, { id: '1', name: 'Filme', img: 'capa.jpg' }, { w: 100, imgH: 150, light: true });
    expect(card.children[0].children[0].url).toBe('capa.jpg');
    const missing = makeCard();
    fillCard(missing as unknown as HTMLElement, { id: '2', name: 'Filme' }, { w: 100, imgH: 150, light: true });
    expect(missing.children[0].children[0].props.text).toBe('F');
  });
});
