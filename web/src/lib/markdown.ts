import {
  AGENTS,
  APP,
  ARM,
  AUTOMATIONS,
  BEHAVIOR,
  COMMAND_LINE,
  DOCS,
  DOWNLOAD,
  DOWNLOAD_LINK,
  FOOTER,
  HERO,
  INSTALL,
  RECORDING,
  ROADMAP,
  STAR,
  SYSTEMS,
  TAGLINE,
  TRAILER,
  splitAround,
  type InstallBlock,
  type InstallMethod,
  type Point,
  type Sample,
  type TextLink,
} from '@/lib/content';
import { SITE } from '@/lib/site';
import { plainLine } from '@/lib/terminal';

const block = (lines: Sample): string =>
  ['```', ...lines.filter((line) => !('art' in line && line.art)).map(plainLine), '```'].join('\n');

const commands = (list: readonly string[]): string => block(list.map((command) => ({ command })));

const heading = (title: string, accent: string): string => `${title} ${accent}`;

const link = (to: TextLink): string => `[${to.text}](${to.href})`;

const list = (points: readonly Point[]): string => points.map((item) => `- **${item.term}**: ${item.means}`).join('\n');

const footer = (url: string): string => `---

Source: ${SITE.repository} · License: ${FOOTER.license} · ${FOOTER.disclaimer}

HTML version: ${url}
`;

export function homeToMarkdown(site: URL | string): string {
  const url = new URL('/', site).href;
  const download = new URL(DOWNLOAD_LINK.href, site).href;

  const screens = APP.screens.map((screen) => `- **${screen.name}**: ${screen.text}`).join('\n');
  const asks = AGENTS.asks.map((ask) => `- "${ask}"`).join('\n');
  const flow = AUTOMATIONS.flow.map((step, index) => `${index + 1}. ${step.name} (${step.note})`).join('\n');
  const tour = COMMAND_LINE.commands.map((item) => `- \`${item.command}\`: ${item.means}`).join('\n');

  return `# ${SITE.name}

> ${SITE.description}

## ${heading(HERO.title, HERO.accent)}

${HERO.lead}

[${DOWNLOAD_LINK.label}](${download}) · ${HERO.facts.join(' · ')}

${TRAILER.description}

## ${heading(APP.title, APP.accent)}

${APP.lead}

${screens}

${APP.note}

## ${heading(AGENTS.title, AGENTS.accent)}

${AGENTS.lead}

${AGENTS.asksLabel}:

${asks}

${AGENTS.clientsLabel} ${AGENTS.clients.join(', ')} ${AGENTS.others}.

${block(AGENTS.sample.lines)}

${AGENTS.connect}

${link(DOCS.agents)}

## ${heading(AUTOMATIONS.title, AUTOMATIONS.accent)}

${AUTOMATIONS.lead}

${flow}

${AUTOMATIONS.outputs}

${block(AUTOMATIONS.sample.lines)}

${link(DOCS.watch)}

## ${heading(COMMAND_LINE.title, COMMAND_LINE.accent)}

${COMMAND_LINE.lead}

${COMMAND_LINE.view.twin}

${block(COMMAND_LINE.view.lines)}

${tour}

${RECORDING.description}

${link(DOCS.commandLine)}

## ${heading(BEHAVIOR.title, BEHAVIOR.accent)}

${BEHAVIOR.lead}

> ${BEHAVIOR.honest}

${block(BEHAVIOR.checks)}

${link(DOCS.care)}

## ${SITE.name}.

${TAGLINE}

[${DOWNLOAD_LINK.label}](${download})

${STAR.line} [${STAR.link}](${SITE.repository})

${footer(url)}`;
}

export function downloadToMarkdown(site: URL | string): string {
  const url = new URL(DOWNLOAD_LINK.href, site).href;

  const systems = SYSTEMS.map(
    (system) =>
      `### ${system.name}\n\n${system.arches.join(', ')}. ${system.carries} [${DOWNLOAD.release.label}](${DOWNLOAD.release.href}) ${DOWNLOAD.release.where}.\n\n${DOWNLOAD.script}\n\n${commands(system.script.commands)}`,
  ).join('\n\n');

  const facts = [DOWNLOAD.editions, DOWNLOAD.needs, DOWNLOAD.after]
    .map((fact) => `### ${fact.title}\n\n${list(fact.points)}`)
    .join('\n\n');

  const ways = INSTALL.map((method: InstallMethod) => {
    const around = splitAround(method.note, method.tool);
    const note = around && method.tool ? `${around[0]}[${method.tool.text}](${method.tool.href})${around[1]}` : method.note;
    const more = method.link ? ` [${method.link.label}](${method.link.href})` : '';
    const blocks = method.blocks
      .map((b: InstallBlock) => `${b.label ? `${b.label}:\n\n` : ''}${commands(b.commands)}`)
      .join('\n\n');
    return `### ${method.name}\n\n${note}${more}\n\n${blocks}`;
  }).join('\n\n');

  return `# ${heading(DOWNLOAD.title, DOWNLOAD.accent)}

> ${DOWNLOAD.lead}

${systems}

**${ARM.label}.** ${ARM.text}

${facts}

## ${heading(DOWNLOAD.ways.title, DOWNLOAD.ways.accent)}

${DOWNLOAD.ways.lead}

${ways}

${link(DOCS.install)}

${footer(url)}`;
}

export function roadmapToMarkdown(site: URL | string): string {
  const url = new URL('/roadmap/', site).href;
  const goal = (g: (typeof ROADMAP.next.goals)[number]): string => {
    const tag = g.tag ? ` (${g.tag})` : '';
    const parts = g.parts ? `\n\n${g.parts.map((p) => `- **${p.term}**: ${p.means}`).join('\n')}` : '';
    return `### ${g.name}${tag}\n\n${g.description}${parts}`;
  };

  return `# ${ROADMAP.title}

> ${ROADMAP.lead}

## ${ROADMAP.building.title}

${ROADMAP.building.goals.map(goal).join('\n\n')}

## ${ROADMAP.next.title}

${ROADMAP.next.goals.map(goal).join('\n\n')}

---

[${ROADMAP.releases}](${SITE.repository}/releases) · ${ROADMAP.ideas} [${ROADMAP.ideasLink}](${SITE.repository}/issues)

HTML version: ${url}
`;
}
