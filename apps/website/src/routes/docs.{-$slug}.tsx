import { createFileRoute } from '@tanstack/react-router';
import { loadArticle, Reader, readerHead } from '../components/Reader';

export const Route = createFileRoute('/docs/{-$slug}')({
  loader: ({ location }) => loadArticle(location.pathname),
  head: readerHead,
  component: () => <Reader {...Route.useLoaderData()} />,
});
