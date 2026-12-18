import type { APIRoute } from 'astro';
import { FEATURES, HERO, LLMS } from '@/lib/content';
import { SITE } from '@/lib/site';

/**
 * The llmstxt.org index of the site. It is not a ranking lever; it is here so
 * an agent reads the same thing a person does. Every page added to the site
 * gets a line here, pointing at its Markdown twin.
 */
export const GET: APIRoute = ({ site }) => {
  const at = (path: string) => new URL(path, site).href;
  const commands = FEATURES.flatMap((feature) => feature.name.split(' · ')).map((name) => `snob ${name}`).join(', ');

  const body = `# ${SITE.name}

> ${SITE.description}

${HERO.lead} Commands: ${commands}.

## Pages

- [Home](${at('/index.md')}): ${LLMS.home}
- [Roadmap](${at('/roadmap.md')}): ${LLMS.roadmap}

## Source

- [Repository](${SITE.repository}): ${LLMS.repository}
`;
  return new Response(body, { headers: { 'Content-Type': 'text/plain; charset=utf-8' } });
};
