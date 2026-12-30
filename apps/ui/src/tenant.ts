/**
 * Tenant awareness for the browser bundle.
 *
 * The same bundle is served two ways: at the main instance on `/`, and at a
 * hosted demo tenant on `/t/<slug>/`. The shell is identical, but everything
 * that identifies "which hospital am I talking to" has to follow the URL:
 *
 *  - API calls are prefixed with `/t/<slug>` so they reach the tenant's own
 *    router, its own database and its own session cookie;
 *  - localStorage keys are suffixed with the slug so two hospitals signed into
 *    one browser keep separate CSRF tokens, language choices and saved views.
 *
 * On the main instance `tenantSlug` is null and every helper is the identity,
 * which keeps the shipped single-hospital behaviour byte-for-byte unchanged.
 */

const match = window.location.pathname.match(/^\/t\/([^/]+)/);

/** The slug of the hosted demo tenant, or null on the main instance. */
export const tenantSlug: string | null = match ? decodeURIComponent(match[1]) : null;

/** The URL prefix of the current tenant, or the empty string. */
export const tenantPrefix: string | null = tenantSlug ? `/t/${tenantSlug}` : null;

/**
 * Prefix an absolute API path for the current tenant.
 *
 * Only the paths that belong to the application are prefixed; anything else
 * (a public asset, an external URL) is returned untouched.
 */
export function apiPath(path: string): string {
  if (!tenantPrefix) return path;
  if (
    path.startsWith('/api') ||
    path.startsWith('/ws') ||
    path.startsWith('/health')
  ) {
    return tenantPrefix + path;
  }
  return path;
}

/**
 * Namespace a localStorage key per tenant.
 *
 * Two hospitals on one browser must not share a CSRF token or a language
 * choice: the token is tied to one tenant's session cookie, and a ward that
 * switches language for one demo should not change the other's.
 */
export function storageKey(base: string): string {
  return tenantSlug ? `${base}.${tenantSlug}` : base;
}
