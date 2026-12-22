// The real HTML page.
//
// The visible site is a WebGL canvas, and a canvas is opaque to everything that
// isn't a GPU: crawlers, screen readers, and any browser without WebGL2 get
// pixels they cannot read. So this component renders the same page as ordinary
// semantic markup, prerendered into the static HTML.
//
// It is NOT a hidden "SEO layer". Nothing here is clipped to a pixel or pushed
// off-screen; those are the patterns Google's spam policy names as hidden-text
// abuse, and text a crawler judges invisible gets discounted anyway. Instead
// this is the page's baseline state: with no JavaScript, or no WebGL2, this is
// what loads and it is a complete, readable, styled site. The canvas is an
// enhancement layered on top of it, and only then does CSS (html.canvas-on)
// take this out of flow so the fixed canvas can cover it.
//
// It stays in the accessibility tree either way, because the canvas offers a
// screen reader nothing at all.

import {
  HERO,
  SECTION_COPY,
  SECTION_ORDER,
  SECTION_DETAIL,
  FAQ,
  FAQ_SECTION,
} from '../content/page';
import {
  CHANGELOG,
  DOCS,
  MOBILE_DOCS,
  REPO,
  downloadLabel,
  downloadUrl,
  PLATFORM_LABEL,
} from '../brand/links';
import { otherPlatform, usePlatform } from '../brand/platform';
import { DESCRIPTION } from '../brand/site';
import { Mark } from './Mark';

export function Fallback() {
  const platform = usePlatform();
  const other = otherPlatform(platform);
  return (
    <div className="fb" id="fallback">
      {/* The site header (components/SiteHeader) is rendered by the route,
          above both this page and the canvas, so it is not repeated here. */}
      <main className="fb-main" id="main">
        <section className="fb-hero">
          <Mark size={44} />
          <h1>{HERO.headingFlat}</h1>
          <p className="fb-lede">{HERO.body}</p>
          <p className="fb-sub">{DESCRIPTION}</p>
          <div className="fb-cta">
            <a className="fb-btn fb-btn-primary" href={downloadUrl(platform)}>
              {downloadLabel(platform)}
            </a>
            <a className="fb-btn" href={DOCS}>
              Read the docs
            </a>
          </div>
          <p className="fb-note">
            Also available for <a href={downloadUrl(other)}>{PLATFORM_LABEL[other]}</a>. Free, and
            no account needed.
          </p>
        </section>

        {SECTION_ORDER.map(key => {
          const copy = SECTION_COPY[key];
          const detail = SECTION_DETAIL[key];
          return (
            <section className="fb-section" id={copy.id} key={copy.id}>
              <h2>{copy.heading}</h2>
              {copy.body ? <p>{copy.body}</p> : null}
              {detail ? (
                <ul className="fb-detail">
                  {detail.map(d => (
                    <li key={d}>{d}</li>
                  ))}
                </ul>
              ) : null}
            </section>
          );
        })}

        <section className="fb-section fb-faq" id="faq">
          <h2>{FAQ_SECTION.heading}</h2>
          {/* Plain headings and paragraphs, not a <details> accordion: the
              answers must be readable without interaction to back the FAQPage
              structured data honestly. */}
          <div className="fb-qa">
            {FAQ.map(f => (
              <div key={f.q}>
                <h3>{f.q}</h3>
                <p>{f.a}</p>
              </div>
            ))}
          </div>
        </section>

        <section className="fb-section fb-close" id="close">
          <h2>{SECTION_COPY.close.heading}</h2>
          <p>{SECTION_COPY.close.body}</p>
          <div className="fb-cta">
            <a className="fb-btn fb-btn-primary" href={downloadUrl(platform)}>
              {downloadLabel(platform)}
            </a>
            <a className="fb-btn" href={downloadUrl(other)}>
              {downloadLabel(other)}
            </a>
          </div>
        </section>
      </main>

      <footer className="fb-foot">
        <p className="fb-brand">
          <Mark size={18} />
          <span>Reverie</span>
        </p>
        <nav aria-label="Elsewhere">
          <a href={downloadUrl('mac')}>Mac</a>
          <a href={downloadUrl('windows')}>Windows</a>
          <a href={MOBILE_DOCS}>iPhone and Android</a>
          <a href={DOCS}>Docs</a>
          <a href={CHANGELOG}>Changelog</a>
          <a href={REPO}>GitHub</a>
        </nav>
      </footer>
    </div>
  );
}
