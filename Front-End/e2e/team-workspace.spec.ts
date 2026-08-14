import { expect, test } from '@playwright/test';

import { apiToken } from './constants';

async function signIn(page: import('@playwright/test').Page, userId: string) {
  await page.goto('/');
  await page.getByLabel('User ID').fill(userId);
  await page.getByLabel('Password').fill(apiToken);
  await page.getByRole('button', { name: 'Sign in' }).click();
  await expect(page.getByRole('button', { name: 'New document' })).toBeEnabled();
}

test('team workflow persists collaboration and enforces outsider denial', async ({ browser }) => {
  const ownerContext = await browser.newContext();
  const owner = await ownerContext.newPage();
  await signIn(owner, 'owner');
  await owner.getByRole('button', { name: 'New document' }).click();
  await expect(owner).toHaveURL(/\/docs\/[0-9a-f-]+$/);
  const documentUrl = owner.url();

  const editor = owner.locator('.ProseMirror');
  await expect(editor).toBeVisible();
  await editor.click();
  await owner.keyboard.press('Control+A');
  await owner.keyboard.type('Shared browser proof');
  await expect(owner.getByText('Realtime sync active').first()).toBeVisible();

  const teammateContext = await browser.newContext();
  const teammate = await teammateContext.newPage();
  await signIn(teammate, 'teammate');
  await teammate.goto(documentUrl);
  await expect(teammate.locator('.ProseMirror')).toContainText('Shared browser proof');
  await teammate.reload();
  await expect(teammate.locator('.ProseMirror')).toContainText('Shared browser proof');

  await owner.getByLabel('Canonical Markdown').fill(
    '# Release plan\n<script>alert(1)</script> **approved** [bad](javascript:alert(2))',
  );
  await expect(owner.getByTestId('markdown-preview')).toContainText('<script>alert(1)</script> approved bad');
  await expect(owner.getByTestId('markdown-preview').locator('script')).toHaveCount(0);
  await owner.getByRole('button', { name: 'Save Markdown' }).click();
  await expect(teammate.getByLabel('Canonical Markdown')).toHaveValue(/Release plan/);

  await owner.getByRole('tab', { name: 'databases' }).click();
  await owner.getByRole('button', { name: 'Create typed database' }).click();
  await expect(owner.getByRole('heading', { name: 'Team tasks' })).toBeVisible();
  const row = owner.locator('.database-row-form');
  await row.getByLabel('Task').fill('Ship verified flow');
  await row.getByLabel('Points').fill('8');
  await row.getByLabel('Status').selectOption('Done');
  await row.getByLabel('Complete').check();
  await row.getByLabel('Due').fill('2026-08-13T10:00');
  await row.getByRole('button', { name: 'Add row' }).click();
  await expect(owner.getByRole('cell', { name: 'Ship verified flow' })).toBeVisible();

  await owner.getByRole('tab', { name: 'discussion' }).click();
  await owner.getByLabel('Comment').fill('Please verify this plan');
  await owner.getByLabel('Mention').selectOption('teammate');
  await owner.getByRole('button', { name: 'Comment' }).click();
  const comment = owner.getByRole('article').filter({ hasText: 'Please verify this plan' });
  await expect(comment.getByText('@teammate')).toBeVisible();
  await comment.getByLabel('Reply to owner').fill('Verified');
  await comment.getByRole('button', { name: 'Reply' }).click();
  await expect(comment.getByText('Verified')).toBeVisible();
  await owner.getByRole('button', { name: 'Resolve' }).click();
  await expect(owner.getByText('Resolved')).toBeVisible();

  await owner.getByRole('tab', { name: 'permissions' }).click();
  await owner.getByRole('button', { name: 'Create block' }).click();
  await owner.getByLabel('Viewer for ## Private block').selectOption('teammate');
  await owner.getByRole('button', { name: 'Restrict' }).click();
  await expect(owner.getByText(/Restricted to/)).toContainText('teammate');

  await owner.getByRole('link', { name: 'Back to document list' }).click();
  await owner.getByRole('button', { name: 'Move to trash' }).click();
  await expect(owner.getByRole('heading', { name: 'No documents yet' })).toBeVisible();
  await owner.getByRole('button', { name: 'View trash' }).click();
  await expect(owner.getByRole('heading', { name: 'Untitled document' })).toBeVisible();
  await owner.getByRole('button', { name: 'Restore' }).click();
  await expect(owner.getByRole('heading', { name: 'Trash is empty' })).toBeVisible();
  await owner.getByRole('button', { name: 'View documents' }).click();
  await owner.getByRole('link', { name: 'Open document →' }).click();
  await expect(owner.getByLabel('Canonical Markdown')).toHaveValue(/Release plan/);
  await owner.getByRole('link', { name: 'Back to document list' }).click();
  await owner.getByRole('button', { name: 'Sign out' }).click();
  await expect(owner.getByRole('heading', { name: 'Sign in to your workspace' })).toBeVisible();
  await owner.goto(documentUrl);
  await expect(owner.getByRole('heading', { name: 'Document metadata unavailable' })).toBeVisible();

  const outsiderContext = await browser.newContext();
  const outsider = await outsiderContext.newPage();
  await signIn(outsider, 'outsider');
  await outsider.getByRole('button', { name: 'View trash' }).click();
  await expect(outsider.getByRole('heading', { name: 'Trash is empty' })).toBeVisible();
  await outsider.goto(documentUrl);
  await expect(outsider.getByRole('heading', { name: 'Document metadata unavailable' })).toBeVisible();
  await expect(outsider.getByLabel('Canonical Markdown')).toHaveCount(0);

  await outsiderContext.close();
  await teammateContext.close();
  await ownerContext.close();
});
