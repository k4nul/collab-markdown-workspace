import { useEffect, useMemo, useState } from 'react';
import type { FormEvent } from 'react';

import {
  createBlock,
  createComment,
  createDatabase,
  createDatabaseRow,
  createReply,
  getMarkdown,
  listActivity,
  listBlocks,
  listComments,
  listDatabases,
  listTeamMembers,
  saveMarkdown,
  setCommentResolved,
  updateBlockPermissions,
} from '@/lib/api/workspace';
import {
  connectCollaborationConnection,
  createCollaborationConnection,
  scheduleCollaborationConnectionDestroy,
} from '@/lib/collab/connection';
import { renderMarkdown } from '@/lib/markdown/renderMarkdown';
import { appEnv } from '@/shared/config/env';
import type {
  DatabaseProperty,
  TeamMember,
  WorkspaceActivity,
  WorkspaceBlock,
  WorkspaceComment,
  WorkspaceDatabase,
} from '@/shared/types/workspace';
import { Badge, Button, Card, ErrorState, LoadingState } from '@/shared/ui';

type WorkspaceTab = 'markdown' | 'databases' | 'discussion' | 'permissions';

interface WorkspaceToolsProps {
  documentId: string;
}

interface WorkspaceData {
  activity: WorkspaceActivity[];
  blocks: WorkspaceBlock[];
  comments: WorkspaceComment[];
  databases: WorkspaceDatabase[];
  markdown: string;
  members: TeamMember[];
}

const EMPTY_DATA: WorkspaceData = {
  activity: [],
  blocks: [],
  comments: [],
  databases: [],
  markdown: '',
  members: [],
};

function message(error: unknown) {
  return error instanceof Error ? error.message : 'The workspace request failed.';
}

function replaceById<T extends { id: string }>(items: T[], replacement: T) {
  return items.map((item) => (item.id === replacement.id ? replacement : item));
}

function valueForProperty(property: DatabaseProperty, value: string | boolean) {
  if (property.kind === 'checkbox') return Boolean(value);
  if (property.kind === 'number') return Number(value);
  if (property.kind === 'date') return new Date(String(value)).toISOString();
  return String(value);
}

