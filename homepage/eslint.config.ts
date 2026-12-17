import { getEslintConfig } from 'eslint-config-setup';

const config = await getEslintConfig({ node: true, react: true, oxlint: true });

// Routes and homepage sections are content: their length follows the copy, not code complexity.
config.push({
  files: [
    'app/routes/**/*.{tsx,mdx}',
    'app/components/*-section.tsx',
    'app/components/*-sections.tsx',
  ],
  rules: { 'max-lines': 'off', 'max-lines-per-function': 'off' },
});

config.unshift({
  ignores: [
    '**/dist/**',
    'coverage/**',
    'build/**',
    'node_modules/**',
    'pnpm-lock.yaml',
    '**/*.json',
    '**/*.md',
    // Code blocks inside MDX pages are documentation snippets, not project
    // sources: they have no tsconfig entry for the type-aware rules to use.
    '**/*.mdx/**',
  ],
});

export default config;
