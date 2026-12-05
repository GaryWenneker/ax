import { defineConfig, devices } from '@playwright/test';

import { e2eBackend, specsForBackend } from './e2e/backends';

// AX_E2E_BACKEND picks the specs (see e2e/backends.ts): `mocked` (the default) runs
// the specs that mock every API call against a Vite server this config starts;
// `live` and `all` need a running `ax web` and use AX_WEB_URL (default :7070).
const backend = e2eBackend(process.env.AX_E2E_BACKEND);
const MOCKED_URL = 'http://127.0.0.1:5190';
const externalUrl = process.env.AX_WEB_URL;
const baseURL = externalUrl ?? (backend === 'mocked' ? MOCKED_URL : 'http://127.0.0.1:7070');

export default defineConfig({
  testDir: './e2e',
  testMatch: specsForBackend(backend).map((file) => `**/${file}`),
  fullyParallel: false,
  forbidOnly: !!process.env.CI,
  retries: process.env.CI ? 1 : 0,
  workers: 1,
  reporter: [['list'], ['html', { open: 'never', outputFolder: 'playwright-report' }]],
  outputDir: 'test-results',
  // Mocked specs need only the UI. API calls a spec does not mock go to a closed
  // port and fail, so a run never reads from or writes to a real ax web.
  webServer:
    externalUrl || backend !== 'mocked'
      ? undefined
      : {
          command: 'npx vite --host 127.0.0.1 --port 5190 --strictPort',
          url: `${MOCKED_URL}/settings`,
          reuseExistingServer: !process.env.CI,
          timeout: 120_000,
          env: { AX_VITE_API_TARGET: 'http://127.0.0.1:9' },
        },
  use: {
    baseURL,
    launchOptions: process.env.AX_CHROME_EXECUTABLE ? { executablePath: process.env.AX_CHROME_EXECUTABLE } : {},
    trace: 'on-first-retry',
    screenshot: 'only-on-failure',
  },
  projects: [
    {
      name: 'mobile-chrome',
      use: {
        ...devices['Pixel 5'],
      },
    },
    {
      name: 'desktop-chrome',
      use: {
        ...devices['Desktop Chrome'],
        viewport: { width: 1280, height: 800 },
      },
    },
    {
      name: 'system-chrome',
      use: {
        channel: 'chrome',
        viewport: { width: 1280, height: 800 },
      },
    },
  ],
});
