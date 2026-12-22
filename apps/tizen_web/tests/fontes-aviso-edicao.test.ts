// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it } from 'vitest';
import { applyEdit, editFields, maskUrl } from '../src/core/source-edit';
import { AltOfferGate, isReachabilityFailure } from '../src/core/source-gate';
import type { SourceRecord } from '../src/types';

const xtream: SourceRecord = { id: 'x1', name: 'Painel', kind: 'xtream', url: 'http://p.invalid:8080', username: 'ana', secret_ref: 'src:x1', user_agent: null, refresh_hours: 12 };
const m3u: SourceRecord = { id: 'm1', name: 'Lista', kind: 'm3u_url', url: 'http://l.invalid/a.m3u', username: null, secret_ref: null, user_agent: 'UA/1', refresh_hours: 1 };
const file: SourceRecord = { id: 'f1', name: 'Arquivo', kind: 'm3u_file', url: 'a.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: 1 };

describe('aviso de servidor alternativo ao falhar a atualização', () => {
  it('avisa uma vez por fonte e só de novo depois de um sucesso', () => {
    const gate = new AltOfferGate();
    expect(gate.failed('a', true, false, 'timeout')).toBe(true);
    expect(gate.failed('a', true, false, 'timeout')).toBe(false); // tentativa seguinte: sem repetir
    expect(gate.failed('b', true, false, 'dns')).toBe(true); // outra fonte tem o seu aviso
    gate.ok('a'); // atualização deu certo (inclusive por servidor alternativo funcionando)
    expect(gate.failed('a', true, false, 'forbidden')).toBe(true);
    gate.failed('c', true, false, 'network');
    gate.forget('c'); // fonte removida
    expect(gate.failed('c', true, false, 'network')).toBe(true);
  });
  it('só avisa para falha de alcance do provedor e com internet', () => {
    for (const code of ['dns', 'timeout', 'network', 'forbidden', 'provider_down', 'server_closed']) expect(isReachabilityFailure(code)).toBe(true);
    for (const code of ['auth', 'account_expired', 'account_disabled', 'playlist_invalid', 'offline', 'unknown', 'rate_limited', 'removed', null]) {
      expect(isReachabilityFailure(code)).toBe(false);
      expect(new AltOfferGate().failed('a', true, false, code)).toBe(false);
    }
    const gate = new AltOfferGate();
    expect(gate.failed('a', true, false, 'timeout', false)).toBe(false); // TV sem internet
    expect(gate.failed('a', true, false, 'timeout', true)).toBe(true); // e não gastou o aviso
  });
  it('sucesso nunca avisa; lista desligada e tela ocupada não avisam nem gastam o aviso', () => {
    const gate = new AltOfferGate();
    gate.ok('a');
    expect(gate.failed('a', false, false, 'timeout')).toBe(false);
    expect(gate.failed('a', true, true, 'timeout')).toBe(false);
    expect(gate.failed('a', true, false, 'timeout')).toBe(true);
  });
});

describe('editar a lista cadastrada', () => {
  it('abre preenchida e nunca põe a senha no formulário', () => {
    const fields = editFields(xtream, true, 'alt.invalid:8080');
    const get = (k: string) => fields.find((f) => f.key === k)!;
    expect(get('name').value).toBe('Painel');
    expect(get('url').value).toBe('http://p.invalid:8080');
    expect(get('user').value).toBe('ana');
    expect(get('hours').value).toBe('12');
    expect(get('alt').value).toBe('alt.invalid:8080');
    expect(get('pass').type).toBe('password');
    expect(get('pass').value).toBeUndefined();
    expect(get('pass').required).toBe(false);
    expect(get('pass').labelKey).toBe('form.pass_keep');
    expect(JSON.stringify(fields)).not.toContain('segredo');
    expect(editFields(xtream, false, undefined).find((f) => f.key === 'pass')!.required).toBe(true);
    expect(editFields(m3u, false, undefined).map((f) => f.key)).toEqual(['name', 'url', 'ua', 'hours', 'alt']);
    expect(editFields(file, false, undefined).map((f) => f.key)).toEqual(['name', 'hours']);
  });

  it('senha em branco mantém a guardada; digitada troca', () => {
    const values = { name: 'Novo', url: 'http://n.invalid:80/', user: 'ana', pass: '', hours: '24', alt: '' };
    const keep = applyEdit(xtream, values, { 'src:x1': 'segredo' });
    if ('error' in keep) throw new Error(keep.error);
    expect(keep.secrets['src:x1']).toBe('segredo');
    expect(keep.next).toMatchObject({ id: 'x1', name: 'Novo', url: 'http://n.invalid:80', username: 'ana', refresh_hours: 24, secret_ref: 'src:x1' });
    expect(keep.alt).toBeNull();
    const swap = applyEdit(xtream, { ...values, pass: 'outra' }, { 'src:x1': 'segredo' });
    if ('error' in swap) throw new Error(swap.error);
    expect(swap.secrets['src:x1']).toBe('outra');
  });

  it('valida URL, intervalo e servidor alternativo; sem senha guardada exige uma', () => {
    const ok = { name: 'L', url: 'http://l.invalid/a.m3u', ua: '', hours: '1', alt: '' };
    expect(applyEdit(m3u, { ...ok, url: 'ftp://x' }, {})).toEqual({ error: 'form.required' });
    expect(applyEdit(m3u, { ...ok, hours: '7' }, {})).toEqual({ error: 'set.refresh_invalid' });
    expect(applyEdit(m3u, { ...ok, hours: '' }, {})).toEqual({ error: 'set.refresh_invalid' }); // vazio nunca vira 0
    expect(applyEdit(m3u, { ...ok, alt: 'a b:80' }, {})).toEqual({ error: 'set.alt_bad' });
    expect(applyEdit(xtream, { name: 'P', url: 'http://p.invalid', user: 'ana', pass: '', hours: '12', alt: '' }, {})).toEqual({ error: 'form.required' });
    const r = applyEdit(m3u, { ...ok, alt: 'cdn.invalid:8080' }, {});
    if ('error' in r) throw new Error(r.error);
    expect(r.alt).toBe('cdn.invalid:8080');
    expect(r.next.user_agent).toBeNull();
    // intervalo antigo fora da lista continua aceito se não mudou
    expect('error' in applyEdit({ ...m3u, refresh_hours: 3 }, { ...ok, hours: '3' }, {})).toBe(false);
    const f = applyEdit(file, { name: 'Novo nome', hours: '6' }, {});
    if ('error' in f) throw new Error(f.error);
    expect(f.alt).toBeUndefined();
    expect(f.next.url).toBe('a.m3u');
  });
});

describe('segredos na edição', () => {
  const guia: SourceRecord = { ...m3u, url: 'http://l.invalid/get.php?username=ana&password=SEGREDO&type=m3u' };
  it('a URL mostrada mascara senha, user:senha@ e caminho Xtream', () => {
    expect(maskUrl('http://l.invalid/get.php?username=ana&password=SEGREDO&type=m3u')).toBe('http://l.invalid/get.php?username=ana&password=***&type=m3u');
    expect(maskUrl('http://l.invalid/a?PASS=x&token=y')).toBe('http://l.invalid/a?PASS=***&token=***');
    expect(maskUrl('http://ana:SEGREDO@l.invalid/a.m3u')).toBe('http://ana:***@l.invalid/a.m3u');
    expect(maskUrl('http://l.invalid:80/live/ana/SEGREDO/12.ts')).toBe('http://l.invalid:80/live/ana/***/12.ts');
    expect(maskUrl('http://l.invalid/a.m3u')).toBe('http://l.invalid/a.m3u');
    const fields = editFields(guia, false, undefined);
    expect(JSON.stringify(fields)).not.toContain('SEGREDO');
  });
  it('texto não alterado mantém a URL guardada; parcial com *** é recusado; trocada vale', () => {
    const base = { name: 'L', ua: '', hours: '1', alt: '' };
    const same = applyEdit(guia, { ...base, url: maskUrl(guia.url) }, {});
    if ('error' in same) throw new Error(same.error);
    expect(same.next.url).toBe(guia.url);
    expect(applyEdit(guia, { ...base, url: 'http://outro.invalid/get.php?password=***' }, {})).toEqual({ error: 'set.url_masked' });
    const novo = applyEdit(guia, { ...base, url: 'http://outro.invalid/get.php?username=ana&password=NOVA' }, {});
    if ('error' in novo) throw new Error(novo.error);
    expect(novo.next.url).toContain('NOVA');
  });
  it('trocar o usuário exige senha; trocar só o host mantém a senha guardada', () => {
    const v = { name: 'P', url: 'http://p.invalid:8080', user: 'ana', pass: '', hours: '12', alt: '' };
    const host = applyEdit(xtream, { ...v, url: 'http://novo-dns.invalid:8080' }, { 'src:x1': 'segredo' });
    if ('error' in host) throw new Error(host.error);
    expect(host.secrets['src:x1']).toBe('segredo');
    expect(host.next.url).toBe('http://novo-dns.invalid:8080');
    expect(applyEdit(xtream, { ...v, user: 'bia' }, { 'src:x1': 'segredo' })).toEqual({ error: 'set.pass_needed' });
    const ok = applyEdit(xtream, { ...v, user: 'bia', pass: 'nova' }, { 'src:x1': 'segredo' });
    if ('error' in ok) throw new Error(ok.error);
    expect(ok.secrets['src:x1']).toBe('nova');
  });
});
