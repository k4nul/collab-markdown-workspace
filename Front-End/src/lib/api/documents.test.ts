import { afterEach, describe, expect, it, vi } from 'vitest';

import {
  createBackendDocument,
  getBackendDocument,
  listBackendDocuments,
  listTrashedBackendDocuments,
  restoreBackendDocument,
  trashBackendDocument,
  updateBackendDocumentSecurity,
  updateBackendDocumentTitle,
} from './documents';

function jsonResponse(body: unknown, init?: ResponseInit) {
  return new Response(JSON.stringify(body), {
    status: 200,
    ...init,
    headers: {
      'Content-Type': 'application/json',
      ...(init?.headers ?? {}),
    },
  });
}

describe('document API client', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('lists backend documents as newest-first document summaries', async () => {
    const fetchMock = vi.fn().mockResolvedValue(
      jsonResponse({
        documents: [
          {
            id: '11111111-1111-4111-8111-111111111111',
            title: 'Older document',
            created_at: '2026-04-01T10:00:00.000Z',
            updated_at: '2026-04-01T10:00:00.000Z',
            preview: 'First line of older content.',
          },
          {
            id: '22222222-2222-4222-8222-222222222222',
            title: 'Newer document',
            created_at: '2026-04-02T10:00:00.000Z',
            updated_at: '2026-04-04T10:00:00.000Z',
            collaborator_count: 3,
            preview: 'First line of newer content.',
          },
        ],
      }),
    );
    vi.stubGlobal('fetch', fetchMock);

    await expect(listBackendDocuments()).resolves.toEqual([
      {
        id: '22222222-2222-4222-8222-222222222222',
        title: 'Newer document',
        summary: 'First line of newer content.',
        createdAt: '2026-04-02T10:00:00.000Z',
        updatedAt: '2026-04-04T10:00:00.000Z',
        collaborators: 3,
      },
      {
        id: '11111111-1111-4111-8111-111111111111',
        title: 'Older document',
        summary: 'First line of older content.',
        createdAt: '2026-04-01T10:00:00.000Z',
        updatedAt: '2026-04-01T10:00:00.000Z',
        collaborators: 0,
      },
    ]);
    expect(fetchMock).toHaveBeenCalledWith(
      expect.stringContaining('/api/documents'),
      expect.objectContaining({ credentials: 'include' }),
    );
  });

  it('uses neutral placeholders when list previews are unavailable or hidden', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue(
        jsonResponse({
          documents: [
            {
              id: '55555555-5555-4555-8555-555555555555',
              title: 'Hidden preview',
              created_at: '2026-04-01T10:00:00.000Z',
              updated_at: '2026-04-01T10:00:00.000Z',
              hide_preview: true,
              preview: 'Sensitive content that should not be shown.',
            },
            {
              id: '66666666-6666-4666-8666-666666666666',
              title: 'Missing preview',
              created_at: '2026-04-01T10:00:00.000Z',
              updated_at: '2026-04-01T10:00:00.000Z',
            },
          ],
        }),
      ),
    );

    await expect(listBackendDocuments()).resolves.toEqual(
      expect.arrayContaining([
        expect.objectContaining({
          id: '55555555-5555-4555-8555-555555555555',
          summary: 'Preview hidden',
        }),
        expect.objectContaining({
          id: '66666666-6666-4666-8666-666666666666',
          summary: 'No preview available',
        }),
      ]),
    );
  });

  it('normalizes list summaries from preview text before falling back to summary text', async () => {
    const longPreview = `${'Long preview text '.repeat(12)}tail`;
    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue(
        jsonResponse({
          documents: [
            {
              id: '10101010-1010-4010-8010-101010101010',
              title: 'Whitespace preview',
              created_at: '2026-04-01T10:00:00.000Z',
              updated_at: '2026-04-01T10:00:00.000Z',
              preview: '  First line\n\nsecond\tline  ',
              summary: 'Summary should not win.',
            },
            {
              id: '20202020-2020-4020-8020-202020202020',
              title: 'Summary fallback',
              created_at: '2026-04-01T10:00:00.000Z',
              updated_at: '2026-04-01T10:00:00.000Z',
              preview: '   ',
              summary: '  Summary\nfallback  ',
            },
            {
              id: '30303030-3030-4030-8030-303030303030',
              title: 'Long preview',
              created_at: '2026-04-01T10:00:00.000Z',
              updated_at: '2026-04-01T10:00:00.000Z',
              preview: longPreview,
            },
          ],
        }),
      ),
    );

    await expect(listBackendDocuments()).resolves.toEqual(
      expect.arrayContaining([
        expect.objectContaining({
          id: '10101010-1010-4010-8010-101010101010',
          summary: 'First line second line',
        }),
        expect.objectContaining({
          id: '20202020-2020-4020-8020-202020202020',
          summary: 'Summary fallback',
        }),
        expect.objectContaining({
          id: '30303030-3030-4030-8030-303030303030',
          summary: `${longPreview.slice(0, 177)}...`,
        }),
      ]),
    );
  });

  it('honors both hidden-preview flags and collaborator count aliases in list results', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue(
        jsonResponse({
          documents: [
            {
              id: '40404040-4040-4040-8040-404040404040',
              title: 'Legacy hidden flag',
              created_at: '2026-04-01T10:00:00.000Z',
              updated_at: '2026-04-01T10:00:00.000Z',
              preview_hidden: true,
              preview: 'Sensitive legacy preview.',
              collaborators: 5,
              collaborator_count: 2,
            },
            {
              id: '50505050-5050-4050-8050-505050505050',
              title: 'Count fallback',
              created_at: '2026-04-01T10:00:00.000Z',
              updated_at: '2026-04-01T10:00:00.000Z',
              preview: 'Visible preview.',
              collaborator_count: 4,
            },
          ],
        }),
      ),
    );

    await expect(listBackendDocuments()).resolves.toEqual(
      expect.arrayContaining([
        expect.objectContaining({
          id: '40404040-4040-4040-8040-404040404040',
          collaborators: 5,
          summary: 'Preview hidden',
        }),
        expect.objectContaining({
          id: '50505050-5050-4050-8050-505050505050',
          collaborators: 4,
          summary: 'Visible preview.',
        }),
      ]),
    );
  });

  it('keeps documents with invalid update timestamps behind dated documents', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue(
        jsonResponse({
          documents: [
            {
              id: '60606060-6060-4060-8060-606060606060',
              title: 'Undated draft',
              created_at: 'not-a-date',
              updated_at: 'not-a-date',
            },
            {
              id: '70707070-7070-4070-8070-707070707070',
              title: 'Recent draft',
              created_at: '2026-04-01T10:00:00.000Z',
              updated_at: '2026-04-06T10:00:00.000Z',
            },
          ],
        }),
      ),
    );

    await expect(listBackendDocuments()).resolves.toMatchObject([
      {
        id: '70707070-7070-4070-8070-707070707070',
        title: 'Recent draft',
      },
      {
        id: '60606060-6060-4060-8060-606060606060',
        title: 'Undated draft',
      },
    ]);
  });

  it('fetches one backend document through the session-authenticated client', async () => {
    const fetchMock = vi.fn().mockResolvedValue(
      jsonResponse({
        document: {
          id: '33333333-3333-4333-8333-333333333333',
          title: 'Loaded document',
          created_at: '2026-04-03T10:00:00.000Z',
          updated_at: '2026-04-03T10:05:00.000Z',
          hide_preview: true,
        },
      }),
    );
    vi.stubGlobal('fetch', fetchMock);

    await expect(
      getBackendDocument('33333333-3333-4333-8333-333333333333'),
    ).resolves.toEqual({
      id: '33333333-3333-4333-8333-333333333333',
      title: 'Loaded document',
      createdAt: '2026-04-03T10:00:00.000Z',
      updatedAt: '2026-04-03T10:05:00.000Z',
      hidePreview: true,
    });
    expect(fetchMock).toHaveBeenCalledWith(
      expect.stringContaining(
        '/api/documents/33333333-3333-4333-8333-333333333333',
      ),
      expect.objectContaining({
        credentials: 'include',
        headers: { Accept: 'application/json' },
      }),
    );
  });

  it('creates backend documents without storing a response credential in the browser', async () => {
    const fetchMock = vi.fn().mockResolvedValue(
      jsonResponse({
        credentials: { access_token: 'legacy-response-token' },
        document: {
          id: '44444444-4444-4444-8444-444444444444',
          title: 'Realtime draft',
          created_at: '2026-04-04T10:00:00.000Z',
          updated_at: '2026-04-04T10:00:00.000Z',
        },
      }),
    );
    vi.stubGlobal('fetch', fetchMock);

    await expect(createBackendDocument('Realtime draft')).resolves.toEqual({
      document: {
        id: '44444444-4444-4444-8444-444444444444',
        title: 'Realtime draft',
        createdAt: '2026-04-04T10:00:00.000Z',
        updatedAt: '2026-04-04T10:00:00.000Z',
        hidePreview: false,
      },
    });
    expect(
      window.localStorage.getItem('realtime-docs.document-credentials.v1'),
    ).toBeNull();
  });

  it('renames backend documents with the session-authenticated client', async () => {
    const fetchMock = vi.fn().mockResolvedValue(
      jsonResponse({
        document: {
          id: '55555555-5555-4555-8555-555555555555',
          title: 'Renamed draft',
          created_at: '2026-04-04T10:00:00.000Z',
          updated_at: '2026-04-04T10:05:00.000Z',
        },
      }),
    );
    vi.stubGlobal('fetch', fetchMock);

    await expect(
      updateBackendDocumentTitle(
        '55555555-5555-4555-8555-555555555555',
        'Renamed draft',
      ),
    ).resolves.toMatchObject({ title: 'Renamed draft' });
    expect(fetchMock).toHaveBeenCalledWith(
      expect.stringContaining(
        '/api/documents/55555555-5555-4555-8555-555555555555',
      ),
      expect.objectContaining({
        method: 'PATCH',
        credentials: 'include',
        body: JSON.stringify({ title: 'Renamed draft' }),
        headers: {
          Accept: 'application/json',
          'Content-Type': 'application/json',
        },
      }),
    );
  });

  it('encodes document ids before updating backend document security through the session client', async () => {
    const documentId = 'draft folder/one?rev=2';
    const fetchMock = vi.fn().mockResolvedValue(
      jsonResponse({
        document: {
          id: documentId,
          title: 'Encoded id draft',
          created_at: '2026-04-04T10:00:00.000Z',
          updated_at: '2026-04-04T10:05:00.000Z',
          hide_preview: false,
        },
      }),
    );
    vi.stubGlobal('fetch', fetchMock);

    await expect(
      updateBackendDocumentSecurity(documentId, { hidePreview: false }),
    ).resolves.toMatchObject({ id: documentId, hidePreview: false });
    expect(fetchMock).toHaveBeenCalledWith(
      expect.stringContaining(
        `/api/documents/${encodeURIComponent(documentId)}`,
      ),
      expect.objectContaining({
        method: 'PATCH',
        credentials: 'include',
        body: JSON.stringify({ hide_preview: false }),
      }),
    );
  });

  it('lists, trashes, and restores documents through recoverable endpoints', async () => {
    const document = {
      id: '88888888-8888-4888-8888-888888888888',
      title: 'Recoverable draft',
      created_at: '2026-08-14T01:00:00.000Z',
      updated_at: '2026-08-14T02:00:00.000Z',
      trashed_at: '2026-08-14T02:00:00.000Z',
      trashed_by: 'owner',
    };
    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce(jsonResponse({ documents: [document] }))
      .mockResolvedValueOnce(jsonResponse({ document }))
      .mockResolvedValueOnce(
        jsonResponse({
          document: { ...document, trashed_at: null, trashed_by: null },
        }),
      );
    vi.stubGlobal('fetch', fetchMock);

    await expect(listTrashedBackendDocuments()).resolves.toEqual([
      expect.objectContaining({
        id: document.id,
        trashedAt: document.trashed_at,
        trashedBy: 'owner',
      }),
    ]);
    await expect(trashBackendDocument(document.id)).resolves.toMatchObject({
      trashedAt: document.trashed_at,
    });
    await expect(restoreBackendDocument(document.id)).resolves.toEqual(
      expect.not.objectContaining({ trashedAt: expect.anything() }),
    );
    expect(fetchMock).toHaveBeenNthCalledWith(
      2,
      expect.stringContaining(`/api/documents/${document.id}`),
      expect.objectContaining({ method: 'DELETE', credentials: 'include' }),
    );
    expect(fetchMock).toHaveBeenNthCalledWith(
      3,
      expect.stringContaining(`/api/documents/${document.id}/restore`),
      expect.objectContaining({ method: 'POST', credentials: 'include' }),
    );
  });
});
