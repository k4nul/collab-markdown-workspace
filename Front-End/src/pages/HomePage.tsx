import { useCallback, useEffect, useMemo, useState } from 'react';
import type { FormEvent } from 'react';
import { Link, useNavigate } from 'react-router-dom';

import {
  createBackendDocument,
  listBackendDocuments,
  listTrashedBackendDocuments,
  restoreBackendDocument,
  trashBackendDocument,
} from '@/lib/api/documents';
import { login, logout } from '@/lib/api/session';
import { mockDocuments } from '@/features/documents/mockDocuments';
import { appEnv } from '@/shared/config/env';
import type { DocumentSummary } from '@/shared/types/document';
import {
  Badge,
  Button,
  Card,
  EmptyState,
  ErrorState,
  LoadingState,
  SearchInput,
  ScrollArea,
} from '@/shared/ui';
import { PageLayout } from '@/shared/ui/PageLayout';

function formatUpdatedAt(value: string) {
  const date = new Date(value);

  if (Number.isNaN(date.getTime())) {
    return value;
  }

  return date.toLocaleDateString(undefined, {
    month: 'short',
    day: 'numeric',
    year: 'numeric',
  });
}

function getErrorMessage(error: unknown, fallback: string) {
  return error instanceof Error ? error.message : fallback;
}

function formatDocumentCount(count: number) {
  return `${count} document${count === 1 ? '' : 's'}`;
}

function formatCollaborators(count: number) {
  return `${count} collaborator${count === 1 ? '' : 's'}`;
}

type DocumentListStatus = 'loading' | 'ready' | 'fallback';

type ResolvedDocumentList = {
  documents: DocumentSummary[];
  error: string | null;
  status: Exclude<DocumentListStatus, 'loading'>;
};

async function resolveDocumentList(
  loader: () => Promise<DocumentSummary[]> = listBackendDocuments,
  fallbackDocuments: DocumentSummary[] = mockDocuments,
): Promise<ResolvedDocumentList> {
  try {
    return {
      documents: await loader(),
      error: null,
      status: 'ready',
    };
  } catch (error) {
    return {
      documents: fallbackDocuments,
      error: getErrorMessage(error, 'Unable to load documents.'),
      status: 'fallback',
    };
  }
}

