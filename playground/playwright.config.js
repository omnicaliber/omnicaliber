import {defineConfig} from '@playwright/test';
export default defineConfig({
  testDir: './tests', timeout: 45000, workers: 1,
  use: {baseURL: process.env.DEMO_URL || 'http://127.0.0.1:4173', browserName: 'chromium', channel: process.env.PLAYWRIGHT_CHANNEL},
  webServer: process.env.DEMO_URL ? undefined : {command: 'npm run preview', url: 'http://127.0.0.1:4173', reuseExistingServer: false},
});
