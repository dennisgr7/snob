import { test, expect } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import {
  AGENTS,
  APP,
  AUTOMATIONS,
  BEHAVIOR,
  COMMAND_LINE,
  DOWNLOAD,
  HERO,
  INSTALL,
  ROADMAP,
  SYSTEMS,
  TAGLINE,
  TRAILER,
} from '@/lib/content';
import { SITE } from '@/lib/site';
import { plainLine } from '@/lib/terminal';

const cargoVersion = (() => {
  const manifest = readFileSync(join(process.cwd(), '..', 'Cargo.toml'), 'utf8');
  return /\[workspace\.package\][^[]*?^version\s*=\s*"([^"]+)"/ms.exec(manifest)?.[1];
})();

test('the Markdown twin has what the home page shows', async ({ request, page }) => {
  const response = await request.get('/index.md');
  expect(response.status()).toBe(200);
  expect(response.headers()['content-type']).toContain('text/markdown');
  const markdown = await response.text();

  await page.goto('/');
  const html = (await page.locator('main').textContent()) ?? '';

  const shown = [
    HERO.lead,
    APP.lead,
    ...APP.screens.flatMap((screen) => [screen.name, screen.text]),
    AGENTS.lead,
    ...AGENTS.asks,
    ...AGENTS.clients,
    AUTOMATIONS.lead,
    AUTOMATIONS.outputs,
    ...AUTOMATIONS.flow.flatMap((step) => [step.name, step.note]),
    COMMAND_LINE.lead,
    ...COMMAND_LINE.commands.flatMap((item) => [item.command, item.means]),
    BEHAVIOR.lead,
    BEHAVIOR.honest,
    TAGLINE,
  ];
  for (const text of shown) {
    expect(markdown).toContain(text);
    expect(html).toContain(text);
  }
  for (const sample of [AGENTS.sample.lines, AUTOMATIONS.sample.lines, COMMAND_LINE.view.lines, BEHAVIOR.checks]) {
    for (const line of sample) {
      if (!('art' in line && line.art)) expect(markdown).toContain(plainLine(line));
      expect(html).toContain(plainLine(line).replace(/^\$ /, ''));
    }
  }
  expect(markdown).toContain(TRAILER.description);
  expect(markdown).toContain(`${SITE.url}/download/`);
  expect(markdown).toContain(`HTML version: ${SITE.url}/`);
});

test('the download page has a Markdown twin with every install it shows', async ({ request, page }) => {
  const response = await request.get('/download.md');
  expect(response.status()).toBe(200);
  expect(response.headers()['content-type']).toContain('text/markdown');
  const markdown = await response.text();

  await page.goto('/download/');
  await expect(page.locator('link[rel="alternate"][type="text/markdown"]')).toHaveAttribute('href', `${SITE.url}/download.md`);
  await expect(page.locator('link[rel="canonical"]')).toHaveAttribute('href', `${SITE.url}/download/`);
  const html = (await page.locator('main').textContent()) ?? '';

  for (const system of SYSTEMS) {
    for (const text of [system.name, system.carries, ...system.arches]) {
      expect(markdown).toContain(text);
      expect(html).toContain(text);
    }
  }
  for (const method of INSTALL) {
    for (const block of method.blocks) {
      for (const command of block.commands) {
        expect(markdown).toContain(`$ ${command}`);
        expect(html).toContain(command);
      }
    }
  }
  for (const fact of [DOWNLOAD.editions, DOWNLOAD.needs, DOWNLOAD.after]) {
    for (const point of fact.points) {
      expect(markdown).toContain(point.means);
      expect(html).toContain(point.means);
    }
  }
  expect(markdown).toContain(DOWNLOAD.release.href);
  expect(markdown).toContain(`HTML version: ${SITE.url}/download/`);
});

