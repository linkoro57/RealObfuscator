import { test, expect } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { resolve } from 'node:path';
import AxeBuilder from '@axe-core/playwright';

test.beforeEach(async ({ page }) => {
  await page.goto('/');
  await expect(page.locator('html')).toHaveAttribute('lang', 'en');
  await expect(page.getByRole('button', { name: 'Obfuscate', exact: true })).toBeEnabled({ timeout: 45000 });
});

test('real WASM engine, exact seed, stats and download across every preset', async ({ page }) => {
  const external = [], errors = [];
  page.on('request', request => { if (!request.url().startsWith('http://127.0.0.1:4173')) external.push(request.url()); });
  page.on('pageerror', error => errors.push(error.message));
  await page.locator('#source').fill("local function f(x)return x+17,'hello' end;print(f(2))");
  await page.locator('#seed').fill('18446744073709551615');
  await expect(page.locator('#preset option')).toHaveText(['Light', 'Endorser', 'Advanced', 'Maximum']);
  let vmOutput;
  for (const preset of ['light', 'endorser', 'advanced', 'maximum']) {
    await page.locator('#preset').selectOption(preset);
    await page.locator('#obfuscate').click();
    await expect(page.locator('#run-state')).toHaveText('Done');
    await expect(page.locator('#output')).not.toHaveValue('');
    await expect(page.locator('#error')).toBeHidden();
    const result = await page.locator('#output').inputValue();
    expect(result).toContain('--!nocheck');
    const pending = page.waitForEvent('download');
    await page.locator('#download').click();
    const download = await pending;
    expect(download.suggestedFilename()).toBe('script.obf.luau');
    expect(readFileSync(await download.path(), 'utf8')).toBe(result);
    if (preset === 'maximum') {
      vmOutput = result;
      await expect(page.locator('#stats')).toContainText('vm_chunks');
      await page.locator('#obfuscate').click();
      await expect(page.locator('#run-state')).toHaveText('Done');
      await expect(page.locator('#output')).toHaveValue(vmOutput);
    }
  }
  const reportDownload = page.waitForEvent('download');
  await page.locator('#download-report').click();
  const report = JSON.parse(readFileSync(await (await reportDownload).path(), 'utf8'));
  expect(report.report.vm_chunks).toBe(1);
  expect(report.report.vm_functions).toBe(1);
  expect(report.report.vm_bound_strings).toBeGreaterThan(0);
  expect(report.report.vm_literal_instructions).toBe(0);
  expect(report.warnings).toEqual([]);
  expect(external).toEqual([]);
  expect(errors).toEqual([]);
  // On developer machines, execute the real browser output in official Luau.
  const luau = resolve('tests/runtime/0.748/luau.exe');
  if (process.platform === 'win32') {
    const { existsSync, writeFileSync, mkdirSync } = await import('node:fs');
    if (existsSync(luau)) {
      mkdirSync('target/web-tests', { recursive: true });
      writeFileSync('target/web-tests/output.luau', vmOutput);
      const run = spawnSync(luau, ['target/web-tests/output.luau'], { encoding: 'utf8', timeout: 10000 });
      expect(run.status).toBe(0); expect(run.stdout.trim()).toBe('19\thello');
    }
  }
});

test('Maximum supports optional literal programs', async ({ page }) => {
  await page.locator('#preset').selectOption('maximum');
  await page.locator('#open-options').click();
  await expect(page.locator('#option-vm_literal_programs')).not.toBeChecked();
  await page.locator('#option-vm_literal_programs').check();
  await page.keyboard.press('Escape');
  await page.locator('#obfuscate').click();
  await expect(page.locator('#run-state')).toHaveText('Done');
  const pending = page.waitForEvent('download');
  await page.locator('#download-report').click();
  const report = JSON.parse(readFileSync(await (await pending).path(), 'utf8'));
  expect(report.report.vm_literal_instructions).toBeGreaterThan(0);
  expect(report.report.vm_bound_strings).toBeGreaterThan(0);
});

