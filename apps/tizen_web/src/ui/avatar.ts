export interface Avatar { gallery: number; tmdb_path?: string | null }

export function avatarImage(avatar: Avatar, name = ''): HTMLImageElement {
  const image = document.createElement('img');
  const gallery = Math.max(0, Math.min(23, avatar.gallery));
  const fallback = 'avatars/' + ('0' + gallery).slice(-2) + '.svg';
  image.className = 'profile-avatar';
  image.alt = name;
  image.onerror = () => { image.onerror = null; image.src = fallback; };
  image.src = avatar.tmdb_path && /^\/[a-zA-Z0-9_-][a-zA-Z0-9_.-]*$/.test(avatar.tmdb_path)
    ? 'https://image.tmdb.org/t/p/w185' + avatar.tmdb_path : fallback;
  return image;
}
