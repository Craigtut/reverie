import { DOCS } from '../brand/links';
import readerCss from '../styles/reader.css?url';

// Shown for any unknown URL. Reuses the reader styles so it matches the docs.
export function NotFound() {
  return (
    <div className="reader reader-404">
      <link rel="stylesheet" href={readerCss} />
      <main className="reader-main prose" id="main">
        <h1>Page not found</h1>
        <p>
          That page does not exist. Try the <a href="/">home page</a> or the{' '}
          <a href={DOCS}>documentation</a>.
        </p>
      </main>
    </div>
  );
}
