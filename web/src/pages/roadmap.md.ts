import type { APIRoute } from 'astro';
import { roadmapToMarkdown } from '@/lib/markdown';

/** The roadmap as Markdown: the same words as the HTML, from the same data. */
export const GET: APIRoute = ({ site }) =>
  new Response(roadmapToMarkdown(site ?? '/'), {
    headers: { 'Content-Type': 'text/markdown; charset=utf-8' },
  });
