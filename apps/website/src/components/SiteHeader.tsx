import { useRouterState } from '@tanstack/react-router';
import { Mark } from './Mark';
import { CHANGELOG, DOCS, REPO, downloadUrl, PLATFORM_LABEL } from '../brand/links';
import { usePlatform } from '../brand/platform';

// The floating glass title bar, shared by every page. Plain DOM over the WebGL
// stage (so it stays crisp, focusable and readable by a screen reader), with a
// backdrop blur so the canvas glows through it the way the app's own floating
// panels sit over the dot field.
//
// Rendered once by the root route, so every page gets the same bar.
export function SiteHeader() {
  const platform = usePlatform();
  const path = useRouterState({ select: s => s.location.pathname });
  const current = path.startsWith('/docs')
    ? 'docs'
    : path.startsWith('/changelog')
      ? 'changelog'
      : undefined;
  return (
    <header className="site-header">
      <a className="skip-link" href="#main">
        Skip to content
      </a>
      <nav className="site-header-bar" aria-label="Main">
        <a className="site-header-brand" href="/" aria-label="Reverie home">
          <Mark size={20} className="site-header-mark" />
          <span>Reverie</span>
        </a>
        <div className="site-header-links">
          <a href={DOCS} aria-current={current === 'docs' ? 'page' : undefined}>
            Docs
          </a>
          <a href={CHANGELOG} aria-current={current === 'changelog' ? 'page' : undefined}>
            Changelog
          </a>
          <a className="site-header-github" href={REPO} aria-label="Reverie on GitHub">
            <GitHubIcon />
          </a>
          <a
            className="site-header-download"
            href={downloadUrl(platform)}
            aria-label={`Download Reverie for ${PLATFORM_LABEL[platform]}`}
          >
            Download
          </a>
        </div>
      </nav>
    </header>
  );
}

function GitHubIcon() {
  return (
    <svg width="18" height="18" viewBox="0 0 24 24" aria-hidden="true" focusable="false">
      <path
        fill="currentColor"
        d="M12 .5a11.5 11.5 0 0 0-3.64 22.41c.58.1.79-.25.79-.56v-2.17c-3.2.7-3.88-1.36-3.88-1.36-.52-1.33-1.28-1.69-1.28-1.69-1.05-.72.08-.7.08-.7 1.16.08 1.77 1.19 1.77 1.19 1.03 1.77 2.71 1.26 3.37.96.1-.75.4-1.26.73-1.55-2.55-.29-5.24-1.28-5.24-5.69 0-1.26.45-2.28 1.19-3.09-.12-.29-.52-1.46.11-3.05 0 0 .97-.31 3.17 1.18a11 11 0 0 1 5.77 0c2.2-1.49 3.17-1.18 3.17-1.18.63 1.59.23 2.76.11 3.05.74.81 1.19 1.83 1.19 3.09 0 4.42-2.69 5.39-5.26 5.68.41.36.78 1.06.78 2.14v3.17c0 .31.21.67.8.56A11.5 11.5 0 0 0 12 .5Z"
      />
    </svg>
  );
}
