// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it, vi } from 'vitest';

vi.mock('../src/ui/img', () => ({ lazyImg: (url: string) => ({ url }), releaseImages: () => {} }));
vi.mock('../src/ui/dom', () => ({ h: (tag: string, props: unknown, ...children: unknown[]) => ({ tag, props, children, appendChild(child: unknown) { this.children.push(child); } }) }));
import { fillCard } from '../src/ui/cards';

describe('fillCard', () => {
  it('reserva o selo de assistido aos itens vistos', () => {
    const makeCard = () => ({ textContent: '', children: [] as any[], classList: { add() {}, toggle() {} }, appendChild(child: any) { this.children.push(child); } });
    const unseen = makeCard();
    fillCard(unseen as unknown as HTMLElement, { id: '1', name: 'Filme', toggle: true }, { w: 100, imgH: 150 });
    expect(unseen.children.some((child: any) => child.props.class === 'pc-badge')).toBe(false);
    expect(unseen.children.find((child: any) => child.props.class === 'card-w').props.text).toBe('+');
    const seen = makeCard();
    fillCard(seen as unknown as HTMLElement, { id: '1', name: 'Filme', watched: true, toggle: true }, { w: 100, imgH: 150 });
    expect(seen.children.find((child: any) => child.props.class === 'pc-badge').props.text).toBe('✓');
  });

  it('mantém capa no modo leve e usa iniciais só quando falta imagem', () => {
    const makeCard = () => ({ textContent: '', children: [] as any[], classList: { add() {}, toggle() {} }, appendChild(child: any) { this.children.push(child); } });
    const card = makeCard();
    fillCard(card as unknown as HTMLElement, { id: '1', name: 'Filme', img: 'capa.jpg' }, { w: 100, imgH: 150 });
    expect(card.children[0].children[0].url).toBe('capa.jpg');
    const missing = makeCard();
    fillCard(missing as unknown as HTMLElement, { id: '2', name: 'Filme' }, { w: 100, imgH: 150 });
    expect(missing.children[0].children[0].props.text).toBe('F');
  });
});
