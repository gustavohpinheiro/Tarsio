// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Smart Hub Preview (Samsung Tizen, modelos 2016–2021 / Tizen 2.4–6.0).
 *
 * Implementa a montagem do JSON oficial da Samsung (`sections` + `tiles`) para "Continuar assistindo"
 * e o transporte para o `bg_service` (`webapis.preview.setPreviewData`), além da leitura de deep link
 * via `appcontrol` (`PAYLOAD`).
 *
 * RESTRIÇÃO DE CERTIFICADO / HARDWARE:
 *  - Personal Preview (`use.preview=bg_service` + `<tizen:service>`) exige certificado de PARCEIRO
 *    Samsung e validação em TV física (sem certificado de parceiro o Tizen recusa `<tizen:service>`).
 *  - Por isso a opção `Prefs.smartHubPreview` fica DESLIGADA por padrão (`false`) e o empacotamento
 *    padrão (`package:tizen`) NÃO inclui `<tizen:service>` no `config.xml` (habilitável só com
 *    `TARSIO_TIZEN_PREVIEW=1`).
 */

import type { ResumeEntry } from './resume';
import type { Item } from '../types';

export const SMART_HUB_MAX_TILES = 12;
export const SMART_HUB_MIN_INTERVAL_MS = 10 * 60_000;

export interface SmartHubTile {
  title: string;
  subtitle?: string;
  image_url: string;
  image_ratio: '16by9' | '4by3' | '1by1' | '2by3';
  action_data: string;
  is_playable: boolean;
  position: number;
}

export interface SmartHubSection {
  title: string;
  position: number;
  tiles: SmartHubTile[];
}

export interface SmartHubPreviewPayload {
  sections: SmartHubSection[];
}

export interface SmartHubPolicyInput {
  enabled: boolean;
  authPending: boolean;
  activeProfileHasPin: boolean;
  anonymous: boolean;
  showImages: boolean;
  profileId?: string;
  child?: boolean;
  accessKey?: string;
}

export interface SmartHubBuildInput {
  policy: SmartHubPolicyInput;
  sectionTitle: string;
  entries: ResumeEntry[];
  resolveItem: (id: string) => Item | null;
  canAccessResume: (id: string, seriesId: string) => boolean;
  lockedVodCategories: Set<string>;
  lockedSeriesCategories: Set<string>;
}

export interface SmartHubActionData {
  kind: 'vod' | 'episode';
  id: string;
  seriesId?: string;
}

export function canPublishSmartHubPreview(p: SmartHubPolicyInput): boolean {
  return p.enabled && !p.authPending && !p.activeProfileHasPin && !p.anonymous;
}

export function isValidPreviewImageUrl(url: string | null | undefined): url is string {
  return typeof url === 'string' && /^https?:\/\//i.test(url.trim());
}

/**
 * Monta o JSON de Smart Hub Preview respeitando perfil infantil, PIN, categorias bloqueadas e modo anônimo.
 * Nunca faz chamadas de rede: usa apenas URLs de imagem já conhecidas no catálogo/histórico.
 */
