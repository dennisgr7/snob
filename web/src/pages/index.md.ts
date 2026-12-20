import type { APIRoute } from 'astro';
import { homeToMarkdown } from '@/lib/markdown';

export const GET: APIRoute = ({ site }) =>
  new Response(homeToMarkdown(site ?? '/'), {
    headers: { 'Content-Type': 'text/markdown; charset=utf-8' },
  });