export function WorkspaceTools({ documentId }: WorkspaceToolsProps) {
  const [activeTab, setActiveTab] = useState<WorkspaceTab>('markdown');
  const [data, setData] = useState<WorkspaceData>(EMPTY_DATA);
  const [loadState, setLoadState] = useState<'loading' | 'ready' | 'error'>('loading');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const markdownConnection = useMemo(
    () => createCollaborationConnection({ roomId: documentId, serverUrl: appEnv.wsUrl }),
    [documentId],
  );

  useEffect(() => {
    const markdown = markdownConnection.doc.getText('markdown');
    const applyRemoteMarkdown = () => {
      const source = markdown.toString();
      setData((current) =>
        current.markdown === source ? current : { ...current, markdown: source },
      );
    };
    markdown.observe(applyRemoteMarkdown);
    connectCollaborationConnection(markdownConnection);
    return () => {
      markdown.unobserve(applyRemoteMarkdown);
      scheduleCollaborationConnectionDestroy(markdownConnection);
    };
  }, [markdownConnection]);

  function updateCollaborativeMarkdown(source: string) {
    const markdown = markdownConnection.doc.getText('markdown');
    markdownConnection.doc.transact(() => {
      if (markdown.length > 0) markdown.delete(0, markdown.length);
      if (source) markdown.insert(0, source);
    });
    setData((current) => ({ ...current, markdown: source }));
  }

  useEffect(() => {
    let current = true;
    Promise.all([
      getMarkdown(documentId),
      listDatabases(documentId),
      listBlocks(documentId),
      listComments(documentId),
      listActivity(documentId),
      listTeamMembers(),
    ])
      .then(([markdown, databases, blocks, comments, activity, members]) => {
        if (!current) return;
        setData({ markdown: markdown.source, databases, blocks, comments, activity, members });
        setLoadState('ready');
      })
      .catch((cause: unknown) => {
        if (!current) return;
        setError(message(cause));
        setLoadState('error');
      });
    return () => {
      current = false;
    };
  }, [documentId]);

  async function run(action: () => Promise<void>) {
    setBusy(true);
    setError(null);
    try {
      await action();
    } catch (cause) {
      setError(message(cause));
    } finally {
      setBusy(false);
    }
  }

  if (loadState === 'loading') {
    return <LoadingState rows={3} title="Loading workspace tools" />;
  }

  if (loadState === 'error') {
    return <ErrorState title="Workspace tools unavailable" description={error ?? 'Unable to load workspace data.'} />;
  }

  return (
    <Card className="workspace-tools">
      <header className="workspace-tools__header">
        <div>
          <p className="section-kicker">Structured workspace</p>
          <h2>Markdown, data, discussions, and access</h2>
        </div>
        <Badge tone="success">Team private</Badge>
      </header>
      <div className="workspace-tabs" role="tablist" aria-label="Workspace tools">
        {(['markdown', 'databases', 'discussion', 'permissions'] as const).map((tab) => (
          <button
            aria-selected={activeTab === tab}
            className="workspace-tab"
            key={tab}
            role="tab"
            type="button"
            onClick={() => setActiveTab(tab)}
          >
            {tab}
          </button>
        ))}
      </div>
      {error ? <p className="error-copy" role="alert">{error}</p> : null}
      {activeTab === 'markdown' ? (
        <MarkdownPanel
          busy={busy}
          source={data.markdown}
          onChange={updateCollaborativeMarkdown}
          onSave={() => run(async () => {
            const saved = await saveMarkdown(documentId, data.markdown);
            const activity = await listActivity(documentId);
            setData((current) => ({ ...current, markdown: saved.source, activity }));
          })}
        />
      ) : null}
      {activeTab === 'databases' ? (
        <DatabasePanel
          busy={busy}
          databases={data.databases}
          onCreate={(name) => run(async () => {
            const database = await createDatabase(documentId, name, [
              { name: 'Task', kind: 'text' },
              { name: 'Points', kind: 'number' },
              { name: 'Status', kind: 'select', options: ['Todo', 'Doing', 'Done'] },
              { name: 'Complete', kind: 'checkbox' },
              { name: 'Due', kind: 'date' },
            ]);
            setData((current) => ({ ...current, databases: [...current.databases, database] }));
          })}
          onCreateRow={(database, values) => run(async () => {
            const updated = await createDatabaseRow(documentId, database.id, values);
            setData((current) => ({ ...current, databases: replaceById(current.databases, updated) }));
          })}
        />
      ) : null}
      {activeTab === 'discussion' ? (
        <DiscussionPanel
          busy={busy}
          comments={data.comments}
          activity={data.activity}
          members={data.members}
          onComment={(body, mentionIds) => run(async () => {
            const comment = await createComment(documentId, body, mentionIds);
            const activity = await listActivity(documentId);
            setData((current) => ({ ...current, comments: [...current.comments, comment], activity }));
          })}
          onReply={(commentId, body) => run(async () => {
            const comment = await createReply(documentId, commentId, body, []);
            setData((current) => ({ ...current, comments: replaceById(current.comments, comment) }));
          })}
          onResolve={(comment) => run(async () => {
            const updated = await setCommentResolved(documentId, comment.id, !comment.resolved);
            setData((current) => ({ ...current, comments: replaceById(current.comments, updated) }));
          })}
        />
      ) : null}
      {activeTab === 'permissions' ? (
        <PermissionPanel
          blocks={data.blocks}
          busy={busy}
          members={data.members}
          onCreate={(markdown) => run(async () => {
            const block = await createBlock(documentId, markdown);
            setData((current) => ({ ...current, blocks: [...current.blocks, block] }));
          })}
          onRestrict={(block, memberId) => run(async () => {
            const updated = await updateBlockPermissions(documentId, block.id, {
              viewerIds: [block.created_by, memberId],
              editorIds: [block.created_by],
            });
            setData((current) => ({ ...current, blocks: replaceById(current.blocks, updated) }));
          })}
        />
      ) : null}
    </Card>
  );
}

