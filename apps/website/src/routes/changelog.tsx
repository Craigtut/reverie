import { createFileRoute } from '@tanstack/react-router';
import { loadArticle, Reader, readerHead } from '../components/Reader';

export const Route = createFileRoute('/changelog')({
  loader: () => loadArticle('/changelog'),
  head: readerHead,
  component: () => <Reader {...Route.useLoaderData()} />,
});
