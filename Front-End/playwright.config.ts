import { defineConfig, devices } from '@playwright/test';

import { apiToken } from './e2e/constants';

const backendDataDirectory = process.env.COLLAB_E2E_DATA_DIR;
if (!backendDataDirectory) {
  throw new Error('COLLAB_E2E_DATA_DIR must be set by scripts/run-e2e.sh');
}

export default defineConfig({
  testDir: './e2e',
  outputDir: './test-results/artifacts',
  reporter: [['list']],
  timeout: 60_000,
  expect: { timeout: 10_000 },
  use: {
    baseURL: 'http://127.0.0.1:5173',
    trace: 'retain-on-failure',
  },
  projects: [
    {
      name: 'chromium',
      use: { ...devices['Desktop Chrome'] },
    },
  ],
  webServer: [
    {
      command: 'cargo run --offline',
      cwd: '../Back-End',
      env: {
        API_TOKEN: apiToken,
        COLLAB_DATA_DIR: backendDataDirectory,
        COLLAB_MEMBERS: 'owner:team-a,teammate:team-a,outsider:team-b',
        HOST: '127.0.0.1',
        PORT: '4000',
      },
      port: 4000,
      reuseExistingServer: false,
      timeout: 120_000,
    },
    {
      command: 'npm run dev -- --host 127.0.0.1',
      cwd: '.',
      port: 5173,
      reuseExistingServer: false,
      timeout: 120_000,
    },
  ],
});
