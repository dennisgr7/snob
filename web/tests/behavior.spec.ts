import { test, expect, type Page } from '@playwright/test';
import { APP, DOWNLOAD, INSTALL, RECORDING, SYSTEMS, TRAILER } from '@/lib/content';
import { detectPlatform } from '@/lib/platform';

const AGENTS = {
  windows: 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0 Safari/537.36',
  macos: 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/19.0 Safari/605.1.15',
  linux: 'Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0',
  mobile: 'Mozilla/5.0 (iPhone; CPU iPhone OS 19_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Mobile/15E148',
} as const;

test.describe('platform detection', () => {
  test('reads the client hints first', () => {
    expect(detectPlatform({ platform: 'Windows', userAgent: AGENTS.macos })).toBe('windows');
    expect(detectPlatform({ platform: 'macOS', userAgent: '' })).toBe('macos');
    expect(detectPlatform({ platform: 'Linux', userAgent: '' })).toBe('linux');
    expect(detectPlatform({ platform: 'Chrome OS', userAgent: '' })).toBe('linux');
    expect(detectPlatform({ platform: 'Android', userAgent: '' })).toBe('mobile');
    expect(detectPlatform({ platform: 'Windows', mobile: true, userAgent: '' })).toBe('mobile');
  });

  test('falls back to the coarse name in the user agent', () => {
    for (const [platform, userAgent] of Object.entries(AGENTS)) {
      expect(detectPlatform({ userAgent }), platform).toBe(platform);
    }
  });

  test('an iPad asking for the desktop site is still a tablet', () => {
    expect(detectPlatform({ userAgent: AGENTS.macos, touchPoints: 5 })).toBe('mobile');
  });

  test('anything unknown gets the macOS command, as without JavaScript', () => {
    expect(detectPlatform({ userAgent: 'curl/8.0' })).toBe('macos');
  });
});

async function pretendToBe(page: Page, userAgent: string) {
  await page.addInitScript((agent) => {
    Object.defineProperty(Navigator.prototype, 'userAgent', { get: () => agent });
    Object.defineProperty(Navigator.prototype, 'userAgentData', { get: () => undefined });
    Object.defineProperty(Navigator.prototype, 'maxTouchPoints', { get: () => 0 });
  }, userAgent);
}

const system = (page: Page, platform: string) => page.locator(`[data-system="${platform}"]`);

for (const platform of ['windows', 'macos', 'linux'] as const) {
  test(`the download page marks ${platform} as this system and puts it first`, async ({ page }) => {
    await pretendToBe(page, AGENTS[platform]);
    await page.goto('/download/');
    const card = system(page, platform);
    await expect(card).toHaveAttribute('data-current', '');
    await expect(card.locator('[data-yours]')).toBeVisible();
    await expect(page.locator('[data-yours]:visible')).toHaveCount(1);
    await expect(card.locator('pre')).toContainText(SYSTEMS.find((s) => s.id === platform)!.script.commands.at(-1)!);
    await expect(card.getByRole('link', { name: DOWNLOAD.release.label })).toHaveAttribute('href', DOWNLOAD.release.href);
    const first = await page.locator('[data-system]').evaluateAll(
      (cards) => cards.sort((x, y) => x.getBoundingClientRect().top - y.getBoundingClientRect().top || x.getBoundingClientRect().left - y.getBoundingClientRect().left)[0]?.getAttribute('data-system'),
    );
    expect(first).toBe(platform);
    await expect(page.locator('[data-on-a-phone]')).toBeHidden();
  });
}

test('a phone is told snob runs on a computer, and no system is marked', async ({ page }) => {
  await pretendToBe(page, AGENTS.mobile);
  await page.goto('/download/');
  await expect(page.locator('[data-on-a-phone]')).toBeVisible();
  await expect(page.locator('[data-yours]:visible')).toHaveCount(0);
  await expect(page.locator('[data-system]')).toHaveCount(SYSTEMS.length);
});

test('the install tabs open on the one for this system', async ({ page }) => {
  await pretendToBe(page, AGENTS.windows);
  await page.goto('/download/#ways');
  await expect(page.getByRole('tab', { name: 'Windows', exact: true })).toHaveAttribute('aria-selected', 'true');
  await expect(page.getByRole('tabpanel')).toHaveCount(1);
  await expect(page.getByRole('tabpanel')).toContainText('setup.exe');
});

