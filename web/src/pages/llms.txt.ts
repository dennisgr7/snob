import type { APIRoute } from 'astro';
import { COMMAND_LINE, HERO, LLMS } from '@/lib/content';
import { SITE } from '@/lib/site';

export const GET: APIRoute = ({ site }) => {
  const at = (path: string) => new URL(path, site).href;
  const commands = COMMAND_LINE.commands.map((item) => item.command).join(', ');

  const body = `# ${SITE.name}

> ${SITE.description}

${HERO.lead} Commands: ${commands}.

## Pages

- [Home](${at('/index.md')}): ${LLMS.home}
- [Download](${at('/download.md')}): ${LLMS.download}
- [Roadmap](${at('/roadmap.md')}): ${LLMS.roadmap}

## Source

- [Repository](${SITE.repository}): ${LLMS.repository}
`;
  return new Response(body, { headers: { 'Content-Type': 'text/plain; charset=utf-8' } });
};