test('Optimize code is opt-in and reduces VM work without changing execution', async ({ page }) => {
  const source = 'local function f()local n=(19+23)*(7-2);if false then n+=17 end;while false do n-=3 end;return n end;print(f())';
  await page.locator('#source').fill(source);
  await page.locator('#preset').selectOption('maximum');
  await page.locator('#seed').fill('42');
  await page.locator('#obfuscate').click();
  await expect(page.locator('#run-state')).toHaveText('Done');
  let pending=page.waitForEvent('download'); await page.locator('#download-report').click();
  const baseline=JSON.parse(readFileSync(await (await pending).path(),'utf8')).report;
  expect(baseline.optimization_enabled).toBe(false);
  const original=await page.locator('#output').inputValue();
  await page.locator('#open-options').click();
  await expect(page.locator('#option-optimize_code')).not.toBeChecked();
  await page.locator('#option-optimize_code').check();
  await page.keyboard.press('Escape');
  await expect(page.locator('#download')).toBeDisabled();
  await page.locator('#obfuscate').click();
  await expect(page.locator('#run-state')).toHaveText('Done');
  pending=page.waitForEvent('download'); await page.locator('#download-report').click();
  const optimized=JSON.parse(readFileSync(await (await pending).path(),'utf8')).report;
  expect(optimized.optimization_enabled).toBe(true);
  expect(optimized.optimized_expressions).toBeGreaterThan(2);
  expect(optimized.removed_branches).toBe(1);
  expect(optimized.removed_loops).toBe(1);
  expect(optimized.vm_instructions).toBeLessThan(baseline.vm_instructions);
  await expect(page.locator('#summary')).toContainText('Expressions simplified');
  const {existsSync,writeFileSync,mkdirSync}=await import('node:fs');
  const luau=process.env.LUAU_BIN || resolve(`tests/runtime/0.748/${process.platform==='win32'?'luau.exe':'luau'}`);
  if(existsSync(luau)) {
    mkdirSync('target/web-tests',{recursive:true});
    for(const [label,code] of [['baseline',original],['optimized',await page.locator('#output').inputValue()]]) {
      const path=resolve(`target/web-tests/optimize-${label}.luau`);writeFileSync(path,code);
      const run=spawnSync(luau,[path],{encoding:'utf8',timeout:10000});expect(run.status).toBe(0);expect(run.stdout.trim()).toBe('210');
    }
  }
  await page.locator('#open-options').click();await page.locator('#reset-options').click();
  await expect(page.locator('#option-optimize_code')).not.toBeChecked();
  await page.keyboard.press('Escape');
});

test('syntax errors, invalid combinations and stale result handling', async ({ page }) => {
  await page.locator('#obfuscate').click(); await expect(page.locator('#run-state')).toHaveText('Done');
  await page.locator('#source').fill('local = broken');
  await expect(page.locator('#download')).toBeDisabled();
  await page.locator('#obfuscate').click();
  await expect(page.locator('#error')).toBeVisible();
  await expect(page.locator('#output')).toHaveValue('');
  await page.locator('#source').fill('return 1');
  await page.locator('#open-options').click();
  await page.locator('#option-name_min_length').fill('30');
  await page.locator('#option-name_max_length').fill('2');
  await page.locator('#close-options').click();
  await page.locator('#obfuscate').click();
  await expect(page.locator('#error')).toContainText('name_max_length');
  await page.locator('#open-options').click();
  await page.locator('#reset-options').click();
  await page.keyboard.press('Escape');
  await expect(page.locator('#open-options')).toBeFocused();
  await page.locator('#obfuscate').click(); await expect(page.locator('#run-state')).toHaveText('Done');
  await page.locator('#source').fill(''); await page.locator('#obfuscate').click();
  await expect(page.locator('#error')).toContainText('Paste code');
});

test('local upload, safe filename, responsive layout and keyboard dialog', async ({ page }) => {
  await page.locator('#preset').selectOption('maximum');
  await page.locator('#file-input').setInputFiles({ name: 'module.lua', mimeType: 'text/plain', buffer: Buffer.from("return 'local file'") });
  await expect(page.locator('#filename')).toHaveText('module.lua');
  await page.locator('#obfuscate').click(); await expect(page.locator('#run-state')).toHaveText('Done');
  const pending = page.waitForEvent('download'); await page.locator('#download').click();
  expect((await pending).suggestedFilename()).toBe('module.obf.luau');
  for (const width of [320, 768, 1024, 1440]) {
    await page.setViewportSize({ width, height: 900 });
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
    await expect(page.locator('#obfuscate')).toBeVisible();
    await page.locator('#open-options').click();
    await expect(page.locator('#options-dialog')).toBeVisible();
    await page.keyboard.press('Escape');
  }
});

