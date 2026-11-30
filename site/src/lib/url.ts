/**
 * Prefixes an internal path with Astro's configured BASE_URL so switching
 * between GitHub Project Pages (`/domovoi/`) and a custom domain (`/`)
 * requires changing only `astro.config.mjs`.
 */
export function withBase(path: string): string {
  const base = import.meta.env.BASE_URL || '/';
  const cleanBase = base.endsWith('/') ? base.slice(0, -1) : base;
  if (!path || path === '/') {
    return `${cleanBase}/`;
  }
  const cleanPath = path.startsWith('/') ? path : `/${path}`;
  return `${cleanBase}${cleanPath}`;
}

export const REPO_URL = 'https://github.com/Leinnan/domovoi';
export const RELEASES_URL = `${REPO_URL}/releases/latest`;
export const GITHUB_BLOB_BASE = `${REPO_URL}/blob/main`;