function MarkdownPanel({ busy, source, onChange, onSave }: { busy: boolean; source: string; onChange: (source: string) => void; onSave: () => void }) {
  const preview = useMemo(() => renderMarkdown(source), [source]);
  return (
    <section className="workspace-panel" role="tabpanel">
      <div className="markdown-grid">
        <label>
          <span>Canonical Markdown</span>
          <textarea aria-label="Canonical Markdown" rows={12} value={source} onChange={(event) => onChange(event.target.value)} />
        </label>
        <div>
          <span>Sanitized preview</span>
          <div className="markdown-preview" data-testid="markdown-preview" dangerouslySetInnerHTML={{ __html: preview }} />
        </div>
      </div>
      <Button disabled={busy} onClick={onSave}>{busy ? 'Saving...' : 'Save Markdown'}</Button>
    </section>
  );
}

function DatabasePanel({ busy, databases, onCreate, onCreateRow }: { busy: boolean; databases: WorkspaceDatabase[]; onCreate: (name: string) => void; onCreateRow: (database: WorkspaceDatabase, values: Record<string, unknown>) => void }) {
  const [name, setName] = useState('Team tasks');
  return (
    <section className="workspace-panel" role="tabpanel">
      <form className="workspace-inline-form" onSubmit={(event) => { event.preventDefault(); onCreate(name); }}>
        <label><span>Database name</span><input required value={name} onChange={(event) => setName(event.target.value)} /></label>
        <Button disabled={busy} type="submit">Create typed database</Button>
      </form>
      {databases.map((database) => <DatabaseTable database={database} busy={busy} key={database.id} onCreateRow={onCreateRow} />)}
      {databases.length === 0 ? <p className="muted">No databases yet.</p> : null}
    </section>
  );
}

function DatabaseTable({ database, busy, onCreateRow }: { database: WorkspaceDatabase; busy: boolean; onCreateRow: (database: WorkspaceDatabase, values: Record<string, unknown>) => void }) {
  const [draft, setDraft] = useState<Record<string, string | boolean>>({});
  function submit(event: FormEvent) {
    event.preventDefault();
    const values = Object.fromEntries(database.properties.map((property) => [property.id, valueForProperty(property, draft[property.id] ?? (property.kind === 'checkbox' ? false : ''))]));
    onCreateRow(database, values);
  }
  return (
    <div className="database-card">
      <h3>{database.name}</h3>
      <div className="database-scroll"><table><thead><tr>{database.properties.map((property) => <th key={property.id}>{property.name}</th>)}</tr></thead><tbody>{database.rows.map((row) => <tr key={row.id}>{database.properties.map((property) => <td key={property.id}>{String(row.values[property.id] ?? '')}</td>)}</tr>)}</tbody></table></div>
      <form className="database-row-form" onSubmit={submit}>
        {database.properties.map((property) => (
          <label key={property.id}><span>{property.name}</span>
            {property.kind === 'select' ? <select required value={String(draft[property.id] ?? '')} onChange={(event) => setDraft((current) => ({ ...current, [property.id]: event.target.value }))}><option value="">Select</option>{property.options.map((option) => <option key={option}>{option}</option>)}</select>
              : property.kind === 'checkbox' ? <input checked={Boolean(draft[property.id])} type="checkbox" onChange={(event) => setDraft((current) => ({ ...current, [property.id]: event.target.checked }))} />
                : <input required type={property.kind === 'number' ? 'number' : property.kind === 'date' ? 'datetime-local' : 'text'} value={String(draft[property.id] ?? '')} onChange={(event) => setDraft((current) => ({ ...current, [property.id]: event.target.value }))} />}
          </label>
        ))}
        <Button disabled={busy} type="submit">Add row</Button>
      </form>
    </div>
  );
}