test('cancel interrupts a real job and the next job works', async ({ page }) => {
  await page.locator('#preset').selectOption('maximum');
  await page.locator('#source').fill(Array.from({ length: 500 }, (_, i) => `print('entry ${i} with a long string for a cancellable build')`).join('\n'));
  await page.locator('#obfuscate').click(); await page.locator('#cancel').click();
  await expect(page.locator('#notice')).toContainText('cancelled');
  await expect(page.locator('#download')).toBeDisabled();
  await expect(page.locator('#obfuscate')).toBeEnabled();
  await page.locator('#source').fill('return 42'); await page.locator('#obfuscate').click();
  await expect(page.locator('#run-state')).toHaveText('Done');
});

test('native fallbacks are visible and strict coverage rejects them', async ({ page }) => {
  await page.locator('#source').fill('local function f()return getfenv()end;print(f())');
  await page.locator('#preset').selectOption('maximum');
  await page.locator('#obfuscate').click();
  await expect(page.locator('#run-state')).toHaveText('Done');
  await expect(page.locator('#warnings')).toBeVisible();
  await expect(page.locator('#warnings')).toContainText('native');
  await page.locator('#open-options').click();
  await page.locator('#option-require_function_vm').check();
  await page.keyboard.press('Escape');
  await page.locator('#obfuscate').click();
  await expect(page.locator('#error')).toBeVisible();
  await expect(page.locator('#download')).toBeDisabled();
});

test('Maximum preserves native introspection and binds fallback literals', async ({ page }) => {
  await page.locator('#source').fill("local function f()return 'bound compatibility literal',getfenv()==getfenv(0)end;print(f())");
  await page.locator('#preset').selectOption('maximum');
  await page.locator('#open-options').click();
  await expect(page.locator('#option-vm_native_string_fallback')).toBeChecked();
  await expect(page.locator('#option-require_bound_strings')).not.toBeChecked();
  await expect(page.locator('#option-require_function_vm')).not.toBeChecked();
  await expect(page.locator('#option-require_chunk_vm')).not.toBeChecked();
  await page.keyboard.press('Escape');
  await page.locator('#obfuscate').click();
  await expect(page.locator('#run-state')).toHaveText('Done');
  await expect(page.locator('#warnings')).toContainText('native');
  await expect(page.locator('#error')).toBeHidden();
  const pending = page.waitForEvent('download');
  await page.locator('#download-report').click();
  const report = JSON.parse(readFileSync(await (await pending).path(), 'utf8')).report;
  expect(report.vm_chunks).toBe(0);
  expect(report.vm_functions).toBe(0);
  expect(report.vm_native_bound_strings).toBeGreaterThan(0);
  expect(report.vm_native_literal_prototypes).toBe(1);
  expect(report.vm_unbound_string_references).toBe(0);
  const luau = resolve(`tests/runtime/0.748/${process.platform === 'win32' ? 'luau.exe' : 'luau'}`);
  const { existsSync, writeFileSync, mkdirSync } = await import('node:fs');
  if (existsSync(luau)) {
    mkdirSync('target/web-tests', { recursive: true });
    const path = resolve('target/web-tests/native-literals.luau');
    writeFileSync(path, await page.locator('#output').inputValue());
    const run = spawnSync(luau, [path], { encoding: 'utf8', timeout: 10000 });
    expect(run.status).toBe(0);
    expect(run.stdout.trim()).toBe('bound compatibility literal\ttrue');
  }
});

test('interpolation adjusts zero and multiple return values across string backends', async ({ page }) => {
  const source = "local function empty()end;local function many()return 17,18 end;print(`empty={empty()}`,`many={many()}`)";
  const { existsSync, writeFileSync, mkdirSync } = await import('node:fs');
  const luau = resolve(`tests/runtime/0.748/${process.platform === 'win32' ? 'luau.exe' : 'luau'}`);
  for (const preset of ['light', 'endorser', 'advanced', 'maximum']) {
    await page.locator('#source').fill((preset === 'maximum' ? 'local env=getfenv();' : '') + source);
    await page.locator('#preset').selectOption(preset);
    await page.locator('#obfuscate').click();
    await expect(page.locator('#run-state')).toHaveText('Done');
    if (existsSync(luau)) {
      mkdirSync('target/web-tests', { recursive: true });
      const path = resolve(`target/web-tests/interpolation-${preset}.luau`);
      writeFileSync(path, await page.locator('#output').inputValue());
      const run = spawnSync(luau, [path], { encoding: 'utf8', timeout: 10000 });
      expect(run.status).toBe(0);
      expect(run.stdout.trim()).toBe('empty=nil\tmany=17');
    }
  }
});

