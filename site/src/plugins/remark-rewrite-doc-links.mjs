import { visit } from 'unist-util-visit';

const PUBLISHED_SLUGS = new Set([
  'getting-started',
  'features',
  'security-and-privacy',
  'remote-access',
  'configuration',
  'platforms',
  'windows',
  'upgrading',
]);

const GITHUB_DOCS_BASE = 'https://github.com/Leinnan/domovoi/blob/main/docs';
const SITE_BASE = '/domovoi';

/**
 * Transforms repo-native `docs/*.md` files for the website without requiring
 * any frontmatter or GitHub-breaking edits in the source Markdown:
 * 1. Strips the leading H1 heading (rendered by DocsLayout's page header).
 * 2. Rewrites relative `.md` links to either on-site `/domovoi/docs/<slug>/`
 *    routes (for published user docs) or GitHub blob URLs (for contributor docs).
 */
export function remarkDocTransform() {
  return (tree) => {
    // Remove leading H1 so DocsLayout owns the single page <h1>.
    if (
      Array.isArray(tree.children) &&
      tree.children.length > 0 &&
      tree.children[0].type === 'heading' &&
      tree.children[0].depth === 1
    ) {
      tree.children.shift();
    }

    visit(tree, 'link', (node) => {
      const url = node.url;
      if (
        typeof url !== 'string' ||
        url.startsWith('http://') ||
        url.startsWith('https://') ||
        url.startsWith('mailto:') ||
        url.startsWith('#')
      ) {
        return;
      }

      const [rawPath, hash] = url.split('#');
      const fragment = hash ? `#${hash}` : '';

      if (rawPath === '../README.md' || rawPath === 'README.md') {
        node.url = `${SITE_BASE}/${fragment}`;
        return;
      }

      if (rawPath.endsWith('.md')) {
        const cleanName = rawPath.replace(/^\.?\//, '').replace(/^docs\//, '');
        const slug = cleanName.replace(/\.md$/, '');
        if (PUBLISHED_SLUGS.has(slug)) {
          node.url = `${SITE_BASE}/docs/${slug}/${fragment}`;
        } else {
          node.url = `${GITHUB_DOCS_BASE}/${cleanName}${fragment}`;
        }
      }
    });
  };
}
