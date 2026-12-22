// Build-time Markdown for the docs and changelog.
//
// The site catalog (content/site.json) lists every page: its URL, sidebar label
// and group, and the Markdown file it renders. This Vite plugin compiles them
// into plain data behind a virtual module, so Markdown parsing stays in the
// build and each page ships as a small JSON chunk. The pages prerender to static
// HTML like the rest of the site.
//
// There is no search yet.

import { readFileSync } from 'node:fs';
import { dirname, posix, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { Marked, type Tokens } from 'marked';
import type { Plugin } from 'vite';

const here = dirname(fileURLToPath(import.meta.url));

export interface CatalogPage {
  path: string;
  label: string;
  group: string;
  source: string;
}

export interface Section {
  id: string;
  text: string;
  depth: number;
}

export interface Article {
  title: string;
  summary: string;
  html: string;
  sections: Section[];
}

interface Catalog {
  reviewedFor: string;
  pages: CatalogPage[];
}

export function readCatalog(): Catalog {
  const raw = JSON.parse(readFileSync(resolve(here, 'site.json'), 'utf8')) as Catalog;
  const seen = new Set<string>();
  for (const page of raw.pages) {
    if (!page.path.startsWith('/'))
      throw new Error(`site.json: path must start with /: ${page.path}`);
    if (seen.has(page.path)) throw new Error(`site.json: duplicate path ${page.path}`);
    seen.add(page.path);
  }
  return raw;
}

export const slugify = (text: string) =>
  text
    .toLowerCase()
    .replace(/<[^>]+>/g, '')
    .replace(/&[a-z]+;/g, '')
    .replace(/[^a-z0-9\s-]/g, '')
    .trim()
    .replace(/\s+/g, '-');

const plain = (md: string) =>
  md
    .replace(/\[([^\]]+)\]\([^)]+\)/g, '$1')
    .replace(/[*_`]/g, '')
    .trim();

// Relative links between Markdown files become site links, so the same files
// read correctly on GitHub and on the site.
function rewriteHref(href: string, from: CatalogPage, bySource: Map<string, CatalogPage>): string {
  if (/^[a-z]+:/i.test(href) || href.startsWith('#') || href.startsWith('/')) return href;
  const [file, hash] = href.split('#');
  const target = posix.normalize(posix.join(posix.dirname(from.source), file!));
  const page = bySource.get(target);
  if (!page) throw new Error(`${from.source}: link to ${href} is not a catalogued page`);
  return page.path + (hash ? `#${hash}` : '');
}

export function compileArticle(
  page: CatalogPage,
  markdown: string,
  bySource: Map<string, CatalogPage>,
): Article {
  const sections: Section[] = [];
  const used = new Map<string, number>();
  let title = '';
  let summary = '';

  const marked = new Marked({
    gfm: true,
    walkTokens(token) {
      if (token.type === 'link') {
        const link = token as Tokens.Link;
        link.href = rewriteHref(link.href, page, bySource);
      }
    },
    renderer: {
      heading(
        this: { parser: { parseInline: (t: Tokens.Generic[]) => string } },
        token: Tokens.Heading,
      ) {
        const inner = this.parser.parseInline(token.tokens);
        if (token.depth === 1) {
          title = plain(token.text);
          return '';
        }
        let id = slugify(token.text);
        const n = used.get(id) ?? 0;
        used.set(id, n + 1);
        if (n) id = `${id}-${n}`;
        if (token.depth <= 3) sections.push({ id, text: plain(token.text), depth: token.depth });
        return `<h${token.depth} id="${id}"><a class="anchor" href="#${id}" aria-hidden="true" tabindex="-1">#</a>${inner}</h${token.depth}>\n`;
      },
      link(this: { parser: { parseInline: (t: Tokens.Generic[]) => string } }, token: Tokens.Link) {
        const inner = this.parser.parseInline(token.tokens);
        const external = /^https?:/i.test(token.href);
        return `<a href="${token.href}"${external ? ' rel="noopener"' : ''}>${inner}</a>`;
      },
    },
  });

  for (const token of marked.lexer(markdown)) {
    if (!summary && token.type === 'paragraph') summary = plain((token as Tokens.Paragraph).text);
  }
  const html = marked.parse(markdown, { async: false }) as string;
  if (!title) throw new Error(`${page.source}: missing a # title`);
  return { title, summary: summary.slice(0, 200), html, sections };
}

function compileAll(read: (path: string) => string) {
  const catalog = readCatalog();
  const bySource = new Map(catalog.pages.map(p => [p.source, p]));
  const articles = new Map(
    catalog.pages.map(p => [p.path, compileArticle(p, read(p.source), bySource)]),
  );
  // Every in-site anchor must land on a heading that exists.
  for (const [path, article] of articles) {
    for (const match of article.html.matchAll(/href="(\/[^"#]*)#([^"]+)"/g)) {
      const target = articles.get(match[1]!);
      if (target && !target.sections.some(s => s.id === match[2])) {
        throw new Error(`${path}: broken anchor ${match[1]}#${match[2]}`);
      }
    }
  }
  return { catalog, articles };
}

const MODULE = 'virtual:reverie-content';

export function content(): Plugin {
  let compiled: ReturnType<typeof compileAll> | undefined;
  const watched = new Set<string>();
  return {
    name: 'reverie-content',
    resolveId(id) {
      if (id === MODULE || id.startsWith(`${MODULE}/`)) return `\0${id}`;
    },
    load(id) {
      if (!id.startsWith(`\0${MODULE}`)) return;
      compiled ??= compileAll(source => {
        const file = resolve(here, source);
        watched.add(file);
        return readFileSync(file, 'utf8');
      });
      watched.add(resolve(here, 'site.json'));
      for (const file of watched) this.addWatchFile(file);
      // `\0virtual:reverie-content/docs/devices` -> `/docs/devices`
      const path = id.slice(`\0${MODULE}`.length);
      if (path) return `export default ${JSON.stringify(compiled.articles.get(path))}`;
      const imports = compiled.catalog.pages.map(
        p => `${JSON.stringify(p.path)}: () => import(${JSON.stringify(`${MODULE}${p.path}`)})`,
      );
      return [
        `export const pages = ${JSON.stringify(compiled.catalog.pages)}`,
        `export const reviewedFor = ${JSON.stringify(compiled.catalog.reviewedFor)}`,
        `const imports = {${imports.join(',')}}`,
        'export const readPage = async (path) => (await imports[path]()).default',
      ].join('\n');
    },
    handleHotUpdate({ file, server }) {
      if (!watched.has(file)) return;
      compiled = undefined;
      for (const mod of server.moduleGraph.idToModuleMap.values()) {
        if (mod.id?.startsWith(`\0${MODULE}`)) server.moduleGraph.invalidateModule(mod);
      }
      server.ws.send({ type: 'full-reload' });
      return [];
    },
  };
}
