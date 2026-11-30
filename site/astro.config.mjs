import { defineConfig } from 'astro/config';
import sitemap from '@astrojs/sitemap';
import { remarkDocTransform } from './src/plugins/remark-rewrite-doc-links.mjs';

export default defineConfig({
  site: 'https://leinnan.github.io',
  base: '/domovoi',
  trailingSlash: 'always',
  integrations: [sitemap()],
  markdown: {
    shikiConfig: {
      themes: {
        dark: 'github-dark-default',
        light: 'github-light-default',
      },
      defaultColor: false,
      wrap: false,
    },
    remarkPlugins: [remarkDocTransform],
  },
});
