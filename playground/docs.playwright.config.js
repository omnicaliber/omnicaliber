import {defineConfig} from '@playwright/test';

export default defineConfig({
  testDir: './docs-tests',
  use: {
    baseURL: process.env.DOCS_URL || 'http://127.0.0.1:4322/omnicaliber/docs/',
    browserName: 'chromium',
    channel: process.env.PLAYWRIGHT_CHANNEL,
  },
  webServer: process.env.DOCS_URL ? undefined : {
    command: 'npm --prefix ../docs-site run preview -- --host 127.0.0.1 --port 4322 --ignore-lock',
    url: 'http://127.0.0.1:4322/omnicaliber/docs/',
    reuseExistingServer: false,
  },
});