test('editor and settings have no automated WCAG AA violations', async ({ page }) => {
  await page.locator('#preset').selectOption('maximum');
  let audit = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21aa']).analyze();
  expect(audit.violations).toEqual([]);
  await page.locator('#open-options').click();
  audit = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21aa']).analyze();
  expect(audit.violations).toEqual([]);
});

test('pretty output scrolls inside the editor instead of expanding the page', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 1000 });
  await page.locator('#preset').selectOption('maximum');
  await page.locator('#pretty').check();
  await page.locator('#obfuscate').click();
  await expect(page.locator('#run-state')).toHaveText('Done');
  const bounds = await page.locator('#output-frame').boundingBox();
  expect(bounds.height).toBeLessThan(900);
  // The marketing page can scroll; generated output must stay inside the playground.
  const playground = await page.locator('.playground-shell').boundingBox();
  expect(playground.height).toBeLessThan(1200);
  expect(await page.locator('#output').evaluate(element => element.scrollHeight > element.clientHeight)).toBe(true);
});

test('binary file imports preserve literal bytes and reject invalid executable bytes', async ({ page }) => {
  const bytes = Buffer.concat([Buffer.from("local s='"), Buffer.from([255, 128, 237, 160, 128]), Buffer.from("';print(#s,string.byte(s,1,#s))")]);
  await page.locator('#file-input').setInputFiles({ name: 'bytes.luau', mimeType: 'application/octet-stream', buffer: bytes });
  await expect(page.locator('#filename')).toHaveText('bytes.luau');
  await expect(page.locator('#source')).toHaveValue(/\\255\\128/);
  await page.locator('#preset').selectOption('maximum');
  await page.locator('#obfuscate').click();
  await expect(page.locator('#run-state')).toHaveText('Done');
  const { existsSync, writeFileSync, mkdirSync } = await import('node:fs');
  const luau = process.env.LUAU_BIN || resolve(`tests/runtime/0.748/${process.platform === 'win32' ? 'luau.exe' : 'luau'}`);
  if (existsSync(luau)) {
    mkdirSync('target/web-tests', { recursive: true });
    writeFileSync('target/web-tests/bytes.luau', await page.locator('#output').inputValue());
    const run = spawnSync(luau, ['target/web-tests/bytes.luau'], { encoding: 'utf8', timeout: 10000 });
    expect(run.status).toBe(0);
    expect(run.stdout.trim()).toBe('5\t255\t128\t237\t160\t128');
  }
  await page.locator('#file-input').setInputFiles({ name: 'invalid.luau', mimeType: 'application/octet-stream', buffer: Buffer.from([108, 111, 99, 97, 108, 32, 255, 61, 49]) });
  await expect(page.locator('#error')).toContainText('outside a string/comment');
  await expect(page.locator('#filename')).toHaveText('bytes.luau');
});

test('import limit counts original binary bytes and compilation fallback is reported', async ({ page }) => {
  const bytes = Buffer.concat([Buffer.from("return '"), Buffer.alloc(275000, 255), Buffer.from("'")]);
  await page.locator('#file-input').setInputFiles({ name: 'large-binary.luau', mimeType: 'application/octet-stream', buffer: bytes });
  await expect(page.locator('#filename')).toHaveText('large-binary.luau');
  await page.locator('#obfuscate').click();
  await expect(page.locator('#run-state')).toHaveText('Done', { timeout: 45000 });
  const pending = page.waitForEvent('download');
  await page.locator('#download-report').click();
  const report = JSON.parse(readFileSync(await (await pending).path(), 'utf8')).report;
  expect(report.input_bytes).toBe(bytes.length);

  const names = Array.from({ length: 200 }, (_, i) => `v${i}`);
  const bindings = names.join(',');
  await page.locator('#source').fill(`local ${bindings}=...;return 'text',{${bindings}}`);
  await page.locator('#obfuscate').click();
  await expect(page.locator('#run-state')).toHaveText('Done');
  await expect(page.locator('#warnings')).toContainText('preserve compatibility');
});

