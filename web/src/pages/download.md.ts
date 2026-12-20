import type { APIRoute } from 'astro';
import { downloadToMarkdown } from '@/lib/markdown';

export const GET: APIRoute = ({ site }) =>
  new Response(downloadToMarkdown(site ?? '/'), {
    headers: { 'Content-Type': 'text/markdown; charset=utf-8' },
  });