export function buildSmartHubPreviewPayload(input: SmartHubBuildInput): SmartHubPreviewPayload {
  if (!canPublishSmartHubPreview(input.policy)) return { sections: [] };

  const tiles: SmartHubTile[] = [];
  for (const entry of input.entries) {
    if (tiles.length >= SMART_HUB_MAX_TILES) break;
    const seriesId = entry.seriesId ?? '';
    if (!input.canAccessResume(entry.id, seriesId)) continue;

    const item = input.resolveItem(entry.id);
    if (!item) continue;

    if (entry.kind === 'vod') {
      if (item.cat && input.lockedVodCategories.has(item.cat)) continue;
    } else if (entry.kind === 'episode') {
      const parent = seriesId ? input.resolveItem(seriesId) : null;
      if (seriesId && !parent) continue;
      if (parent?.cat && input.lockedSeriesCategories.has(parent.cat)) continue;
      if (item.cat && input.lockedSeriesCategories.has(item.cat)) continue;
    } else {
      continue;
    }

    const rawImg = input.policy.showImages ? (item.cover || item.logo || entry.img || null) : null;
    if (!isValidPreviewImageUrl(rawImg)) continue;

    const isEp = entry.kind === 'episode';
    const title = isEp && entry.series ? entry.series : item.name || entry.name;
    const tag = entry.season && entry.number ? `S${entry.season}E${entry.number}` : '';
    const subtitle = isEp ? [tag, entry.name].filter(Boolean).join(' · ') || undefined : undefined;

    const action: SmartHubActionData = {
      kind: entry.kind,
      id: entry.id,
      ...(seriesId ? { seriesId } : {}),
    };

    tiles.push({
      title,
      ...(subtitle ? { subtitle } : {}),
      image_url: rawImg.trim(),
      image_ratio: '2by3',
      action_data: JSON.stringify(action),
      is_playable: true,
      position: tiles.length + 1,
    });
  }

  if (tiles.length === 0) return { sections: [] };
  return {
    sections: [
      {
        title: input.sectionTitle,
        position: 1,
        tiles,
      },
    ],
  };
}

export function parseSmartHubActionData(raw: string | null | undefined): SmartHubActionData | null {
  if (!raw || typeof raw !== 'string') return null;
  try {
    const parsed = JSON.parse(raw) as Partial<SmartHubActionData>;
    if (!parsed || typeof parsed !== 'object') return null;
    if (parsed.kind !== 'vod' && parsed.kind !== 'episode') return null;
    if (typeof parsed.id !== 'string' || !parsed.id) return null;
    if (parsed.seriesId !== undefined && typeof parsed.seriesId !== 'string') return null;
    return {
      kind: parsed.kind,
      id: parsed.id,
      ...(parsed.seriesId ? { seriesId: parsed.seriesId } : {}),
    };
  } catch {
    return null;
  }
}

export interface SmartHubTransport {
  publish(json: string, clearImmediate: boolean): void;
}

interface TizenAppControlItem {
  key: string;
  value: string[];
}

interface TizenRuntimeWindow {
  tizen?: {
    application?: {
      getCurrentApplication?: () => {
        appInfo?: { packageId?: string };
        getRequestedAppControl?: () => { appControl?: { data?: TizenAppControlItem[] } } | null;
      };
      launchAppControl?: (
        appControl: unknown,
        id: string,
        onSuccess?: () => void,
        onError?: () => void,
      ) => void;
    };
    ApplicationControl?: new (operation: string, uri?: string | null, mime?: string | null, category?: string | null, data?: unknown[]) => unknown;
    ApplicationControlData?: new (key: string, value: string[]) => unknown;
    filesystem?: {
      resolve?: (
        location: string,
        onSuccess: (dir: {
          resolve: (name: string) => { openStream: (mode: string, onOk: (fs: { write: (s: string) => void; close: () => void }) => void, onErr?: () => void, enc?: string) => void };
          createFile: (name: string) => { openStream: (mode: string, onOk: (fs: { write: (s: string) => void; close: () => void }) => void, onErr?: () => void, enc?: string) => void };
        }) => void,
        onError?: () => void,
        mode?: string,
      ) => void;
    };
  };
}

/** Lê `PAYLOAD` de `appcontrol` no Tizen quando o usuário toca em um tile do Smart Hub Preview. */
export function readTizenAppControlPayload(): string | null {
  try {
    const w = typeof window !== 'undefined' ? (window as unknown as TizenRuntimeWindow) : undefined;
    const req = w?.tizen?.application?.getCurrentApplication?.()?.getRequestedAppControl?.();
    const data = req?.appControl?.data;
    if (!Array.isArray(data)) return null;
    for (let i = 0; i < data.length; i++) {
      if (data[i]?.key === 'PAYLOAD' && Array.isArray(data[i].value) && data[i].value.length > 0) {
        return data[i].value[0] ?? null;
      }
    }
    return null;
  } catch {
    return null;
  }
}

