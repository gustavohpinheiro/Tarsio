// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

export interface Avatar { gallery: number; tmdb_path?: string | null }

export function moveAvatarFocus(index: number, key: string): number {
  if (key === 'left') return Math.max(0, index - 1);
  if (key === 'right') return Math.min(23, index + 1);
  if (key === 'up') return Math.max(0, index - 6);
  if (key === 'down') return Math.min(23, index + 6);
  return index;
}

export function avatarImage(avatar: Avatar, name = ''): HTMLDivElement {
  const image = document.createElement('img');
  const gallery = Math.max(0, Math.min(23, avatar.gallery));
  const fallback = 'avatars/' + ('0' + gallery).slice(-2) + '.svg';
  image.className = 'profile-avatar';
  image.alt = name;
  image.onerror = () => { image.onerror = null; image.src = fallback; };
  image.src = avatar.tmdb_path && /^\/[a-zA-Z0-9_-][a-zA-Z0-9_.-]*$/.test(avatar.tmdb_path)
    ? 'https://image.tmdb.org/t/p/w185' + avatar.tmdb_path : fallback;
  const frame = document.createElement('div');
  frame.className = 'profile-avatar-frame';
  frame.appendChild(image);
  return frame;
}