test('Windows escapes and surrogate byte sequences work across browser presets', async ({ page }) => {
  await page.locator('#file-input').setInputFiles({ name: 'windows.luau', mimeType: 'text/plain', buffer: Buffer.from("local s='a\\z\r\n b';print(s,'\\u{D800}',`line \\\r\n{42}`)") });
  await expect(page.locator('#filename')).toHaveText('windows.luau');
  for (const preset of ['light', 'endorser', 'advanced', 'maximum']) {
    await page.locator('#preset').selectOption(preset);
    await page.locator('#obfuscate').click();
    await expect(page.locator('#run-state')).toHaveText('Done');
    await expect(page.locator('#error')).toBeHidden();
  }
});

test('source macros expand through the actual browser engine', async ({ page }) => {
  await page.locator('#preset').selectOption('maximum');
  await page.locator('#source').fill('--!ro:macros\nlocal f=MV_OMIT(function()return 42 end)\nprint(RO_LINE,f())');
  await page.locator('#obfuscate').click();
  await expect(page.locator('#run-state')).toHaveText('Done');
  await expect(page.locator('#summary')).toContainText('Macros expanded');
  await expect(page.locator('#warnings')).toContainText('native macro');
  const pending = page.waitForEvent('download');
  await page.locator('#download-report').click();
  const report = JSON.parse(readFileSync(await (await pending).path(), 'utf8')).report;
  expect(report.macros_expanded).toBe(2);
  expect(report.macro_native_functions).toBe(1);
});

test('script identification distinguishes embedded markers, headers and edited output locally', async ({ page }) => {
  const external = [], errors = [];
  page.on('request', request => { if (!request.url().startsWith('http://127.0.0.1:4173')) external.push(request.url()); });
  page.on('pageerror', error => errors.push(error.message));
  await page.locator('#source').fill("error('identification must never execute this script')");
  await page.locator('#obfuscate').click();
  await expect(page.locator('#run-state')).toHaveText('Done');
  const code = await page.locator('#output').inputValue();
  await page.locator('#open-detector').click();
  await expect(page.locator('#detector-dialog')).toBeVisible();
  await page.locator('#detect-source').fill(code);
  await page.locator('#detect-run').click();
  await expect(page.locator('#detect-status')).toHaveAttribute('data-result', 'matching_watermark');
  const stripped = code.split('\n').filter(line => !line.startsWith('--')).join('\n');
  await page.locator('#detect-source').fill(stripped);
  await page.locator('#detect-run').click();
  await expect(page.locator('#detect-status')).toHaveAttribute('data-result', 'matching_watermark');
  await page.locator('#detect-source').fill(stripped + ';local changed=17');
  await page.locator('#detect-run').click();
  await expect(page.locator('#detect-status')).toHaveAttribute('data-result', 'modified_watermark');
  await page.locator('#detect-source').fill('-- RealObfuscator [legacy] | https://github.com/linkoro57/RealObfuscator\nreturn 1');
  await page.locator('#detect-run').click();
  await expect(page.locator('#detect-status')).toHaveAttribute('data-result', 'header_only');
  await page.locator('#detect-file').setInputFiles({name:'found.luau',mimeType:'text/plain',buffer:Buffer.from('return 1')});
  await expect(page.locator('#detect-title')).toHaveText('File loaded');
  await page.locator('#detect-run').click();
  await expect(page.locator('#detect-status')).toHaveAttribute('data-result', 'not_recognized');
  await page.locator('#detect-source').fill('local =');
  await page.locator('#detect-run').click();
  await expect(page.locator('#detect-title')).toHaveText('Could not check this script');
  await page.locator('#detect-source').fill('return 1');
  await page.locator('#detect-run').click();
  await expect(page.locator('#detect-status')).toHaveAttribute('data-result', 'not_recognized');
  for (const width of [320,768,1024,1440]) {
    await page.setViewportSize({width,height:900});
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
    await expect(page.locator('#detect-run')).toBeInViewport();
  }
  const audit = await new AxeBuilder({page}).withTags(['wcag2a','wcag2aa','wcag21aa']).analyze();
  expect(audit.violations).toEqual([]);
  await page.keyboard.press('Escape');
  await expect(page.locator('#detector-dialog')).not.toBeVisible();
  await expect(page.locator('#open-detector')).toBeFocused();
  expect(external).toEqual([]); expect(errors).toEqual([]);
});
