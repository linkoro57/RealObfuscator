export const pages = [
  { file: 'index', source: 'obfuscate', title: 'Dashboard', description: 'Obfuscate Lua and Luau locally in your browser.', script: 'app' },
];

export function renderPage(page, content) {
  return `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <meta name="description" content="${page.description}">
  <meta http-equiv="Content-Security-Policy" content="default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self' data:; connect-src 'self'; worker-src 'self'; base-uri 'none'; form-action 'none'">
  <meta name="color-scheme" content="light dark">
  <meta name="theme-color" content="#563491">
  <title>RealObfuscator — ${page.title}</title>
  <link rel="icon" type="image/svg+xml" href="./icon.svg">
  <script src="./theme.js"></script>
  <link rel="stylesheet" href="./styles.css">
  <link rel="stylesheet" href="./website.css">
  <link rel="stylesheet" href="./pages.css">
  <link rel="stylesheet" href="./dashboard.css">
  <script type="module" src="./${page.script}.js"></script>
</head>
<body class="page-obfuscate">
  <a class="skip-link" href="#main">Skip to content</a>
  <main id="main" tabindex="-1">${content}</main>
  <noscript><p class="callout">The local obfuscator requires JavaScript and WebAssembly.</p></noscript>
</body>
</html>`;
}
