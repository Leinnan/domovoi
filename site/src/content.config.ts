import { defineCollection, z } from 'astro:content';
import { glob } from 'astro/loaders';

const userDocs = defineCollection({
  loader: glob({
    base: '../docs',
    pattern:
      '{getting-started,features,security-and-privacy,remote-access,configuration,platforms,windows,upgrading}.md',
  }),
  schema: z.object({
    title: z.string().optional(),
    description: z.string().optional(),
  }),
});

export const collections = {
  docs: userDocs,
};