test('the .deb commands name no version, so they install the one downloaded', async ({ page }) => {
  await page.goto('/download/');
  const panel = page.locator('#panel-deb');
  await expect(panel).toContainText('sudo apt install ./snob-v*-x86_64-unknown-linux-musl.deb');
  await expect(panel).toContainText('sudo apt install ./snob-v*-aarch64-unknown-linux-musl.deb');
  await expect(panel).not.toContainText(/snob-v\d/);
});

test('the install tabs move with the arrow keys', async ({ page }) => {
  await pretendToBe(page, AGENTS.macos);
  await page.goto('/download/#ways');
  const tabs = page.getByRole('tab');
  await tabs.first().focus();
  await page.keyboard.press('ArrowRight');
  await expect(tabs.nth(1)).toBeFocused();
  await expect(tabs.nth(1)).toHaveAttribute('aria-selected', 'true');
  await page.keyboard.press('End');
  await expect(tabs.last()).toHaveAttribute('aria-selected', 'true');
  await page.keyboard.press('ArrowRight');
  await expect(tabs.first()).toHaveAttribute('aria-selected', 'true');
  await expect(page.getByRole('tabpanel')).toHaveCount(1);
});

test('a copy button copies its command and says so', async ({ page, context }) => {
  await context.grantPermissions(['clipboard-read', 'clipboard-write']);
  await pretendToBe(page, AGENTS.macos);
  await page.goto('/download/');
  const button = system(page, 'macos').getByRole('button');
  await button.click();
  const copied = await page.evaluate(() => navigator.clipboard.readText());
  expect(copied.replaceAll('\r\n', '\n')).toBe(SYSTEMS.find((s) => s.id === 'macos')!.script.commands.join('\n'));
  await expect(button.locator('[data-copy-done]')).toBeVisible();
  await expect(button.locator('[data-copy-idle]')).toBeHidden();
  await expect(page.locator('#announcer')).toHaveText('Copied');
});

test('the app section shows one screen, the one picked', async ({ page }) => {
  await page.goto('/');
  const app = page.locator(`#${APP.id}`);
  const shown = app.locator('[data-screen]:visible');
  await expect(shown).toHaveCount(1);
  await expect(shown).toHaveAttribute('data-screen', APP.screens[0]!.id);
  for (const screen of APP.screens) {
    await app.getByText(screen.name, { exact: true }).click();
    await expect(shown).toHaveCount(1);
    await expect(shown).toHaveAttribute('data-screen', screen.id);
    await expect(app.getByText(screen.text)).toBeVisible();
    await expect(shown.locator('img:visible')).toHaveCount(1);
  }
  await app.getByRole('radio', { name: APP.screens[0]!.name }).focus();
  await page.keyboard.press('ArrowDown');
  await expect(shown).toHaveAttribute('data-screen', APP.screens[1]!.id);
});

test('the trailer waits for its play button, then plays with its controls', async ({ page }) => {
  const media: string[] = [];
  page.on('request', (request) => {
    if (new URL(request.url()).pathname === TRAILER.mp4) media.push(request.url());
  });
  await page.goto('/');
  await page.waitForLoadState('networkidle');
  const video = page.locator('[data-trailer]');
  const play = page.getByRole('button', { name: TRAILER.play });
  await expect(video).toHaveAttribute('poster', TRAILER.poster);
  expect(await video.evaluate((v: HTMLVideoElement) => v.paused && !v.controls)).toBe(true);
  expect(media).toEqual([]);
  await play.click();
  await expect(play).toBeHidden();
  await expect.poll(() => video.evaluate((v: HTMLVideoElement) => !v.paused && v.controls && !v.muted)).toBe(true);
});

test.describe('without JavaScript', () => {
  test.use({ javaScriptEnabled: false });

  test('the download page still has everything', async ({ page }) => {
    await page.goto('/download/');
    await expect(page.locator('[data-system]:visible')).toHaveCount(SYSTEMS.length);
    await expect(page.locator('[data-yours]:visible')).toHaveCount(0);
    await expect(page.locator('[data-on-a-phone]')).toBeHidden();
    await expect(page.getByRole('tablist')).toBeHidden();
    await expect(page.locator('[data-panel]:visible')).toHaveCount(INSTALL.length);
    await expect(page.getByRole('heading', { name: 'From source' })).toBeVisible();
    await expect(page.locator('button[data-copy]:visible')).toHaveCount(0);
  });

  test('the home page still plays and still switches screens', async ({ page }) => {
    await page.goto('/');
    await expect(page.locator('[data-trailer]')).toHaveAttribute('controls', '');
    await expect(page.locator('[data-trailer-play]')).toBeHidden();
    await expect(page.locator('[data-recording]')).toHaveAttribute('controls', '');
    await expect(page.locator('[data-recording-toggle]')).toBeHidden();
    await page.locator(`#${APP.id}`).getByText(APP.screens[2]!.name, { exact: true }).click();
    await expect(page.locator('[data-screen]:visible')).toHaveAttribute('data-screen', APP.screens[2]!.id);
  });
});

