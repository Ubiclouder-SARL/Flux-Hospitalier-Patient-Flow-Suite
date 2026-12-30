/**
 * The reassurance strip: who built this, and where.
 *
 * A demo request asks a hospital for a professional email address; the strip
 * answers the question the form cannot — that a real Luxembourg publisher
 * stands behind the software, with the source readable on GitHub. The
 * « Made in Luxembourg » mark is the official label logo, linked to the
 * label's own directory, so the claim is checkable rather than decorative.
 *
 * Every external link opens in a new tab with `noopener noreferrer`: the
 * referral is not a navigation, and the opened page must not learn where it
 * came from or hold a handle on this window.
 */
export function TrustStrip({ compact = false }: { compact?: boolean }) {
  return (
    <div className={`trust-strip${compact ? ' compact' : ''}`}>
      <a
        href="https://www.made-in-luxembourg.lu/"
        target="_blank"
        rel="noopener noreferrer"
        title="Marque « Made in Luxembourg »"
      >
        <img src="/made-in-luxembourg.svg" alt="Made in Luxembourg" />
      </a>
      <span className="trust-sep" aria-hidden="true">
        ·
      </span>
      <a href="https://www.ubiclouder.com/" target="_blank" rel="noopener noreferrer">
        Ubiclouder
      </a>
      <span className="trust-sep" aria-hidden="true">
        ·
      </span>
      <a
        href="https://github.com/Ubiclouder-SARL/Flux-Hospitalier-Patient-Flow-Suite"
        target="_blank"
        rel="noopener noreferrer"
      >
        GitHub
      </a>
    </div>
  );
}
