import type { APIRoute } from 'astro';
import { roadmapToMarkdown } from '@/lib/markdown';

export const GET: APIRoute = ({ site }) =>
  new Response(roadmapToMarkdown(site ?? '/'), {
    headers: { 'Content-Type': 'text/markdown; charset=utf-8' },
  });
