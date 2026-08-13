import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import * as workspaceApi from '@/lib/api/workspace';

import { WorkspaceTools } from './WorkspaceTools';

vi.mock('@/lib/api/workspace', () => ({
  createBlock: vi.fn(),
  createComment: vi.fn(),
  createDatabase: vi.fn(),
  createDatabaseRow: vi.fn(),
  createReply: vi.fn(),
  getMarkdown: vi.fn(),
  listActivity: vi.fn(),
  listBlocks: vi.fn(),
  listComments: vi.fn(),
  listDatabases: vi.fn(),
  listTeamMembers: vi.fn(),
  saveMarkdown: vi.fn(),
  setCommentResolved: vi.fn(),
  updateBlockPermissions: vi.fn(),
}));

const database = {
  id: 'database-1',
  document_id: 'document-1',
  name: 'Tasks',
  properties: [
    { id: 'text-1', name: 'Task', kind: 'text' as const, options: [] },
    { id: 'number-1', name: 'Points', kind: 'number' as const, options: [] },
    { id: 'select-1', name: 'Status', kind: 'select' as const, options: ['Todo', 'Done'] },
    { id: 'checkbox-1', name: 'Complete', kind: 'checkbox' as const, options: [] },
    { id: 'date-1', name: 'Due', kind: 'date' as const, options: [] },
  ],
  rows: [],
  created_at: '2026-08-13T00:00:00Z',
  created_by: 'owner',
};

describe('WorkspaceTools', () => {
  afterEach(cleanup);

  beforeEach(() => {
    vi.clearAllMocks();
    vi.mocked(workspaceApi.getMarkdown).mockResolvedValue({ source: '# Plan', updated_at: null, updated_by: null });
    vi.mocked(workspaceApi.listDatabases).mockResolvedValue([]);
    vi.mocked(workspaceApi.listBlocks).mockResolvedValue([]);
    vi.mocked(workspaceApi.listComments).mockResolvedValue([]);
    vi.mocked(workspaceApi.listActivity).mockResolvedValue([]);
    vi.mocked(workspaceApi.listTeamMembers).mockResolvedValue([{ id: 'owner' }, { id: 'teammate' }]);
    vi.mocked(workspaceApi.saveMarkdown).mockImplementation(async (_id, source) => ({ source, updated_at: '2026-08-13T00:00:00Z', updated_by: 'owner' }));
    vi.mocked(workspaceApi.createDatabase).mockResolvedValue(database);
    vi.mocked(workspaceApi.createBlock).mockResolvedValue({
      id: 'block-1', document_id: 'document-1', markdown: 'Private', permissions: { viewer_ids: null, editor_ids: null }, created_at: '2026-08-13T00:00:00Z', updated_at: '2026-08-13T00:00:00Z', created_by: 'owner',
    });
    vi.mocked(workspaceApi.createComment).mockResolvedValue({
      id: 'comment-1', document_id: 'document-1', block_id: null, author_id: 'owner', body: 'Review', mention_ids: ['teammate'], replies: [], resolved: false, created_at: '2026-08-13T00:00:00Z', resolved_at: null, resolved_by: null,
    });
  });

  it('loads every workspace boundary and saves sanitized Markdown source', async () => {
    render(<WorkspaceTools documentId="document-1" />);

    const source = await screen.findByLabelText('Canonical Markdown');
    fireEvent.change(source, { target: { value: '<script>alert(1)</script> **safe**' } });
    expect(screen.getByTestId('markdown-preview')).not.toContainHTML('<script>');
    expect(screen.getByTestId('markdown-preview')).toHaveTextContent('<script>alert(1)</script> safe');
    fireEvent.click(screen.getByRole('button', { name: 'Save Markdown' }));
    await waitFor(() => expect(workspaceApi.saveMarkdown).toHaveBeenCalledWith('document-1', '<script>alert(1)</script> **safe**'));

    expect(workspaceApi.listDatabases).toHaveBeenCalledWith('document-1');
    expect(workspaceApi.listBlocks).toHaveBeenCalledWith('document-1');
    expect(workspaceApi.listComments).toHaveBeenCalledWith('document-1');
    expect(workspaceApi.listActivity).toHaveBeenCalledWith('document-1');
  });

  it('exposes typed databases, mentions, and block restrictions as working controls', async () => {
    render(<WorkspaceTools documentId="document-1" />);
    await screen.findByLabelText('Canonical Markdown');

    fireEvent.click(screen.getByRole('tab', { name: 'databases' }));
    fireEvent.click(screen.getByRole('button', { name: 'Create typed database' }));
    await screen.findByRole('heading', { name: 'Tasks' });
    expect(workspaceApi.createDatabase).toHaveBeenCalledWith(
      'document-1',
      'Team tasks',
      expect.arrayContaining([
        expect.objectContaining({ kind: 'text' }),
        expect.objectContaining({ kind: 'number' }),
        expect.objectContaining({ kind: 'select' }),
        expect.objectContaining({ kind: 'checkbox' }),
        expect.objectContaining({ kind: 'date' }),
      ]),
    );

    fireEvent.click(screen.getByRole('tab', { name: 'discussion' }));
    fireEvent.change(screen.getByLabelText('Comment'), { target: { value: 'Review' } });
    fireEvent.change(screen.getByLabelText('Mention'), { target: { value: 'teammate' } });
    fireEvent.click(screen.getByRole('button', { name: 'Comment' }));
    await screen.findByText('@teammate');
    expect(workspaceApi.createComment).toHaveBeenCalledWith('document-1', 'Review', ['teammate']);

    fireEvent.click(screen.getByRole('tab', { name: 'permissions' }));
    fireEvent.click(screen.getByRole('button', { name: 'Create block' }));
    await screen.findByText('Private');
    expect(workspaceApi.createBlock).toHaveBeenCalledWith('document-1', '## Private block');
  });
});