test.describe('motion', () => {
  test('the cursor blinks', async ({ page }) => {
    await page.emulateMedia({ reducedMotion: 'no-preference' });
    await page.goto('/');
    const name = await page.locator('h1 .cursor').evaluate((el) => getComputedStyle(el).animationName);
    expect(name).toBe('blink');
  });

  test('nothing moves under reduced motion', async ({ page }) => {
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await page.goto('/');
    const name = await page.locator('h1 .cursor').evaluate((el) => getComputedStyle(el).animationName);
    expect(name).toBe('none');
  });

  test('the recording plays, muted and without controls, and the button pauses it', async ({ page }) => {
    await page.emulateMedia({ reducedMotion: 'no-preference' });
    await page.goto('/');
    const video = page.locator('[data-recording]');
    const toggle = page.locator('[data-recording-toggle]');
    await video.scrollIntoViewIfNeeded();
    await expect.poll(() => video.evaluate((v: HTMLVideoElement) => !v.paused && v.muted && !v.controls)).toBe(true);
    await expect(toggle).toHaveAccessibleName(RECORDING.pause.label);
    await expect(toggle).toHaveText(RECORDING.pause.text);

    await toggle.click();
    await expect.poll(() => video.evaluate((v: HTMLVideoElement) => v.paused)).toBe(true);
    await expect(toggle).toHaveAccessibleName(RECORDING.play.label);
    await expect(toggle).toHaveText(RECORDING.play.text);
    await toggle.click();
    await expect.poll(() => video.evaluate((v: HTMLVideoElement) => v.paused)).toBe(false);
  });

  test('under reduced motion the recording is its poster, and loads nothing until played', async ({ page }) => {
    const media: string[] = [];
    page.on('request', (request) => {
      if (new URL(request.url()).pathname.match(/\.(webm|mp4)$/)) media.push(request.url());
    });
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await page.goto('/');
    await page.waitForLoadState('networkidle');
    const video = page.locator('[data-recording]');
    expect(await video.evaluate((v: HTMLVideoElement) => v.paused && v.controls)).toBe(true);
    await expect(video).toHaveAttribute('poster', RECORDING.poster);
    await expect(page.locator('[data-recording-toggle]')).toBeHidden();
    expect(media).toEqual([]);
  });
});

test.describe('the recording over byte ranges', () => {
  test('a range is answered with 206 and those bytes', async ({ request }) => {
    const whole = await request.get(RECORDING.mp4);
    expect(whole.status()).toBe(200);
    expect(whole.headers()['accept-ranges']).toBe('bytes');
    const bytes = await whole.body();

    const first = await request.get(RECORDING.mp4, { headers: { Range: 'bytes=0-1' } });
    expect(first.status()).toBe(206);
    expect(first.headers()['content-range']).toBe(`bytes 0-1/${bytes.length}`);
    expect(first.headers()['content-type']).toBe('video/mp4');
    expect(await first.body()).toEqual(bytes.subarray(0, 2));

    const tail = await request.get(RECORDING.webm, { headers: { Range: 'bytes=-10' } });
    expect(tail.status()).toBe(206);
    expect((await tail.body()).length).toBe(10);
  });

  test('a range past the end is refused, and the rest of the site is untouched', async ({ request }) => {
    const past = await request.get(RECORDING.mp4, { headers: { Range: 'bytes=999999999-' } });
    expect(past.status()).toBe(416);
    expect(past.headers()['content-range']).toMatch(/^bytes \*\/\d+$/);
    const poster = await request.get(RECORDING.poster, { headers: { Range: 'bytes=0-1' } });
    expect(poster.status()).toBe(200);
    expect(poster.headers()['strict-transport-security']).toBeTruthy();
  });
});
