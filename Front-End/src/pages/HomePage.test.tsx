import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { afterEach, describe, expect, it, vi } from 'vitest';

vi.mock('@/shared/config/env', () => ({
  appEnv: {
    apiBaseUrl: 'http://localhost:4000/api',
    wsUrl: 'ws://localhost:4000',
  },
}));

import { HomePage } from './HomePage';

function jsonResponse(body: unknown) {
  return new Response(JSON.stringify(body), {
    status: 200,
    headers: {
      'Content-Type': 'application/json',
    },
  });
}

describe('HomePage', () => {
  afterEach(() => {
    cleanup();
    window.localStorage.clear();
    vi.unstubAllGlobals();
  });

  it('renders fallback documents with user-facing unavailable messaging', async () => {
    vi.stubGlobal('fetch', vi.fn().mockRejectedValue(new Error('offline')));

    render(
      <MemoryRouter>
        <HomePage />
      </MemoryRouter>,
    );

    expect(
      screen.getByRole('heading', {
        name: /collaborative document workspace/i,
      }),
    ).toBeInTheDocument();
    expect(
      await screen.findByRole('heading', {
        name: /documents are temporarily unavailable/i,
      }),
    ).toBeInTheDocument();
    expect(screen.getByText(/offline/i)).toBeInTheDocument();
    expect(
      screen.getByRole('heading', { name: /moonlit recipe notes/i }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole('link', { name: /open sample editor/i }),
    ).not.toBeInTheDocument();
    expect(screen.queryByText(/using local sample/i)).not.toBeInTheDocument();
    expect(screen.queryByText(/source:/i)).not.toBeInTheDocument();
  });

  it('renders documents returned by the list API without source labels', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue(
        jsonResponse({
          documents: [
            {
              id: '55555555-5555-4555-8555-555555555555',
              title: 'Budget notes',
              created_at: '2026-04-05T10:00:00.000Z',
              updated_at: '2026-04-05T10:30:00.000Z',
              preview: 'Quarterly planning notes and edits.',
            },
          ],
        }),
      ),
    );

    render(
      <MemoryRouter>
        <HomePage />
      </MemoryRouter>,
    );

    expect(
      await screen.findByRole('heading', { name: /budget notes/i }),
    ).toBeInTheDocument();
    expect(screen.getByText(/1 document/i)).toBeInTheDocument();
    expect(
      screen.getByText(/quarterly planning notes and edits/i),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole('heading', { name: /moonlit recipe notes/i }),
    ).not.toBeInTheDocument();
    expect(screen.queryByText(/^Backend$/i)).not.toBeInTheDocument();
    expect(screen.queryByText(/source:/i)).not.toBeInTheDocument();
  });

  it('retries the document list through the same backend loading path', async () => {
    const fetchMock = vi
      .fn()
      .mockRejectedValueOnce(new Error('offline'))
      .mockResolvedValueOnce(
        jsonResponse({
          documents: [
            {
              id: '55555555-5555-4555-8555-555555555555',
              title: 'Budget notes',
              created_at: '2026-04-05T10:00:00.000Z',
              updated_at: '2026-04-05T10:30:00.000Z',
              preview: 'Quarterly planning notes and edits.',
            },
          ],
        }),
      );
    vi.stubGlobal('fetch', fetchMock);

    render(
      <MemoryRouter>
        <HomePage />
      </MemoryRouter>,
    );

    expect(
      await screen.findByRole('heading', {
        name: /documents are temporarily unavailable/i,
      }),
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /retry/i }));

    expect(
      await screen.findByRole('heading', { name: /budget notes/i }),
    ).toBeInTheDocument();
    expect(screen.getByText(/1 document/i)).toBeInTheDocument();
    expect(
      screen.queryByRole('heading', {
        name: /documents are temporarily unavailable/i,
      }),
    ).not.toBeInTheDocument();
    expect(fetchMock).toHaveBeenCalledTimes(2);
  });

  it('moves documents to trash and restores them from the trash view', async () => {
    const document = {
      id: '99999999-9999-4999-8999-999999999999',
      title: 'Recoverable notes',
      created_at: '2026-08-14T01:00:00.000Z',
      updated_at: '2026-08-14T02:00:00.000Z',
    };
    const trashed = {
      ...document,
      trashed_at: '2026-08-14T03:00:00.000Z',
      trashed_by: 'owner',
    };
    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce(jsonResponse({ documents: [document] }))
      .mockResolvedValueOnce(jsonResponse({ document: trashed }))
      .mockResolvedValueOnce(jsonResponse({ documents: [trashed] }))
      .mockResolvedValueOnce(jsonResponse({ document }))
      .mockResolvedValueOnce(jsonResponse({ documents: [document] }));
    vi.stubGlobal('fetch', fetchMock);

    render(
      <MemoryRouter>
        <HomePage />
      </MemoryRouter>,
    );

    expect(await screen.findByRole('heading', { name: 'Recoverable notes' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Move to trash' }));
    expect(await screen.findByRole('heading', { name: 'No documents yet' })).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'View trash' }));
    expect(await screen.findByRole('heading', { name: 'Recoverable notes' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Restore' }));
    expect(await screen.findByRole('heading', { name: 'Trash is empty' })).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'View documents' }));
    expect(await screen.findByRole('heading', { name: 'Recoverable notes' })).toBeInTheDocument();
    expect(fetchMock).toHaveBeenNthCalledWith(
      2,
      expect.stringContaining(`/api/documents/${document.id}`),
      expect.objectContaining({ method: 'DELETE' }),
    );
    expect(fetchMock).toHaveBeenNthCalledWith(
      4,
      expect.stringContaining(`/api/documents/${document.id}/restore`),
      expect.objectContaining({ method: 'POST' }),
    );
  });

  it('creates a backend document through the session client and opens it', async () => {
    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce(jsonResponse({ documents: [] }))
      .mockResolvedValueOnce(
        jsonResponse({
          document: {
            id: '77777777-7777-4777-8777-777777777777',
            title: 'Untitled document',
            created_at: '2026-04-05T10:00:00.000Z',
            updated_at: '2026-04-05T10:00:00.000Z',
          },
        }),
      );
    vi.stubGlobal('fetch', fetchMock);

    render(
      <MemoryRouter initialEntries={['/']}>
        <Routes>
          <Route element={<HomePage />} path="/" />
          <Route element={<div>Opened editor route</div>} path="/docs/:docId" />
        </Routes>
      </MemoryRouter>,
    );

    fireEvent.click(screen.getByRole('button', { name: /new document/i }));

    expect(await screen.findByText('Opened editor route')).toBeInTheDocument();
    expect(fetchMock).toHaveBeenLastCalledWith(
      'http://localhost:4000/api/documents',
      expect.objectContaining({
        body: JSON.stringify({ title: 'Untitled document' }),
        credentials: 'include',
        method: 'POST',
      }),
    );
    expect(
      window.localStorage.getItem('realtime-docs.document-credentials.v1'),
    ).toBeNull();
  });
});