export function HomePage() {
  const navigate = useNavigate();
  const [documents, setDocuments] = useState<DocumentSummary[]>([]);
  const [listStatus, setListStatus] = useState<DocumentListStatus>('loading');
  const [listError, setListError] = useState<string | null>(null);
  const [createError, setCreateError] = useState<string | null>(null);
  const [documentActionError, setDocumentActionError] = useState<string | null>(null);
  const [isCreating, setIsCreating] = useState(false);
  const [pendingDocumentId, setPendingDocumentId] = useState<string | null>(null);
  const [showTrash, setShowTrash] = useState(false);
  const [isSigningIn, setIsSigningIn] = useState(false);
  const [isSigningOut, setIsSigningOut] = useState(false);
  const [loginError, setLoginError] = useState<string | null>(null);
  const [loginForm, setLoginForm] = useState({ password: '', userId: 'local-admin' });
  const [searchQuery, setSearchQuery] = useState('');
  const canCreateBackendDocument = useMemo(
    () => Boolean(appEnv.apiBaseUrl && appEnv.wsUrl),
    [],
  );
  const filteredDocuments = useMemo(() => {
    const query = searchQuery.trim().toLowerCase();

    if (!query) {
      return documents;
    }

    return documents.filter((document) =>
      [document.title, document.summary]
        .join(' ')
        .toLowerCase()
        .includes(query),
    );
  }, [documents, searchQuery]);
  const listStatusLabel =
    listStatus === 'loading'
      ? `Loading ${showTrash ? 'trash' : 'documents'}`
      : showTrash
        ? `${documents.length} trashed document${documents.length === 1 ? '' : 's'}`
        : formatDocumentCount(documents.length);

  const applyDocumentList = useCallback((nextList: ResolvedDocumentList) => {
    setDocuments(nextList.documents);
    setListError(nextList.error);
    setListStatus(nextList.status);
  }, []);

  const loadDocuments = useCallback(async (trash = false) => {
    setListStatus('loading');
    applyDocumentList(
      await resolveDocumentList(
        trash ? listTrashedBackendDocuments : listBackendDocuments,
        trash ? [] : mockDocuments,
      ),
    );
  }, [applyDocumentList]);

  useEffect(() => {
    let isCurrent = true;

    void resolveDocumentList().then((nextList) => {
      if (isCurrent) {
        applyDocumentList(nextList);
      }
    });

    return () => {
      isCurrent = false;
    };
  }, [applyDocumentList]);

  async function handleCreateBackendDocument() {
    setCreateError(null);
    setIsCreating(true);

    try {
      const { document } = await createBackendDocument('Untitled document');
      navigate(`/docs/${document.id}`);
    } catch (error) {
      setCreateError(
        error instanceof Error ? error.message : 'Unable to create a document.',
      );
    } finally {
      setIsCreating(false);
    }
  }

  async function handleLogin(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setIsSigningIn(true);
    setLoginError(null);
    try {
      await login(loginForm.userId, loginForm.password);
      setLoginForm((current) => ({ ...current, password: '' }));
      setShowTrash(false);
      await loadDocuments(false);
    } catch (error) {
      setLoginError(getErrorMessage(error, 'Unable to sign in.'));
    } finally {
      setIsSigningIn(false);
    }
  }

  async function handleListModeChange() {
    const nextShowTrash = !showTrash;
    setShowTrash(nextShowTrash);
    setSearchQuery('');
    setDocumentActionError(null);
    await loadDocuments(nextShowTrash);
  }

  async function handleTrash(documentId: string) {
    setPendingDocumentId(documentId);
    setDocumentActionError(null);
    try {
      await trashBackendDocument(documentId);
      setDocuments((current) => current.filter((document) => document.id !== documentId));
    } catch (error) {
      setDocumentActionError(getErrorMessage(error, 'Unable to move the document to trash.'));
    } finally {
      setPendingDocumentId(null);
    }
  }

  async function handleRestore(documentId: string) {
    setPendingDocumentId(documentId);
    setDocumentActionError(null);
    try {
      await restoreBackendDocument(documentId);
      setDocuments((current) => current.filter((document) => document.id !== documentId));
    } catch (error) {
      setDocumentActionError(getErrorMessage(error, 'Unable to restore the document.'));
    } finally {
      setPendingDocumentId(null);
    }
  }

  async function handleLogout() {
    setIsSigningOut(true);
    try {
      await logout();
      setDocuments([]);
      setListError('Sign in to access private team documents.');
      setListStatus('fallback');
    } catch (error) {
      setListError(getErrorMessage(error, 'Unable to sign out.'));
    } finally {
      setIsSigningOut(false);
    }
  }

  return (
    <PageLayout
      eyebrow="Documents"
      title="Collaborative document workspace"
      description="Create, reopen, and review shared documents from one focused workspace."
      actions={
        <>
          {canCreateBackendDocument && !showTrash ? (
            <Button
              disabled={isCreating}
              type="button"
              onClick={handleCreateBackendDocument}
            >
              {isCreating ? 'Creating document...' : 'New document'}
            </Button>
          ) : null}
          {listStatus !== 'loading' ? (
            <Button
              type="button"
              variant="secondary"
              onClick={() => void handleListModeChange()}
            >
              {showTrash ? 'View documents' : 'View trash'}
            </Button>
          ) : null}
          {listStatus === 'ready' ? (
            <Button
              disabled={isSigningOut}
              type="button"
              variant="secondary"
              onClick={() => void handleLogout()}
            >
              {isSigningOut ? 'Signing out...' : 'Sign out'}
            </Button>
          ) : null}
        </>
      }
    >
      {createError ? (
        <ErrorState
          description={createError}
          title="Unable to create document"
        />
      ) : null}

      {documentActionError ? (
        <ErrorState
          description={documentActionError}
          title="Unable to update document"
        />
      ) : null}

      {listError ? (
        <Card>
          <form className="credential-form" onSubmit={handleLogin}>
            <p className="section-kicker">Team session</p>
            <h2>Sign in to your workspace</h2>
            <label className="credential-form__field">
              <span>User ID</span>
              <input
                autoComplete="username"
                value={loginForm.userId}
                onChange={(event) =>
                  setLoginForm((current) => ({ ...current, userId: event.target.value }))
                }
              />
            </label>
            <label className="credential-form__field">
              <span>Password</span>
              <input
                autoComplete="current-password"
                type="password"
                value={loginForm.password}
                onChange={(event) =>
                  setLoginForm((current) => ({ ...current, password: event.target.value }))
                }
              />
            </label>
            {loginError ? <p className="error-copy">{loginError}</p> : null}
            <Button disabled={isSigningIn} type="submit">
              {isSigningIn ? 'Signing in...' : 'Sign in'}
            </Button>
          </form>
        </Card>
      ) : null}

      <Card className="document-toolbar">
        <div>
          <p className="section-kicker">Documents</p>
          <h2>{showTrash ? 'Trash' : 'Recent documents'}</h2>
          <p className="muted">
            {showTrash
              ? 'Restore team documents without losing their content or collaboration history.'
              : 'Search and reopen the documents you have been working on.'}
          </p>
        </div>
        <div className="document-toolbar__controls">
          <SearchInput
            aria-label="Search documents"
            label="Search"
            placeholder={showTrash ? 'Search trash' : 'Search by title or preview'}
            value={searchQuery}
            onChange={(event) => setSearchQuery(event.target.value)}
          />
          <Badge tone={listStatus === 'fallback' ? 'warning' : 'neutral'}>
            {listStatusLabel}
          </Badge>
        </div>
      </Card>

      {listError ? (
        <ErrorState
          action={
            <Button variant="secondary" onClick={() => void loadDocuments()}>
              Retry
            </Button>
          }
          description={`${listError} Try again to refresh your recent documents.`}
          title="Documents are temporarily unavailable"
        />
      ) : null}

      {listStatus === 'loading' ? (
        <LoadingState rows={3} title="Loading documents" />
      ) : filteredDocuments.length === 0 ? (
        <EmptyState
          action={
            searchQuery ? (
              <Button variant="secondary" onClick={() => setSearchQuery('')}>
                Clear search
              </Button>
            ) : canCreateBackendDocument && !showTrash ? (
              <Button onClick={handleCreateBackendDocument}>
                Create document
              </Button>
            ) : null
          }
          description={
            searchQuery
              ? 'No documents match the current search. Try a different title or preview.'
              : showTrash
                ? 'Documents moved to trash will appear here until restored.'
                : 'Create a document to start writing with your team.'
          }
          title={
            searchQuery
              ? 'No matching documents'
              : showTrash
                ? 'Trash is empty'
                : 'No documents yet'
          }
        />
      ) : (
        <ScrollArea className="document-list-scroll">
          <section className="document-grid" aria-label="Document list">
            {filteredDocuments.map((document) => (
              <article key={document.id} className="document-card">
                <span className="document-card__topline">
                  <Badge>
                    {formatCollaborators(document.collaborators)}
                  </Badge>
                </span>
                <span className="document-card__body">
                  <h2 className="document-card__title">{document.title}</h2>
                  <span className="document-card__summary">
                    {document.summary}
                  </span>
                </span>
                <span className="document-card__meta">
                  <span>Updated {formatUpdatedAt(document.updatedAt)}</span>
                  {document.createdAt ? (
                    <span>Created {formatUpdatedAt(document.createdAt)}</span>
                  ) : null}
                </span>
                <span className="document-card__footer">
                  {showTrash ? (
                    <>
                      <span>
                        Trashed {formatUpdatedAt(document.trashedAt ?? document.updatedAt)}
                      </span>
                      <Button
                        disabled={pendingDocumentId === document.id}
                        size="sm"
                        variant="secondary"
                        onClick={() => void handleRestore(document.id)}
                      >
                        {pendingDocumentId === document.id ? 'Restoring...' : 'Restore'}
                      </Button>
                    </>
                  ) : (
                    <>
                      <Link to={`/docs/${document.id}`}>Open document →</Link>
                      <Button
                        disabled={pendingDocumentId === document.id}
                        size="sm"
                        variant="secondary"
                        onClick={() => void handleTrash(document.id)}
                      >
                        {pendingDocumentId === document.id ? 'Moving...' : 'Move to trash'}
                      </Button>
                    </>
                  )}
                </span>
              </article>
            ))}
          </section>
        </ScrollArea>
      )}
    </PageLayout>
  );
}
