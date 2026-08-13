export type PropertyKind = 'text' | 'number' | 'select' | 'checkbox' | 'date';

export interface TeamMember {
  id: string;
}

export interface MarkdownPage {
  source: string;
  updated_at: string | null;
  updated_by: string | null;
}

export interface DatabaseProperty {
  id: string;
  name: string;
  kind: PropertyKind;
  options: string[];
}

export interface DatabaseRow {
  id: string;
  values: Record<string, unknown>;
  block_id: string | null;
  created_at: string;
  created_by: string;
}

export interface WorkspaceDatabase {
  id: string;
  document_id: string;
  name: string;
  properties: DatabaseProperty[];
  rows: DatabaseRow[];
  created_at: string;
  created_by: string;
}

export interface BlockPermissions {
  viewer_ids: string[] | null;
  editor_ids: string[] | null;
}

export interface WorkspaceBlock {
  id: string;
  document_id: string;
  markdown: string;
  permissions: BlockPermissions;
  created_at: string;
  updated_at: string;
  created_by: string;
}

export interface CommentReply {
  id: string;
  author_id: string;
  body: string;
  mention_ids: string[];
  created_at: string;
}

export interface WorkspaceComment {
  id: string;
  document_id: string;
  block_id: string | null;
  author_id: string;
  body: string;
  mention_ids: string[];
  replies: CommentReply[];
  resolved: boolean;
  created_at: string;
  resolved_at: string | null;
  resolved_by: string | null;
}

export interface WorkspaceActivity {
  id: string;
  document_id: string;
  block_id: string | null;
  actor_id: string;
  recipient_id: string | null;
  kind: string;
  created_at: string;
}
