import { test, expect } from '@playwright/test';
import { DOWNLOAD, DOWNLOAD_LINK, ROADMAP, ROADMAP_LINK, STAR } from '@/lib/content';
import { MISSING } from './routes';

test('the home page answers with its basic structure', async ({ page }) => {
  const response = await page.goto('/');
  expect(response?.status()).toBe(200);
  await expect(page.locator('html')).toHaveAttribute('lang', 'en');
  await expect(page.locator('h1')).toHaveCount(1);
  await expect(page.locator('meta[name="robots"]')).toHaveAttribute('content', /^index, follow/);
});

test('a missing page is the 404 page, with a 404 status', async ({ page }) => {
  const response = await page.goto(MISSING);
  expect(response?.status()).toBe(404);
  await expect(page.locator('h1')).toHaveText('Page not found');
  await expect(page.locator('meta[name="robots"]')).toHaveAttribute('content', 'noindex, follow');
});

test('the design system is not for search', async ({ page, request }) => {
  const response = await page.goto('/design-system/');
  expect(response?.status()).toBe(200);
  await expect(page.locator('meta[name="robots"]')).toHaveAttribute('content', 'noindex, follow');

  const sitemap = await (await request.get('/sitemap-0.xml')).text();
  expect(sitemap).not.toContain('/design-system');
  expect(sitemap).not.toContain('/404');
});

for (const viewport of [
  { width: 1280, height: 800 },
  { width: 375, height: 740 },
]) {
  test(`the bar's Roadmap control, beside Star, opens the roadmap at ${viewport.width}px`, async ({ page }) => {
    await page.setViewportSize(viewport);
    await page.goto('/');
    const nav = page.getByRole('navigation');
    const roadmap = nav.getByRole('link', { name: ROADMAP_LINK.label, exact: true });
    await expect(roadmap).toBeVisible();
    await expect(nav.getByRole('link', { name: new RegExp(STAR.label) })).toBeVisible();
    await roadmap.click();
    await expect(page).toHaveURL(/\/roadmap\/$/);
    await expect(page.locator('h1')).toHaveCount(1);
    await expect(page.locator('h1')).toContainText(ROADMAP.title);
    await expect(nav.getByRole('link', { name: ROADMAP_LINK.label, exact: true })).toHaveAttribute('aria-current', 'page');
    await expect(page.locator('meta[name="robots"]')).toHaveAttribute('content', /^index, follow/);
    const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
    expect(overflow).toBe(0);
  });

  test(`the bar's Download control opens the download page at ${viewport.width}px`, async ({ page }) => {
    await page.setViewportSize(viewport);
    await page.goto('/');
    const nav = page.getByRole('navigation');
    await nav.getByRole('link', { name: DOWNLOAD_LINK.label, exact: true }).click();
    await expect(page).toHaveURL(/\/download\/$/);
    await expect(page.locator('h1')).toHaveCount(1);
    await expect(page.locator('h1')).toContainText(DOWNLOAD.title);
    await expect(nav.getByRole('link', { name: DOWNLOAD_LINK.label, exact: true })).toHaveAttribute('aria-current', 'page');
    await expect(page.locator('meta[name="robots"]')).toHaveAttribute('content', /^index, follow/);
    for (const path of ['/download/', '/']) {
      await page.goto(path);
      const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
      expect(overflow, path).toBe(0);
    }
  });
}