function DiscussionPanel({ activity, busy, comments, members, onComment, onReply, onResolve }: { activity: WorkspaceActivity[]; busy: boolean; comments: WorkspaceComment[]; members: TeamMember[]; onComment: (body: string, mentions: string[]) => void; onReply: (commentId: string, body: string) => void; onResolve: (comment: WorkspaceComment) => void }) {
  const [body, setBody] = useState('');
  const [mention, setMention] = useState('');
  const [replies, setReplies] = useState<Record<string, string>>({});
  return (
    <section className="workspace-panel" role="tabpanel">
      <form className="workspace-inline-form" onSubmit={(event) => { event.preventDefault(); onComment(body, mention ? [mention] : []); setBody(''); }}>
        <label><span>Comment</span><input required value={body} onChange={(event) => setBody(event.target.value)} /></label>
        <label><span>Mention</span><select value={mention} onChange={(event) => setMention(event.target.value)}><option value="">No mention</option>{members.map((member) => <option key={member.id} value={member.id}>@{member.id}</option>)}</select></label>
        <Button disabled={busy} type="submit">Comment</Button>
      </form>
      <div className="comment-list">{comments.map((comment) => (
        <article className="comment-card" key={comment.id}>
          <header><strong>{comment.author_id}</strong><Badge tone={comment.resolved ? 'success' : 'warning'}>{comment.resolved ? 'Resolved' : 'Open'}</Badge></header>
          <p>{comment.body}</p>
          {comment.mention_ids.map((id) => <span className="mention" key={id}>@{id}</span>)}
          {comment.replies.map((reply) => <p className="comment-reply" key={reply.id}><strong>{reply.author_id}</strong> {reply.body}</p>)}
          <form className="workspace-inline-form" onSubmit={(event) => { event.preventDefault(); const reply = replies[comment.id]?.trim(); if (reply) { onReply(comment.id, reply); setReplies((current) => ({ ...current, [comment.id]: '' })); } }}>
            <input aria-label={`Reply to ${comment.author_id}`} value={replies[comment.id] ?? ''} onChange={(event) => setReplies((current) => ({ ...current, [comment.id]: event.target.value }))} />
            <Button disabled={busy} size="sm" type="submit">Reply</Button>
            <Button disabled={busy} size="sm" type="button" variant="secondary" onClick={() => onResolve(comment)}>{comment.resolved ? 'Reopen' : 'Resolve'}</Button>
          </form>
        </article>
      ))}</div>
      <section aria-label="Activity inbox">
        <h3>Activity inbox</h3>
        {activity.length === 0 ? <p className="muted">No activity yet.</p> : activity.map((item) => <p key={item.id}><Badge>{item.kind}</Badge> {item.actor_id}{item.recipient_id ? ` mentioned @${item.recipient_id}` : ''}</p>)}
      </section>
    </section>
  );
}

function PermissionPanel({ blocks, busy, members, onCreate, onRestrict }: { blocks: WorkspaceBlock[]; busy: boolean; members: TeamMember[]; onCreate: (markdown: string) => void; onRestrict: (block: WorkspaceBlock, memberId: string) => void }) {
  const [markdown, setMarkdown] = useState('## Private block');
  const [selected, setSelected] = useState<Record<string, string>>({});
  return (
    <section className="workspace-panel" role="tabpanel">
      <form className="workspace-inline-form" onSubmit={(event) => { event.preventDefault(); onCreate(markdown); }}><label><span>Block Markdown</span><input required value={markdown} onChange={(event) => setMarkdown(event.target.value)} /></label><Button disabled={busy} type="submit">Create block</Button></form>
      {blocks.map((block) => <article className="permission-card" key={block.id}><div><strong>{block.markdown}</strong><p className="muted">{block.permissions.viewer_ids ? `Restricted to ${block.permissions.viewer_ids.join(', ')}` : 'Inherits document access'}</p></div><select aria-label={`Viewer for ${block.markdown}`} value={selected[block.id] ?? ''} onChange={(event) => setSelected((current) => ({ ...current, [block.id]: event.target.value }))}><option value="">Choose viewer</option>{members.filter((member) => member.id !== block.created_by).map((member) => <option key={member.id} value={member.id}>{member.id}</option>)}</select><Button disabled={busy || !selected[block.id]} size="sm" onClick={() => onRestrict(block, selected[block.id] ?? '')}>Restrict</Button></article>)}
    </section>
  );
}
