import { test, expect } from '@playwright/test';
import AxeBuilder from '@axe-core/playwright';

test('the dashboard is the only published page', async ({ page }) => {
  const response = await page.goto('/');
  expect(response.status()).toBe(200);
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Obfuscate your script.');
  await expect(page.getByRole('navigation', { name: 'Workspace' })).toBeVisible();
  for (const route of ['obfuscate', 'features', 'identify', 'docs', 'faq', 'support', 'legal']) {
    expect((await page.request.get(`/${route}.html`)).status(), route).toBe(404);
  }
});

test('dashboard fits supported widths and passes accessibility in both themes', async ({ page }) => {
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  await page.goto('/');
  for (const width of [320, 768, 1024, 1440]) {
    await page.setViewportSize({ width, height: 900 });
    expect.soft(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${width}px`).toBe(true);
  }
  for (const theme of ['light', 'dark']) {
    await page.getByLabel('Color theme').selectOption(theme);
    const result = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21aa']).analyze();
    expect.soft(result.violations, theme).toEqual([]);
  }
  expect(errors).toEqual([]);
});

test('theme persists on reload and System follows the device', async ({ page }) => {
  await page.emulateMedia({ colorScheme: 'light' });
  await page.goto('/');
  await page.getByLabel('Color theme').selectOption('dark');
  await page.reload();
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
  await page.getByLabel('Color theme').selectOption('system');
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'light');
  await page.emulateMedia({ colorScheme: 'dark' });
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
});
