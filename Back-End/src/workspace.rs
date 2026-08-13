use std::collections::{HashMap, HashSet};

use axum::{
    Json, Router,
    extract::{
        Extension, Path, Query, State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    http::{HeaderMap, StatusCode},
    middleware::{self, Next},
    response::IntoResponse,
    routing::{get, patch, post, put},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;
use yrs::{
    GetString, ReadTxn, Text, Transact, Update,
    sync::{Message as YjsMessage, SyncMessage},
    updates::{decoder::Decode, encoder::Encode},
};

use super::{
    ApiError, AppState, MAX_PENDING_ROOM_MESSAGES, Member, Session, authorized_document,
    document_from_snapshot, require_allowed_websocket_origin, require_session,
};
use tokio::sync::mpsc;

const MAX_MARKDOWN_BYTES: usize = 256 * 1024;
const MAX_TEXT_BYTES: usize = 16 * 1024;
const MAX_PROPERTIES: usize = 64;
const MAX_ROWS: usize = 10_000;

pub(crate) fn routes(state: AppState) -> Router<AppState> {
    Router::new()
        .route("/api/team/members", get(list_team_members))
        .route("/api/search", get(search_workspace))
        .route(
            "/api/documents/{document_id}/markdown",
            get(get_markdown).put(put_markdown),
        )
        .route(
            "/api/documents/{document_id}/databases",
            get(list_databases).post(create_database),
        )
        .route(
            "/api/documents/{document_id}/databases/{database_id}/rows",
            post(create_database_row),
        )
        .route(
            "/api/documents/{document_id}/blocks",
            get(list_blocks).post(create_block),
        )
        .route(
            "/api/documents/{document_id}/blocks/{block_id}",
            patch(update_block),
        )
        .route(
            "/api/documents/{document_id}/blocks/{block_id}/permissions",
            put(update_block_permissions),
        )
        .route(
            "/api/documents/{document_id}/comments",
            get(list_comments).post(create_comment),
        )
        .route(
            "/api/documents/{document_id}/comments/{comment_id}/replies",
            post(create_reply),
        )
        .route(
            "/api/documents/{document_id}/comments/{comment_id}",
            patch(resolve_comment),
        )
        .route("/api/documents/{document_id}/activity", get(list_activity))
        .merge(
            Router::new()
                .route(
                    "/ws/{document_id}/blocks/{block_id}",
                    get(connect_block_socket),
                )
                .route_layer(middleware::from_fn_with_state(
                    state,
                    authorize_block_websocket,
                )),
        )
}

#[derive(Clone, Default, Deserialize, Serialize)]
pub(crate) struct WorkspaceData {
    markdown: HashMap<Uuid, MarkdownMetadata>,
    databases: HashMap<Uuid, Database>,
    blocks: HashMap<Uuid, Block>,
    comments: HashMap<Uuid, Comment>,
    activity: Vec<Activity>,
}

#[derive(Clone, Deserialize, Serialize)]
struct MarkdownMetadata {
    updated_at: DateTime<Utc>,
    updated_by: String,
}

#[derive(Serialize)]
struct TeamMember {
    id: String,
}

#[derive(Serialize)]
struct TeamMembersResponse {
    members: Vec<TeamMember>,
}

#[derive(Serialize)]
struct MarkdownResponse {
    source: String,
    updated_at: Option<DateTime<Utc>>,
    updated_by: Option<String>,
}

#[derive(Deserialize)]
struct PutMarkdownRequest {
    source: String,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum PropertyKind {
    Text,
    Number,
    Select,
    Checkbox,
    Date,
}

#[derive(Clone, Deserialize, Serialize)]
struct DatabaseProperty {
    id: Uuid,
    name: String,
    kind: PropertyKind,
    #[serde(default)]
    options: Vec<String>,
}

#[derive(Clone, Deserialize, Serialize)]
struct DatabaseRow {
    id: Uuid,
    values: HashMap<Uuid, Value>,
    block_id: Option<Uuid>,
    created_at: DateTime<Utc>,
    created_by: String,
}

#[derive(Clone, Deserialize, Serialize)]
struct Database {
    id: Uuid,
    document_id: Uuid,
    name: String,
    properties: Vec<DatabaseProperty>,
    rows: Vec<DatabaseRow>,
    created_at: DateTime<Utc>,
    created_by: String,
}

#[derive(Deserialize)]
struct NewDatabaseProperty {
    name: String,
    kind: PropertyKind,
    #[serde(default)]
    options: Vec<String>,
}

#[derive(Deserialize)]
struct CreateDatabaseRequest {
    name: String,
    properties: Vec<NewDatabaseProperty>,
}

#[derive(Deserialize)]
struct CreateDatabaseRowRequest {
    values: HashMap<Uuid, Value>,
    block_id: Option<Uuid>,
}

#[derive(Serialize)]
struct DatabasesResponse {
    databases: Vec<Database>,
}

#[derive(Serialize)]
struct DatabaseResponse {
    database: Database,
}

#[derive(Clone, Default, Deserialize, Serialize)]
struct BlockPermissions {
    viewer_ids: Option<Vec<String>>,
    editor_ids: Option<Vec<String>>,
}

#[derive(Clone, Deserialize, Serialize)]
struct Block {
    id: Uuid,
    document_id: Uuid,
    markdown: String,
    permissions: BlockPermissions,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    created_by: String,
}

#[derive(Deserialize)]
struct CreateBlockRequest {
    markdown: String,
}

#[derive(Deserialize)]
struct UpdateBlockRequest {
    markdown: String,
}

#[derive(Deserialize)]
struct UpdateBlockPermissionsRequest {
    viewer_ids: Option<Vec<String>>,
    editor_ids: Option<Vec<String>>,
}

#[derive(Serialize)]
struct BlocksResponse {
    blocks: Vec<Block>,
}

#[derive(Serialize)]
struct BlockResponse {
    block: Block,
}

#[derive(Clone, Deserialize, Serialize)]
struct Reply {
    id: Uuid,
    author_id: String,
    body: String,
    mention_ids: Vec<String>,
    created_at: DateTime<Utc>,
}

#[derive(Clone, Deserialize, Serialize)]
struct Comment {
    id: Uuid,
    document_id: Uuid,
    block_id: Option<Uuid>,
    author_id: String,
    body: String,
    mention_ids: Vec<String>,
    replies: Vec<Reply>,
    resolved: bool,
    created_at: DateTime<Utc>,
    resolved_at: Option<DateTime<Utc>>,
    resolved_by: Option<String>,
}

#[derive(Deserialize)]
struct CreateCommentRequest {
    block_id: Option<Uuid>,
    body: String,
    #[serde(default)]
    mention_ids: Vec<String>,
}

#[derive(Deserialize)]
struct CreateReplyRequest {
    body: String,
    #[serde(default)]
    mention_ids: Vec<String>,
}

#[derive(Deserialize)]
struct ResolveCommentRequest {
    resolved: bool,
}

#[derive(Serialize)]
struct CommentsResponse {
    comments: Vec<Comment>,
}

#[derive(Serialize)]
struct CommentResponse {
    comment: Comment,
}

#[derive(Clone, Deserialize, Serialize)]
struct Activity {
    id: Uuid,
    document_id: Uuid,
    block_id: Option<Uuid>,
    actor_id: String,
    recipient_id: Option<String>,
    kind: String,
    created_at: DateTime<Utc>,
}

#[derive(Serialize)]
struct ActivityResponse {
    activity: Vec<Activity>,
}

#[derive(Deserialize)]
struct SearchQuery {
    q: String,
}

#[derive(Serialize)]
struct SearchHit {
    document_id: Uuid,
    block_id: Option<Uuid>,
    kind: &'static str,
    text: String,
}

#[derive(Serialize)]
struct SearchResponse {
    hits: Vec<SearchHit>,
}

async fn list_team_members(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<TeamMembersResponse>, ApiError> {
    let session = require_session(&state, &headers)?;
    Ok(Json(TeamMembersResponse {
        members: state
            .members
            .team_members(&session.member.team_id)
            .into_iter()
            .map(|member| TeamMember { id: member.id })
            .collect(),
    }))
}

async fn search_workspace(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<SearchQuery>,
) -> Result<Json<SearchResponse>, ApiError> {
    let session = require_session(&state, &headers)?;
    let query = validate_text(&query.q)?.to_lowercase();
    let stored = state.store.state.read().map_err(|_| ApiError::internal())?;
    let accessible_documents = stored
        .documents
        .values()
        .filter(|document| document.team_id == session.member.team_id)
        .map(|document| document.id)
        .collect::<HashSet<_>>();
    let mut hits = Vec::new();
    for document in stored
        .documents
        .values()
        .filter(|document| accessible_documents.contains(&document.id))
    {
        if document.title.to_lowercase().contains(&query) {
            hits.push(SearchHit {
                document_id: document.id,
                block_id: None,
                kind: "document",
                text: document.title.clone(),
            });
        }
        let snapshot = stored
            .snapshots
            .get(&document.id)
            .cloned()
            .unwrap_or_default();
        let markdown_source = document_from_snapshot(&snapshot)
            .ok()
            .map(|snapshot| {
                snapshot
                    .get_or_insert_text("markdown")
                    .get_string(&snapshot.transact())
            })
            .unwrap_or_default();
        if markdown_source.to_lowercase().contains(&query) {
            hits.push(SearchHit {
                document_id: document.id,
                block_id: None,
                kind: "markdown",
                text: markdown_source.chars().take(240).collect(),
            });
        }
    }
    for block in stored.workspace.blocks.values().filter(|block| {
        accessible_documents.contains(&block.document_id)
            && can_view(block, &session.member)
            && block.markdown.to_lowercase().contains(&query)
    }) {
        hits.push(SearchHit {
            document_id: block.document_id,
            block_id: Some(block.id),
            kind: "block",
            text: block.markdown.chars().take(240).collect(),
        });
    }
    hits.sort_by_key(|hit| (hit.document_id, hit.block_id));
    Ok(Json(SearchResponse { hits }))
}

async fn get_markdown(
    State(state): State<AppState>,
    Path(document_id): Path<Uuid>,
    headers: HeaderMap,
) -> Result<Json<MarkdownResponse>, ApiError> {
    let session = authorized_session(&state, &headers, document_id)?;
    let stored = state.store.state.read().map_err(|_| ApiError::internal())?;
    let metadata = stored.workspace.markdown.get(&document_id).cloned();
    let snapshot = stored
        .snapshots
        .get(&document_id)
        .cloned()
        .unwrap_or_default();
    drop(stored);
    let document = document_from_snapshot(&snapshot).map_err(|_| ApiError::internal())?;
    let source = document
        .get_or_insert_text("markdown")
        .get_string(&document.transact());
    let _ = session;
    Ok(Json(MarkdownResponse {
        source,
        updated_at: metadata.as_ref().map(|metadata| metadata.updated_at),
        updated_by: metadata.map(|metadata| metadata.updated_by),
    }))
}

async fn put_markdown(
    State(state): State<AppState>,
    Path(document_id): Path<Uuid>,
    headers: HeaderMap,
    Json(request): Json<PutMarkdownRequest>,
) -> Result<Json<MarkdownResponse>, ApiError> {
    let session = authorized_session(&state, &headers, document_id)?;
    validate_markdown(&request.source)?;
    let mention_ids = mentions_in_text(&state, &session.member, &request.source);
    let now = Utc::now();
    let snapshot = state
        .store
        .snapshot(document_id)
        .map_err(|_| ApiError::internal())?;
    let document = document_from_snapshot(&snapshot).map_err(|_| ApiError::internal())?;
    let markdown = document.get_or_insert_text("markdown");
    let state_vector = document.transact().state_vector();
    {
        let mut transaction = document.transact_mut();
        let length = markdown.len(&transaction);
        if length > 0 {
            markdown.remove_range(&mut transaction, 0, length);
        }
        if !request.source.is_empty() {
            markdown.insert(&mut transaction, 0, &request.source);
        }
    }
    let update = document.transact().encode_diff_v1(&state_vector);
    if !update.is_empty() {
        state
            .store
            .apply_yjs_update(
                document_id,
                Update::decode_v1(&update).map_err(|_| ApiError::internal())?,
                true,
            )
            .map_err(|_| ApiError::internal())?;
        state.room(document_id)?.broadcast(
            Uuid::new_v4(),
            YjsMessage::Sync(SyncMessage::Update(update)).encode_v1(),
        );
    }
    let metadata = MarkdownMetadata {
        updated_at: now,
        updated_by: session.member.id.clone(),
    };
    mutate(&state, |workspace| {
        workspace.markdown.insert(document_id, metadata.clone());
        record_activity(
            workspace,
            document_id,
            None,
            &session.member.id,
            None,
            "markdown_updated",
        );
        record_mentions(
            workspace,
            document_id,
            None,
            &session.member.id,
            &mention_ids,
        );
        Ok(())
    })?;
    Ok(Json(MarkdownResponse {
        source: request.source,
        updated_at: Some(metadata.updated_at),
        updated_by: Some(metadata.updated_by),
    }))
}

async fn list_databases(
    State(state): State<AppState>,
    Path(document_id): Path<Uuid>,
    headers: HeaderMap,
) -> Result<Json<DatabasesResponse>, ApiError> {
    let session = authorized_session(&state, &headers, document_id)?;
    let stored = state.store.state.read().map_err(|_| ApiError::internal())?;
    let mut databases = stored
        .workspace
        .databases
        .values()
        .filter(|database| database.document_id == document_id)
        .cloned()
        .collect::<Vec<_>>();
    for database in &mut databases {
        database.rows.retain(|row| {
            row.block_id.is_none_or(|block_id| {
                stored
                    .workspace
                    .blocks
                    .get(&block_id)
                    .is_some_and(|block| can_view(block, &session.member))
            })
        });
    }
    databases.sort_by_key(|database| database.created_at);
    Ok(Json(DatabasesResponse { databases }))
}

async fn create_database(
    State(state): State<AppState>,
    Path(document_id): Path<Uuid>,
    headers: HeaderMap,
    Json(request): Json<CreateDatabaseRequest>,
) -> Result<(StatusCode, Json<DatabaseResponse>), ApiError> {
    let session = authorized_session(&state, &headers, document_id)?;
    let name = validate_text(&request.name)?;
    if request.properties.is_empty() || request.properties.len() > MAX_PROPERTIES {
        return Err(ApiError::bad_request("invalid property count"));
    }
    let mut property_names = HashSet::new();
    let mut properties = Vec::with_capacity(request.properties.len());
    for property in request.properties {
        let name = validate_text(&property.name)?;
        if !property_names.insert(name.to_lowercase()) {
            return Err(ApiError::bad_request("duplicate property name"));
        }
        let options = validate_options(property.options, &property.kind)?;
        properties.push(DatabaseProperty {
            id: Uuid::new_v4(),
            name,
            kind: property.kind,
            options,
        });
    }
    let database = Database {
        id: Uuid::new_v4(),
        document_id,
        name,
        properties,
        rows: Vec::new(),
        created_at: Utc::now(),
        created_by: session.member.id.clone(),
    };
    mutate(&state, |workspace| {
        workspace.databases.insert(database.id, database.clone());
        record_activity(
            workspace,
            document_id,
            None,
            &session.member.id,
            None,
            "database_created",
        );
        Ok(())
    })?;
    Ok((StatusCode::CREATED, Json(DatabaseResponse { database })))
}

async fn create_database_row(
    State(state): State<AppState>,
    Path((document_id, database_id)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
    Json(request): Json<CreateDatabaseRowRequest>,
) -> Result<(StatusCode, Json<DatabaseResponse>), ApiError> {
    let session = authorized_session(&state, &headers, document_id)?;
    let database = mutate(&state, |workspace| {
        if let Some(block_id) = request.block_id {
            let block = workspace
                .blocks
                .get(&block_id)
                .ok_or_else(ApiError::not_found)?;
            if block.document_id != document_id || !can_view(block, &session.member) {
                return Err(ApiError::not_found());
            }
        }
        let database = workspace
            .databases
            .get_mut(&database_id)
            .ok_or_else(ApiError::not_found)?;
        if database.document_id != document_id || database.rows.len() >= MAX_ROWS {
            return Err(ApiError::bad_request("invalid database row"));
        }
        validate_row_values(&database.properties, &request.values)?;
        database.rows.push(DatabaseRow {
            id: Uuid::new_v4(),
            values: request.values,
            block_id: request.block_id,
            created_at: Utc::now(),
            created_by: session.member.id.clone(),
        });
        Ok(database.clone())
    })?;
    Ok((StatusCode::CREATED, Json(DatabaseResponse { database })))
}

async fn list_blocks(
    State(state): State<AppState>,
    Path(document_id): Path<Uuid>,
    headers: HeaderMap,
) -> Result<Json<BlocksResponse>, ApiError> {
    let session = authorized_session(&state, &headers, document_id)?;
    let stored = state.store.state.read().map_err(|_| ApiError::internal())?;
    let mut blocks = stored
        .workspace
        .blocks
        .values()
        .filter(|block| block.document_id == document_id && can_view(block, &session.member))
        .cloned()
        .collect::<Vec<_>>();
    blocks.sort_by_key(|block| block.created_at);
    Ok(Json(BlocksResponse { blocks }))
}

async fn create_block(
    State(state): State<AppState>,
    Path(document_id): Path<Uuid>,
    headers: HeaderMap,
    Json(request): Json<CreateBlockRequest>,
) -> Result<(StatusCode, Json<BlockResponse>), ApiError> {
    let session = authorized_session(&state, &headers, document_id)?;
    validate_markdown(&request.markdown)?;
    let now = Utc::now();
    let block = Block {
        id: Uuid::new_v4(),
        document_id,
        markdown: request.markdown,
        permissions: BlockPermissions::default(),
        created_at: now,
        updated_at: now,
        created_by: session.member.id.clone(),
    };
    mutate(&state, |workspace| {
        workspace.blocks.insert(block.id, block.clone());
        Ok(())
    })?;
    Ok((StatusCode::CREATED, Json(BlockResponse { block })))
}

async fn update_block(
    State(state): State<AppState>,
    Path((document_id, block_id)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
    Json(request): Json<UpdateBlockRequest>,
) -> Result<Json<BlockResponse>, ApiError> {
    let session = authorized_session(&state, &headers, document_id)?;
    validate_markdown(&request.markdown)?;
    let block = mutate(&state, |workspace| {
        let block = workspace
            .blocks
            .get_mut(&block_id)
            .ok_or_else(ApiError::not_found)?;
        if block.document_id != document_id || !can_edit(block, &session.member) {
            return Err(ApiError::not_found());
        }
        block.markdown = request.markdown;
        block.updated_at = Utc::now();
        Ok(block.clone())
    })?;
    Ok(Json(BlockResponse { block }))
}

async fn update_block_permissions(
    State(state): State<AppState>,
    Path((document_id, block_id)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
    Json(request): Json<UpdateBlockPermissionsRequest>,
) -> Result<Json<BlockResponse>, ApiError> {
    let session = authorized_session(&state, &headers, document_id)?;
    let document = authorized_document(&state, document_id, &session)?;
    if document.owner_id != session.member.id {
        return Err(ApiError::forbidden());
    }
    let viewers = validate_member_set(&state, &session.member, request.viewer_ids)?;
    let editors = validate_member_set(&state, &session.member, request.editor_ids)?;
    if let (Some(viewers), Some(editors)) = (&viewers, &editors)
        && editors.iter().any(|editor| !viewers.contains(editor))
    {
        return Err(ApiError::bad_request("editors must also be viewers"));
    }
    let block = mutate(&state, |workspace| {
        let block = workspace
            .blocks
            .get_mut(&block_id)
            .ok_or_else(ApiError::not_found)?;
        if block.document_id != document_id {
            return Err(ApiError::not_found());
        }
        block.permissions = BlockPermissions {
            viewer_ids: viewers,
            editor_ids: editors,
        };
        block.updated_at = Utc::now();
        Ok(block.clone())
    })?;
    Ok(Json(BlockResponse { block }))
}

async fn list_comments(
    State(state): State<AppState>,
    Path(document_id): Path<Uuid>,
    headers: HeaderMap,
) -> Result<Json<CommentsResponse>, ApiError> {
    let session = authorized_session(&state, &headers, document_id)?;
    let stored = state.store.state.read().map_err(|_| ApiError::internal())?;
    let mut comments = stored
        .workspace
        .comments
        .values()
        .filter(|comment| {
            comment.document_id == document_id
                && target_visible(&stored.workspace, comment.block_id, &session.member)
        })
        .cloned()
        .collect::<Vec<_>>();
    comments.sort_by_key(|comment| comment.created_at);
    Ok(Json(CommentsResponse { comments }))
}

async fn create_comment(
    State(state): State<AppState>,
    Path(document_id): Path<Uuid>,
    headers: HeaderMap,
    Json(request): Json<CreateCommentRequest>,
) -> Result<(StatusCode, Json<CommentResponse>), ApiError> {
    let session = authorized_session(&state, &headers, document_id)?;
    let body = validate_text(&request.body)?;
    let mentions = validate_mentions(&state, &session.member, request.mention_ids)?;
    let comment = mutate(&state, |workspace| {
        if !target_visible(workspace, request.block_id, &session.member) {
            return Err(ApiError::not_found());
        }
        let comment = Comment {
            id: Uuid::new_v4(),
            document_id,
            block_id: request.block_id,
            author_id: session.member.id.clone(),
            body,
            mention_ids: mentions.clone(),
            replies: Vec::new(),
            resolved: false,
            created_at: Utc::now(),
            resolved_at: None,
            resolved_by: None,
        };
        workspace.comments.insert(comment.id, comment.clone());
        record_mentions(
            workspace,
            document_id,
            request.block_id,
            &session.member.id,
            &mentions,
        );
        Ok(comment)
    })?;
    Ok((StatusCode::CREATED, Json(CommentResponse { comment })))
}

async fn create_reply(
    State(state): State<AppState>,
    Path((document_id, comment_id)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
    Json(request): Json<CreateReplyRequest>,
) -> Result<(StatusCode, Json<CommentResponse>), ApiError> {
    let session = authorized_session(&state, &headers, document_id)?;
    let body = validate_text(&request.body)?;
    let mentions = validate_mentions(&state, &session.member, request.mention_ids)?;
    let comment = mutate(&state, |workspace| {
        let target = workspace
            .comments
            .get(&comment_id)
            .ok_or_else(ApiError::not_found)?;
        if target.document_id != document_id
            || !target_visible(workspace, target.block_id, &session.member)
        {
            return Err(ApiError::not_found());
        }
        let block_id = target.block_id;
        let reply = Reply {
            id: Uuid::new_v4(),
            author_id: session.member.id.clone(),
            body,
            mention_ids: mentions.clone(),
            created_at: Utc::now(),
        };
        workspace
            .comments
            .get_mut(&comment_id)
            .expect("comment exists")
            .replies
            .push(reply);
        record_mentions(
            workspace,
            document_id,
            block_id,
            &session.member.id,
            &mentions,
        );
        Ok(workspace
            .comments
            .get(&comment_id)
            .expect("comment exists")
            .clone())
    })?;
    Ok((StatusCode::CREATED, Json(CommentResponse { comment })))
}

async fn resolve_comment(
    State(state): State<AppState>,
    Path((document_id, comment_id)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
    Json(request): Json<ResolveCommentRequest>,
) -> Result<Json<CommentResponse>, ApiError> {
    let session = authorized_session(&state, &headers, document_id)?;
    let document = authorized_document(&state, document_id, &session)?;
    let comment = mutate(&state, |workspace| {
        let comment = workspace
            .comments
            .get_mut(&comment_id)
            .ok_or_else(ApiError::not_found)?;
        if comment.document_id != document_id
            || (comment.author_id != session.member.id && document.owner_id != session.member.id)
        {
            return Err(ApiError::forbidden());
        }
        comment.resolved = request.resolved;
        comment.resolved_at = request.resolved.then(Utc::now);
        comment.resolved_by = request.resolved.then(|| session.member.id.clone());
        Ok(comment.clone())
    })?;
    Ok(Json(CommentResponse { comment }))
}

async fn list_activity(
    State(state): State<AppState>,
    Path(document_id): Path<Uuid>,
    headers: HeaderMap,
) -> Result<Json<ActivityResponse>, ApiError> {
    let session = authorized_session(&state, &headers, document_id)?;
    let stored = state.store.state.read().map_err(|_| ApiError::internal())?;
    let activity = stored
        .workspace
        .activity
        .iter()
        .filter(|activity| activity.document_id == document_id)
        .filter(|activity| {
            activity
                .recipient_id
                .as_deref()
                .is_none_or(|recipient| recipient == session.member.id)
        })
        .filter(|activity| target_visible(&stored.workspace, activity.block_id, &session.member))
        .cloned()
        .collect();
    Ok(Json(ActivityResponse { activity }))
}

async fn connect_block_socket(
    State(state): State<AppState>,
    Path((document_id, block_id)): Path<(Uuid, Uuid)>,
    Extension(session): Extension<Session>,
    websocket: WebSocketUpgrade,
) -> impl IntoResponse {
    websocket
        .on_upgrade(move |socket| serve_block_socket(state, document_id, block_id, session, socket))
}

async fn authorize_block_websocket(
    State(state): State<AppState>,
    Path((document_id, block_id)): Path<(Uuid, Uuid)>,
    mut request: axum::extract::Request,
    next: Next,
) -> Result<axum::response::Response, ApiError> {
    let session = authorized_session(&state, request.headers(), document_id)?;
    require_allowed_websocket_origin(request.headers())?;
    {
        let stored = state.store.state.read().map_err(|_| ApiError::internal())?;
        let block = stored
            .workspace
            .blocks
            .get(&block_id)
            .ok_or_else(ApiError::not_found)?;
        if block.document_id != document_id || !can_view(block, &session.member) {
            return Err(ApiError::not_found());
        }
    }
    request.extensions_mut().insert(session);
    Ok(next.run(request).await)
}

async fn serve_block_socket(
    state: AppState,
    document_id: Uuid,
    block_id: Uuid,
    session: Session,
    mut socket: WebSocket,
) {
    let Ok(mut revoked) = state.sessions.register_socket(session.id) else {
        return;
    };
    let Ok(room) = state.room(block_id) else {
        return;
    };
    let (sender, mut receiver) = mpsc::channel(MAX_PENDING_ROOM_MESSAGES);
    let connection_id = Uuid::new_v4();
    if room.register(connection_id, sender).is_err() {
        return;
    }
    let initial = state
        .store
        .state
        .read()
        .ok()
        .and_then(|stored| stored.workspace.blocks.get(&block_id).cloned())
        .and_then(|block| serde_json::to_vec(&BlockResponse { block }).ok());
    if let Some(initial) = initial
        && socket.send(Message::Binary(initial.into())).await.is_err()
    {
        room.unregister(connection_id);
        return;
    }
    loop {
        tokio::select! {
            _ = revoked.recv() => break,
            inbound = socket.recv() => match inbound {
                Some(Ok(Message::Text(payload))) => {
                    if payload.len() > MAX_MARKDOWN_BYTES || state.sessions.resolve(session.id).is_none() { break; }
                    let Ok(request) = serde_json::from_str::<UpdateBlockRequest>(&payload) else { break; };
                    if validate_markdown(&request.markdown).is_err() { break; }
                    let updated = mutate(&state, |workspace| {
                        let block = workspace.blocks.get_mut(&block_id).ok_or_else(ApiError::not_found)?;
                        if block.document_id != document_id || !can_edit(block, &session.member) { return Err(ApiError::forbidden()); }
                        block.markdown = request.markdown;
                        block.updated_at = Utc::now();
                        Ok(block.clone())
                    });
                    let Ok(block) = updated else { break; };
                    let Ok(payload) = serde_json::to_vec(&BlockResponse { block }) else { break; };
                    room.broadcast(connection_id, payload.clone());
                    if socket.send(Message::Binary(payload.into())).await.is_err() { break; }
                }
                Some(Ok(Message::Ping(payload))) => {
                    if socket.send(Message::Pong(payload)).await.is_err() { break; }
                }
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(Message::Binary(_))) | Some(Ok(Message::Pong(_))) => {}
            },
            outbound = receiver.recv() => match outbound {
                Some(payload) => if socket.send(Message::Binary(payload.into())).await.is_err() { break; },
                None => break,
            }
        }
    }
    room.unregister(connection_id);
}

fn authorized_session(
    state: &AppState,
    headers: &HeaderMap,
    document_id: Uuid,
) -> Result<Session, ApiError> {
    let session = require_session(state, headers)?;
    authorized_document(state, document_id, &session)?;
    Ok(session)
}

fn mutate<T>(
    state: &AppState,
    operation: impl FnOnce(&mut WorkspaceData) -> Result<T, ApiError>,
) -> Result<T, ApiError> {
    let mut stored = state
        .store
        .state
        .write()
        .map_err(|_| ApiError::internal())?;
    let mut replacement = stored.clone();
    let result = operation(&mut replacement.workspace)?;
    state
        .store
        .persist(&replacement)
        .map_err(|_| ApiError::internal())?;
    *stored = replacement;
    Ok(result)
}

fn validate_text(value: &str) -> Result<String, ApiError> {
    let value = value.trim();
    if value.is_empty() || value.len() > MAX_TEXT_BYTES || value.chars().any(char::is_control) {
        Err(ApiError::bad_request("invalid text"))
    } else {
        Ok(value.to_owned())
    }
}

fn validate_markdown(value: &str) -> Result<(), ApiError> {
    if value.len() > MAX_MARKDOWN_BYTES || value.as_bytes().contains(&0) {
        Err(ApiError::bad_request("invalid markdown"))
    } else {
        Ok(())
    }
}

fn validate_options(options: Vec<String>, kind: &PropertyKind) -> Result<Vec<String>, ApiError> {
    if !matches!(kind, PropertyKind::Select) && !options.is_empty() {
        return Err(ApiError::bad_request("options only apply to select"));
    }
    if options.len() > 100 {
        return Err(ApiError::bad_request("too many options"));
    }
    let mut unique = HashSet::new();
    options
        .into_iter()
        .map(|value| validate_text(&value))
        .map(|value| {
            value.and_then(|value| {
                if unique.insert(value.to_lowercase()) {
                    Ok(value)
                } else {
                    Err(ApiError::bad_request("duplicate option"))
                }
            })
        })
        .collect()
}

fn validate_row_values(
    properties: &[DatabaseProperty],
    values: &HashMap<Uuid, Value>,
) -> Result<(), ApiError> {
    let properties = properties
        .iter()
        .map(|property| (property.id, property))
        .collect::<HashMap<_, _>>();
    for (property_id, value) in values {
        let property = properties
            .get(property_id)
            .ok_or_else(|| ApiError::bad_request("unknown property"))?;
        let valid = match property.kind {
            PropertyKind::Text => value
                .as_str()
                .is_some_and(|value| value.len() <= MAX_TEXT_BYTES),
            PropertyKind::Number => value.is_number(),
            PropertyKind::Checkbox => value.is_boolean(),
            PropertyKind::Date => value
                .as_str()
                .is_some_and(|value| DateTime::parse_from_rfc3339(value).is_ok()),
            PropertyKind::Select => value
                .as_str()
                .is_some_and(|value| property.options.iter().any(|option| option == value)),
        };
        if !valid {
            return Err(ApiError::bad_request("invalid property value"));
        }
    }
    Ok(())
}

fn validate_member_set(
    state: &AppState,
    member: &Member,
    values: Option<Vec<String>>,
) -> Result<Option<Vec<String>>, ApiError> {
    values
        .map(|values| {
            let mut values = values
                .into_iter()
                .collect::<HashSet<_>>()
                .into_iter()
                .collect::<Vec<_>>();
            values.sort();
            if values
                .iter()
                .all(|id| state.members.contains_team_member(&member.team_id, id))
            {
                Ok(values)
            } else {
                Err(ApiError::bad_request("unknown team member"))
            }
        })
        .transpose()
}

fn validate_mentions(
    state: &AppState,
    member: &Member,
    values: Vec<String>,
) -> Result<Vec<String>, ApiError> {
    validate_member_set(state, member, Some(values)).map(Option::unwrap_or_default)
}

fn mentions_in_text(state: &AppState, member: &Member, text: &str) -> Vec<String> {
    let candidates = text
        .split(|character: char| {
            !(character.is_alphanumeric() || matches!(character, '@' | '-' | '_' | '.'))
        })
        .filter_map(|token| token.strip_prefix('@'))
        .collect::<HashSet<_>>();
    state
        .members
        .team_members(&member.team_id)
        .into_iter()
        .filter(|candidate| candidates.contains(candidate.id.as_str()))
        .map(|candidate| candidate.id)
        .collect()
}

fn can_view(block: &Block, member: &Member) -> bool {
    block.created_by == member.id
        || block
            .permissions
            .viewer_ids
            .as_ref()
            .is_none_or(|ids| ids.contains(&member.id))
}

fn can_edit(block: &Block, member: &Member) -> bool {
    block.created_by == member.id
        || block
            .permissions
            .editor_ids
            .as_ref()
            .is_none_or(|ids| ids.contains(&member.id))
}

fn target_visible(workspace: &WorkspaceData, block_id: Option<Uuid>, member: &Member) -> bool {
    block_id.is_none_or(|block_id| {
        workspace
            .blocks
            .get(&block_id)
            .is_some_and(|block| can_view(block, member))
    })
}

fn record_activity(
    workspace: &mut WorkspaceData,
    document_id: Uuid,
    block_id: Option<Uuid>,
    actor_id: &str,
    recipient_id: Option<String>,
    kind: &str,
) {
    workspace.activity.push(Activity {
        id: Uuid::new_v4(),
        document_id,
        block_id,
        actor_id: actor_id.to_owned(),
        recipient_id,
        kind: kind.to_owned(),
        created_at: Utc::now(),
    });
}

fn record_mentions(
    workspace: &mut WorkspaceData,
    document_id: Uuid,
    block_id: Option<Uuid>,
    actor_id: &str,
    mentions: &[String],
) {
    for mention in mentions {
        record_activity(
            workspace,
            document_id,
            block_id,
            actor_id,
            Some(mention.clone()),
            "mentioned",
        );
    }
}