test('llms.txt points at the twin', async ({ request }) => {
  const response = await request.get('/llms.txt');
  expect(response.status()).toBe(200);
  const index = await response.text();
  expect(index).toMatch(new RegExp(`^# ${SITE.name}`));
  expect(index).toContain(`${SITE.url}/index.md`);
  expect(index).toContain(`${SITE.url}/download.md`);
  expect(index).toContain(`${SITE.url}/roadmap.md`);
});

test('the roadmap has a Markdown twin with every goal the page shows', async ({ request, page }) => {
  const response = await request.get('/roadmap.md');
  expect(response.status()).toBe(200);
  expect(response.headers()['content-type']).toContain('text/markdown');
  const markdown = await response.text();

  await page.goto('/roadmap/');
  await expect(page.locator('link[rel="alternate"][type="text/markdown"]')).toHaveAttribute('href', `${SITE.url}/roadmap.md`);
  const html = (await page.locator('main').textContent()) ?? '';
  for (const goal of [...ROADMAP.next.goals, ...ROADMAP.building.goals]) {
    for (const text of [goal.name, goal.description, ...(goal.parts ?? []).flatMap((p) => [p.term, p.means])]) {
      expect(markdown).toContain(text);
      expect(html).toContain(text);
    }
  }
  expect(markdown.indexOf(ROADMAP.building.goals[0]!.name)).toBeLessThan(markdown.indexOf(ROADMAP.next.goals[0]!.name));
  expect(markdown).toContain(`HTML version: ${SITE.url}/roadmap/`);
});

test('the head tells search, previews and agents what the page is', async ({ page }) => {
  await page.goto('/');
  await expect(page).toHaveTitle(new RegExp(SITE.category));
  await expect(page.locator('meta[name="description"]')).toHaveAttribute('content', new RegExp(SITE.category));
  await expect(page.locator('link[rel="canonical"]')).toHaveAttribute('href', `${SITE.url}/`);
  await expect(page.locator('link[rel="alternate"][type="text/markdown"]')).toHaveAttribute('href', `${SITE.url}/index.md`);
  await expect(page.locator('meta[property="og:image"]')).toHaveAttribute('content', `${SITE.url}/og.png`);
  await expect(page.locator('meta[name="twitter:card"]')).toHaveAttribute('content', 'summary_large_image');

  for (const icon of ['/og.png', '/favicon-32.png', '/apple-touch-icon.png']) {
    const response = await page.request.get(icon);
    expect(response.status(), icon).toBe(200);
    expect(response.headers()['content-type'], icon).toContain('image/png');
  }
  const svg = await page.request.get('/favicon.svg');
  expect(svg.status()).toBe(200);
  expect(svg.headers()['content-type']).toContain('image/svg+xml');
  const ico = await page.request.get('/favicon.ico');
  expect(ico.status()).toBe(200);
});

test('the JSON-LD describes the tool at the released version', async ({ page }) => {
  await page.goto('/');
  const text = await page.locator('script[type="application/ld+json"]').textContent();
  expect(text).not.toContain('<');
  const graph = JSON.parse(String(text))['@graph'] as Record<string, unknown>[];
  const software = graph.find((node) => node['@type'] === 'SoftwareApplication');
  expect(software?.['softwareVersion']).toBe(cargoVersion);
  expect(software?.['downloadUrl']).toBe(`${SITE.repository}/releases/latest`);
  expect(graph.some((node) => node['@type'] === 'WebSite')).toBe(true);
});

test('robots.txt and the sitemap list the home page, the download page and the roadmap, and nothing else', async ({ request }) => {
  const robots = await (await request.get('/robots.txt')).text();
  expect(robots).toContain(`Sitemap: ${SITE.url}/sitemap-index.xml`);
  const sitemap = await (await request.get('/sitemap-0.xml')).text();
  expect(sitemap.match(/<loc>/g)).toHaveLength(3);
  expect(sitemap).toContain(`<loc>${SITE.url}/</loc>`);
  expect(sitemap).toContain(`<loc>${SITE.url}/download/</loc>`);
  expect(sitemap).toContain(`<loc>${SITE.url}/roadmap/</loc>`);
});
