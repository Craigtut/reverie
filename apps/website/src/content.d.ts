declare module 'virtual:reverie-content' {
  import type { Article, CatalogPage } from '../content/plugin';
  export const pages: CatalogPage[];
  export const reviewedFor: string;
  export function readPage(path: string): Promise<Article>;
}
