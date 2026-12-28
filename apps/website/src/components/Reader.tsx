import { useState } from 'react';
import { notFound } from '@tanstack/react-router';
import { pages, readPage, reviewedFor } from 'virtual:reverie-content';
import type { Article, CatalogPage } from '../../content/plugin';
import { abs } from '../brand/site';
import { REPO } from '../brand/links';
import readerCss from '../styles/reader.css?url';

// The plain reading layout shared by the docs and the changelog: sidebar of
// pages, the article, and an on-page outline. No canvas, no CRT, just the
// palette and type, so it loads instantly and reads like documentation.

export async function loadArticle(pathname: string) {
  const path = pathname.replace(/\/$/, '') || '/';
  const page = pages.find(p => p.path === path);
  if (!page) throw notFound();
  const article = await readPage(page.path);
  return { page, article };
}

export type Reading = Awaited<ReturnType<typeof loadArticle>>;

export function readerHead({ loaderData }: { loaderData?: Reading }) {
  const url = abs(`${loaderData?.page.path ?? '/docs'}/`);
  const title = `${loaderData?.article.title ?? 'Documentation'} - Reverie`;
  const description = loaderData?.article.summary ?? 'Reverie documentation';
  return {
    meta: [
      { title },
      { name: 'description', content: description },
      { property: 'og:url', content: url },
      { name: 'twitter:title', content: title },
      { name: 'twitter:description', content: description },
      { property: 'og:title', content: title },
      { property: 'og:description', content: description },
    ],
    links: [
      { rel: 'canonical', href: url },
      { rel: 'stylesheet', href: readerCss },
    ],
  };
}

const groups = [...new Set(pages.map(p => p.group))];

export function Reader({ page, article }: { page: CatalogPage; article: Article }) {
  const changelog = page.group === 'Changelog';
  // The changelog's outline is its version list, which can run long; the docs
  // show their ## and ### headings.
  const outline = article.sections.filter(s => s.depth === 2 || (!changelog && s.depth === 3));
  return (
    <div className="reader">
      <Navigation current={page} />
      <main className="reader-main" id="main">
        <article className="prose">
          <h1>{article.title}</h1>
          {/* biome-ignore lint/security/noDangerouslySetInnerHtml: compiled at build time from the repo's own Markdown (content/plugin.ts), never from user input. */}
          <div dangerouslySetInnerHTML={{ __html: article.html }} />
        </article>
        <footer className="reader-foot">
          {changelog ? (
            <a href={`${REPO}/blob/main/CHANGELOG.md`}>Detailed release notes on GitHub</a>
          ) : (
            <span>Written for Reverie {reviewedFor}.</span>
          )}
          <a href={`${REPO}/issues`}>Report a problem</a>
        </footer>
      </main>
      {outline.length > 1 ? (
        <nav className="reader-outline" aria-label="On this page">
          <div className="reader-overline">{changelog ? 'Versions' : 'On this page'}</div>
          {outline.map(s => (
            <a key={s.id} href={`#${s.id}`} className={s.depth === 3 ? 'depth-3' : undefined}>
              {s.text}
            </a>
          ))}
        </nav>
      ) : (
        <div />
      )}
    </div>
  );
}

function Navigation({ current }: { current: CatalogPage }) {
  const [open, setOpen] = useState(false);
  return (
    <aside className="reader-nav">
      <button
        className="reader-menu"
        type="button"
        aria-controls="reader-links"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
      >
        {current.group === 'Changelog' ? 'Changelog' : 'Documentation'}
        <span aria-hidden="true">{open ? '\u2212' : '+'}</span>
      </button>
      <nav id="reader-links" className={open ? 'open' : undefined} aria-label="Documentation">
        {groups.map(group => (
          <div key={group} className="reader-group">
            <div className="reader-overline">{group}</div>
            {pages
              .filter(p => p.group === group)
              .map(p => (
                <a
                  key={p.path}
                  href={p.path}
                  aria-current={p.path === current.path ? 'page' : undefined}
                >
                  {p.label}
                </a>
              ))}
          </div>
        ))}
      </nav>
    </aside>
  );
}
