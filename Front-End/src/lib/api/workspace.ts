import { apiGet, apiPatch, apiPost, apiPut } from '@/lib/api/httpClient';
import type {
  MarkdownPage,
  PropertyKind,
  TeamMember,
  WorkspaceActivity,
  WorkspaceBlock,
  WorkspaceComment,
  WorkspaceDatabase,
} from '@/shared/types/workspace';

function documentPath(documentId: string, suffix: string) {
  return `/documents/${encodeURIComponent(documentId)}/${suffix}` as `/${string}`;
}

export async function listTeamMembers() {
  return (await apiGet<{ members: TeamMember[] }>('/team/members')).members;
}

export function getMarkdown(documentId: string) {
  return apiGet<MarkdownPage>(documentPath(documentId, 'markdown'));
}

export function saveMarkdown(documentId: string, source: string) {
  return apiPut<MarkdownPage>(documentPath(documentId, 'markdown'), { source });
}

export async function listDatabases(documentId: string) {
  return (await apiGet<{ databases: WorkspaceDatabase[] }>(documentPath(documentId, 'databases'))).databases;
}

export async function createDatabase(
  documentId: string,
  name: string,
  properties: Array<{ name: string; kind: PropertyKind; options?: string[] }>,
) {
  return (await apiPost<{ database: WorkspaceDatabase }>(documentPath(documentId, 'databases'), { name, properties })).database;
}

export async function createDatabaseRow(
  documentId: string,
  databaseId: string,
  values: Record<string, unknown>,
  blockId?: string,
) {
  return (await apiPost<{ database: WorkspaceDatabase }>(
    documentPath(documentId, `databases/${encodeURIComponent(databaseId)}/rows`),
    { values, block_id: blockId ?? null },
  )).database;
}

export async function listBlocks(documentId: string) {
  return (await apiGet<{ blocks: WorkspaceBlock[] }>(documentPath(documentId, 'blocks'))).blocks;
}

export async function createBlock(documentId: string, markdown: string) {
  return (await apiPost<{ block: WorkspaceBlock }>(documentPath(documentId, 'blocks'), { markdown })).block;
}

export async function updateBlockPermissions(
  documentId: string,
  blockId: string,
  permissions: { viewerIds: string[] | null; editorIds: string[] | null },
) {
  return (await apiPut<{ block: WorkspaceBlock }>(
    documentPath(documentId, `blocks/${encodeURIComponent(blockId)}/permissions`),
    { viewer_ids: permissions.viewerIds, editor_ids: permissions.editorIds },
  )).block;
}

export async function listComments(documentId: string) {
  return (await apiGet<{ comments: WorkspaceComment[] }>(documentPath(documentId, 'comments'))).comments;
}

export async function createComment(
  documentId: string,
  body: string,
  mentionIds: string[],
  blockId?: string,
) {
  return (await apiPost<{ comment: WorkspaceComment }>(documentPath(documentId, 'comments'), {
    body,
    mention_ids: mentionIds,
    block_id: blockId ?? null,
  })).comment;
}

export async function createReply(
  documentId: string,
  commentId: string,
  body: string,
  mentionIds: string[],
) {
  return (await apiPost<{ comment: WorkspaceComment }>(
    documentPath(documentId, `comments/${encodeURIComponent(commentId)}/replies`),
    { body, mention_ids: mentionIds },
  )).comment;
}

export async function setCommentResolved(documentId: string, commentId: string, resolved: boolean) {
  return (await apiPatch<{ comment: WorkspaceComment }>(
    documentPath(documentId, `comments/${encodeURIComponent(commentId)}`),
    { resolved },
  )).comment;
}

export async function listActivity(documentId: string) {
  return (await apiGet<{ activity: WorkspaceActivity[] }>(documentPath(documentId, 'activity'))).activity;
}
