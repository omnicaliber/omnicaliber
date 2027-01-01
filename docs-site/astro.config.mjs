import starlight from '@astrojs/starlight';
import { defineConfig } from 'astro/config';
import starlightLlmsTxt from 'starlight-llms-txt';

export default defineConfig({
  site: 'https://www.omnicaliber.com',
  trailingSlash: 'always',
  integrations: [
    starlight({
      title: 'OmniCaliber',
      description:
        'Check documents with local rules and optional model judgments.',
      plugins: [
        starlightLlmsTxt({
          customSelectors: { all: ['.sl-anchor-link'] },
          minify: { whitespace: false, details: false },
          exclude: ['reference/rules'],
          customSets: [
            { label: 'Tutorials', paths: ['tutorials/**'] },
            { label: 'How-to guides', paths: ['how-to/**'] },
            { label: 'Reference', paths: ['reference/**'] },
            { label: 'Explanation', paths: ['explanation/**'] },
            {
              label: 'Benchmarks',
              paths: [
                'explanation/code-benchmark',
                'explanation/heading-benchmark',
                'explanation/review-benchmarks',
              ],
            },
            { label: 'Experiments', paths: ['experiments/**'] },
          ],
        }),
      ],
      social: [
        {
          icon: 'github',
          label: 'GitHub',
          href: 'https://github.com/omnicaliber/omnicaliber',
        },
      ],
      sidebar: [
        { label: 'Overview', slug: '' },
        {
          label: 'Tutorials',
          items: [
            {
              label: 'Add OmniCaliber to your first project',
              slug: 'tutorials/first-check',
            },
            {
              label: 'Turn a review comment into a lint rule',
              slug: 'tutorials/review-comment',
            },
            {
              label: 'Keep documentation and code in sync',
              slug: 'tutorials/sync-docs',
            },
          ],
        },
        {
          label: 'How-to guides',
          items: [
            { label: 'Install the CLI', slug: 'how-to/install' },
            { label: 'Add skills to your agent', slug: 'how-to/agent-skills' },
            { label: 'Build the CLI from source', slug: 'how-to/build-cli' },
            { label: 'Check a local file', slug: 'how-to/check-local-files' },
            { label: 'Check remote content', slug: 'how-to/remote-content' },
            {
              label: 'Check prose and images with Pangram',
              slug: 'how-to/pangram',
            },
            {
              label: 'Select rules for a file',
              slug: 'how-to/configure-rules',
            },
            {
              label: 'Check the links in a project',
              slug: 'how-to/project-links',
            },
            {
              label: 'Configure OmniCaliber for spec-driven development',
              slug: 'how-to/spec-driven-development',
            },
            {
              label: 'Keep a value the same in two files',
              slug: 'how-to/sync-values',
            },
            {
              label: 'Find TODO comments that you can do now',
              slug: 'how-to/todo-conditions',
            },
            {
              label: 'Use OmniCaliber in a Python or JavaScript project',
              slug: 'how-to/python-javascript-projects',
            },
            {
              label: 'Check files before each commit',
              slug: 'how-to/pre-commit',
            },
            {
              label: 'Check pull requests in GitHub Actions',
              slug: 'how-to/github-pull-requests',
            },
            {
              label: 'Reuse model decisions in GitHub Actions',
              slug: 'how-to/github-cache',
            },
            {
              label: 'Install a sandboxed plugin',
              slug: 'how-to/sandboxed-plugin',
            },
            {
              label: 'Create a rule plugin with Cookiecutter',
              slug: 'how-to/plugin-template',
            },
            { label: 'Write a rule in Python', slug: 'how-to/python-rule' },
            {
              label: 'Write a rule in JavaScript',
              slug: 'how-to/javascript-rule',
            },
            {
              label: 'Run OmniCaliber from Python or JavaScript',
              slug: 'how-to/run-from-code',
            },
            { label: 'Give feedback', slug: 'how-to/give-feedback' },
          ],
        },
        {
          label: 'Reference',
          items: [
            { label: 'Command line', slug: 'reference/command-line' },
            { label: 'Configuration', slug: 'reference/configuration' },
            { label: 'Rules', slug: 'reference/rules' },
            { label: 'Integrations', slug: 'reference/integrations' },
            { label: 'Terms', slug: 'reference/terms' },
            { label: 'Project documents', slug: 'reference/project-documents' },
          ],
        },
        {
          label: 'Explanation',
          items: [
            {
              label: 'Key concepts',
              slug: 'explanation/key-concepts',
            },
            {
              label: 'How OmniCaliber uses OmniCaliber',
              slug: 'explanation/using-omnicaliber',
            },
            {
              label: 'Design choices and prior art',
              slug: 'explanation/design-choices',
            },
            {
              label: 'Check results and their limits',
              slug: 'explanation/check-results',
            },
            {
              label: 'Terms in other tools',
              slug: 'explanation/terms-in-other-tools',
            },
          ],
        },
        {
          label: 'Benchmarks',
          items: [
            {
              label: 'Code comments',
              slug: 'explanation/code-benchmark',
            },
            {
              label: 'Heading checks',
              slug: 'explanation/heading-benchmark',
            },
            {
              label: 'Review benchmarks',
              slug: 'explanation/review-benchmarks',
            },
          ],
        },
        {
          label: 'Experiments',
          items: [
            { label: 'Linting the museum', slug: 'experiments/art-gallery' },
          ],
        },
        {
          label: 'Browser playground',
          link: '/playground/',
        },
      ],
    }),
  ],
});