export class TizenSmartHubTransport implements SmartHubTransport {
  publish(json: string, _clearImmediate: boolean): void {
    try {
      const w = typeof window !== 'undefined' ? (window as unknown as TizenRuntimeWindow) : undefined;
      const tizen = w?.tizen;
      if (!tizen) return;

      const writeFile = (target: { openStream: (mode: string, onOk: (fs: { write: (s: string) => void; close: () => void }) => void, onErr?: () => void, enc?: string) => void }) => {
        target.openStream('w', (fs) => {
          try { fs.write(json); } finally { fs.close(); }
        }, () => {}, 'UTF-8');
      };

      tizen.filesystem?.resolve?.('wgt-private', (dir) => {
        try {
          writeFile(dir.resolve('smart_hub_preview.json'));
        } catch {
          try { writeFile(dir.createFile('smart_hub_preview.json')); } catch { /* sem escrita */ }
        }
      }, () => {}, 'rw');

      const pkgId = tizen.application?.getCurrentApplication?.()?.appInfo?.packageId;
      if (pkgId && tizen.ApplicationControl && tizen.ApplicationControlData && tizen.application?.launchAppControl) {
        const ctrl = new tizen.ApplicationControl(
          'http://tizen.org/appcontrol/operation/default',
          null,
          null,
          null,
          [new tizen.ApplicationControlData('PAYLOAD', [json])],
        );
        tizen.application.launchAppControl(ctrl, pkgId + '.bg_service', () => {}, () => {});
      }
    } catch {
      /* sem API Tizen / sem privilégio de parceiro */
    }
  }
}

/**
 * Controlador incremental: respeita intervalo de 10 min da Samsung apenas para acréscimos e reordenações;
 * troca de perfil, mudança de acesso ou remoção de qualquer tile publica na hora.
 */
export class SmartHubPreviewController {
  private lastJson = '';
  private lastSentAt = 0;
  private lastTileIds: Set<string> | null = null;
  private lastProfileId: string | undefined = undefined;
  private lastAccessKey: string | undefined = undefined;

  constructor(
    private readonly transport: SmartHubTransport,
    private readonly nowMs: () => number = () => Date.now(),
  ) {}

  sync(input: SmartHubBuildInput, opts?: { immediate?: boolean }): boolean {
    const payload = buildSmartHubPreviewPayload(input);
    const json = JSON.stringify(payload);
    const empty = payload.sections.length === 0;
    const p = input.policy;
    const nextTileIds = new Set<string>();
    for (let si = 0; si < payload.sections.length; si++) {
      const tiles = payload.sections[si].tiles;
      for (let ti = 0; ti < tiles.length; ti++) nextTileIds.add(tiles[ti].action_data);
    }
    const accessKey = [
      p.enabled,
      p.authPending,
      p.activeProfileHasPin,
      p.anonymous,
      p.showImages,
      p.child ?? '',
      p.accessKey ?? '',
    ].join('|');

    if (json === this.lastJson) {
      this.lastProfileId = p.profileId;
      this.lastAccessKey = accessKey;
      return false;
    }

    let removedTile = false;
    if (this.lastTileIds !== null) {
      this.lastTileIds.forEach((id) => {
        if (!nextTileIds.has(id)) removedTile = true;
      });
    }
    const profileChanged = this.lastProfileId !== undefined && p.profileId !== this.lastProfileId;
    const accessChanged = this.lastAccessKey !== undefined && accessKey !== this.lastAccessKey;
    const immediate = empty || removedTile || profileChanged || accessChanged || opts?.immediate === true;

    const now = this.nowMs();
    if (!immediate && this.lastSentAt > 0 && now - this.lastSentAt < SMART_HUB_MIN_INTERVAL_MS) {
      return false;
    }
    this.lastJson = json;
    this.lastSentAt = now;
    this.lastTileIds = nextTileIds;
    this.lastProfileId = p.profileId;
    this.lastAccessKey = accessKey;
    this.transport.publish(json, empty || removedTile || profileChanged || accessChanged);
    return true;
  }

  reset(): void {
    this.lastJson = '';
    this.lastSentAt = 0;
    this.lastTileIds = null;
    this.lastProfileId = undefined;
    this.lastAccessKey = undefined;
  }
}
