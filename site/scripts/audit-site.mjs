#!/usr/bin/env node
/**
 * Automated build-time privacy, security, LFS, and internal-link audit.
 * Fails CI if the static site under `site/dist/` leaks any third-party asset
 * requests, broken internal routes, unrewritten `.md` links, or Git LFS pointers.
 */
import fs from 'node:fs';
import path from 'node:path';

const DIST_DIR = path.resolve(import.meta.dirname, '../dist');
const BASE_PREFIX = '/domovoi';

if (!fs.existsSync(DIST_DIR)) {
  console.error(`Missing build output at ${DIST_DIR}. Run \`npm run build\` first.`);
  process.exit(1);
}

const errors = [];

function walk(dir) {
  const out = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) out.push(...walk(full));
    else out.push(full);
  }
  return out;
}

const files = walk(DIST_DIR);
const htmlFiles = files.filter((f) => f.endsWith('.html'));
const cssFiles = files.filter((f) => f.endsWith('.css'));
const imageFiles = files.filter((f) => /\.(png|jpe?g|webp|avif|gif|ico)$/i.test(f));

// 1. Check that no built raster asset is a Git LFS pointer file.
for (const img of imageFiles) {
  const head = fs.readFileSync(img, 'utf8').slice(0, 64);
  if (head.startsWith('version https://git-lfs.github.com/spec/')) {
    errors.push(`Git LFS pointer leaked into dist: ${path.relative(DIST_DIR, img)}`);
  }
}

// 2. Check HTML files for zero third-party asset loads, CSP, and valid internal links.
const FORBIDDEN_EXTERNAL_ATTR =
  /<(script|img|iframe|video|audio|source|embed|object)\b[^>]*\bsrc=["'](https?:)?\/\//gi;
const FORBIDDEN_EXTERNAL_LINK =
  /<link\b[^>]*rel=["'](?:stylesheet|preload|preconnect|dns-prefetch|modulepreload)["'][^>]*href=["'](https?:)?\/\//gi;
const FORBIDDEN_TRACKERS =
  /(google-analytics\.com|googletagmanager\.com|fonts\.googleapis\.com|fonts\.gstatic\.com|plausible\.io|cdn\.jsdelivr\.net|unpkg\.com|cdnjs\.cloudflare\.com)/i;

for (const htmlFile of htmlFiles) {
  const rel = path.relative(DIST_DIR, htmlFile);
  const content = fs.readFileSync(htmlFile, 'utf8');

  if (!content.includes('Content-Security-Policy')) {
    errors.push(`Missing Content-Security-Policy meta tag in ${rel}`);
  }

  for (const match of content.matchAll(FORBIDDEN_EXTERNAL_ATTR)) {
    errors.push(`External asset tag in ${rel}: ${match[0]}`);
  }

  for (const match of content.matchAll(FORBIDDEN_EXTERNAL_LINK)) {
    errors.push(`External stylesheet/preconnect in ${rel}: ${match[0]}`);
  }

  if (FORBIDDEN_TRACKERS.test(content)) {
    const m = content.match(FORBIDDEN_TRACKERS);
    errors.push(`Forbidden third-party host referenced in ${rel}: ${m?.[0]}`);
  }

  // Verify internal links and catch unrewritten relative `.md` links.
  for (const match of content.matchAll(/\bhref=["']([^"']+)["']/gi)) {
    const href = match[1];
    if (
      href.startsWith('http://') ||
      href.startsWith('https://') ||
      href.startsWith('mailto:') ||
      href.startsWith('#') ||
      href.startsWith('data:')
    ) {
      continue;
    }

    const [pathOnly] = href.split('#');
    if (!pathOnly) continue;

    if (pathOnly.endsWith('.md')) {
      errors.push(`Unrewritten relative .md link in ${rel}: ${href}`);
      continue;
    }

    if (pathOnly.startsWith(BASE_PREFIX)) {
      const sub = pathOnly.slice(BASE_PREFIX.length);
      const candidates = sub.endsWith('/')
        ? [path.join(DIST_DIR, sub, 'index.html')]
        : [path.join(DIST_DIR, sub), path.join(DIST_DIR, sub, 'index.html')];
      if (!candidates.some((c) => fs.existsSync(c))) {
        errors.push(`Broken internal link in ${rel}: ${href}`);
      }
    }
  }
}

// 3. Check CSS files for external @import or remote url(...).
for (const cssFile of cssFiles) {
  const rel = path.relative(DIST_DIR, cssFile);
  const content = fs.readFileSync(cssFile, 'utf8');
  if (/url\(\s*["']?(https?:)?\/\//i.test(content) || /@import\s+["']?(https?:)?\/\//i.test(content)) {
    errors.push(`External CSS resource referenced in ${rel}`);
  }
}

// 4. Confirm offline Pagefind search bundle exists.
if (!fs.existsSync(path.join(DIST_DIR, 'pagefind/pagefind.js'))) {
  errors.push('Missing offline search index at dist/pagefind/pagefind.js');
}

if (errors.length > 0) {
  console.error('Site audit failed:\n' + errors.map((e) => `  - ${e}`).join('\n'));
  process.exit(1);
}

console.log(
  `Site audit passed: ${htmlFiles.length} HTML pages, ${cssFiles.length} CSS bundles, ${imageFiles.length} raster assets checked (0 third-party requests, 0 broken links, Pagefind ready).`,
);
