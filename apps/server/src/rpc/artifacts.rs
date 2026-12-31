//! Artifact RPCs: Domovoi's own methods serving durable, versioned thread
//! artifacts stored by MCP tools or captured Claude Code `Artifact` calls,
//! and the gallery's metadata pages over every artifact a thread holds
//! (explicit ones, inline blocks, plan diagrams and workspace previews).

use crate::artifacts::{
    ArtifactDetail, ArtifactSummary, has_stored_artifact, list_for_thread, list_gallery_artifacts,
    read_thread_version, read_version,
};
use crate::state::ConnCtx;
use base64::Engine as _;
use domovoi_model::artifacts::{
    GalleryArtifact, GalleryDetail, GalleryPage, GalleryPresence, GalleryVersion, discover,
};
use domovoi_rpc::Router;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::Arc;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListInput {
    thread_id: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ListResult {
    artifacts: Vec<ArtifactSummary>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReadInput {
    artifact_id: String,
    #[serde(default)]
    version: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GalleryInput {
    thread_id: String,
    #[serde(default)]
    cursor: Option<String>,
    #[serde(default)]
    limit: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GalleryVersionInput {
    thread_id: String,
    artifact_id: String,
    #[serde(default)]
    version: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PresenceInput {
    thread_id: String,
}

#[derive(Serialize)]
struct RpcError {
    message: String,
}

fn fail(message: String) -> RpcError {
    RpcError { message }
}

async fn list(ctx: Arc<ConnCtx>, input: ListInput) -> Result<ListResult, RpcError> {
    let artifacts = list_for_thread(&ctx.state.store, &input.thread_id).map_err(fail)?;
    Ok(ListResult { artifacts })
}

async fn read(ctx: Arc<ConnCtx>, input: ReadInput) -> Result<ArtifactDetail, RpcError> {
    match read_version(&ctx.state.store, &input.artifact_id, input.version).map_err(fail)? {
        Some(detail) => Ok(detail),
        None => Err(fail(format!("Artifact `{}` not found.", input.artifact_id))),
    }
}

fn thread_and_root(
    store: &crate::store::Store,
    thread_id: &str,
) -> Result<(Arc<domovoi_model::typed::Thread>, String), String> {
    let thread = if let Some(cached) = store.thread_cache().thread(thread_id) {
        cached
    } else {
        Arc::new(
            crate::orchestration::projection::thread(store, thread_id)
                .map_err(|error| error.to_string())?
                .ok_or_else(|| format!("Unknown thread `{thread_id}`."))?,
        )
    };
    let cwd = project_cwd(store, &thread)?;
    Ok((thread, cwd))
}

fn thread_and_root_for_discovery(
    store: &crate::store::Store,
    thread_id: &str,
) -> Result<(Arc<domovoi_model::typed::Thread>, String), String> {
    let thread = if let Some(cached) = store.thread_cache().thread(thread_id) {
        cached
    } else {
        Arc::new(
            store
                .db()
                .read(|conn| crate::orchestration::events::load_thread_for_artifacts(conn, thread_id))
                .map_err(|error| error.to_string())?
                .ok_or_else(|| format!("Unknown thread `{thread_id}`."))?,
        )
    };
    let cwd = project_cwd(store, &thread)?;
    Ok((thread, cwd))
}

fn project_cwd(
    store: &crate::store::Store,
    thread: &domovoi_model::typed::Thread,
) -> Result<String, String> {
    match &thread.record.worktree_path {
        Some(path) => Ok(path.clone()),
        None => Ok(store
            .get_project(thread.record.project_id.as_str())
            .map_err(|error| error.to_string())?
            .map(|project| project.workspace_root)
            .unwrap_or_default()),
    }
}

/// Transcript artifacts followed by durable artifacts whose rows are absent.
fn gallery_artifacts(
    store: &crate::store::Store,
    thread_id: &str,
) -> Result<Vec<GalleryArtifact>, String> {
    let (thread, cwd) = thread_and_root_for_discovery(store, thread_id)?;
    let mut artifacts: Vec<GalleryArtifact> = discover(&thread, &cwd)
        .iter()
        .map(|a| a.summary())
        .collect();
    let known: std::collections::HashMap<_, _> = artifacts
        .iter()
        .enumerate()
        .map(|(index, artifact)| (artifact.id.clone(), index))
        .collect();
    for mut stored in list_gallery_artifacts(store, thread_id)? {
        if let Some(&index) = known.get(&stored.id) {
            let projected = &artifacts[index];
            if stored.item_id.is_empty() && stored.latest_version == projected.latest_version {
                stored.item_id.clone_from(&projected.item_id);
            }
            stored.streaming = projected.streaming;
            artifacts[index] = stored;
        } else {
            artifacts.push(stored);
        }
    }
    Ok(artifacts)
}

async fn gallery_read<T: Send + 'static>(
    read: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, RpcError> {
    let permit = crate::orchestration::stream::ARTIFACT_READS
        .acquire()
        .await
        .map_err(|error| fail(error.to_string()))?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        read()
    })
    .await
    .map_err(|error| fail(error.to_string()))?
    .map_err(fail)
}

const STALE_CURSOR: &str = "The artifact gallery changed. Reload from the first page.";

fn gallery_page(
    input: GalleryInput,
    artifacts: Vec<GalleryArtifact>,
) -> Result<GalleryPage, String> {
    let metadata =
        serde_json::to_vec(&(&input.thread_id, &artifacts)).map_err(|error| error.to_string())?;
    let revision =
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(metadata));
    let start = match input.cursor.as_deref() {
        Some(cursor) => {
            let (at_revision, offset) = cursor.split_once(':').ok_or(STALE_CURSOR)?;
            if at_revision != revision {
                return Err(STALE_CURSOR.to_owned());
            }
            offset
                .parse::<usize>()
                .ok()
                .filter(|offset| *offset < artifacts.len())
                .ok_or(STALE_CURSOR)?
        }
        None => 0,
    };
    let limit = input.limit.unwrap_or(20).clamp(1, 50) as usize;
    let end = start.saturating_add(limit).min(artifacts.len());
    Ok(GalleryPage {
        total: artifacts.len() as u32,
        next_cursor: (end < artifacts.len()).then(|| format!("{revision}:{end}")),
        artifacts: artifacts.into_iter().skip(start).take(limit).collect(),
    })
}

async fn gallery(ctx: Arc<ConnCtx>, input: GalleryInput) -> Result<GalleryPage, RpcError> {
    gallery_read(move || {
        let artifacts = gallery_artifacts(&ctx.state.store, &input.thread_id)?;
        gallery_page(input, artifacts)
    })
    .await
}

fn has_artifacts(store: &crate::store::Store, thread_id: &str) -> Result<bool, String> {
    if has_stored_artifact(store, thread_id)? {
        return Ok(true);
    }
    let last_sequence = store
        .db()
        .read(|conn| crate::orchestration::events::thread_last_sequence(conn, thread_id))
        .map_err(|error| error.to_string())?;
    if let Some(seq) = last_sequence
        && let Some(present) = store.artifact_presence().get(thread_id, seq)
    {
        return Ok(present);
    }
    let (thread, cwd) = thread_and_root_for_discovery(store, thread_id)?;
    let present = !discover(&thread, &cwd).is_empty();
    if let Some(seq) = last_sequence {
        store.artifact_presence().put(thread_id, seq, present);
    }
    Ok(present)
}

async fn presence(ctx: Arc<ConnCtx>, input: PresenceInput) -> Result<GalleryPresence, RpcError> {
    gallery_read(move || {
        Ok(GalleryPresence {
            present: has_artifacts(&ctx.state.store, &input.thread_id)?,
        })
    })
    .await
}

fn read_gallery_version(
    store: &crate::store::Store,
    input: GalleryVersionInput,
) -> Result<GalleryDetail, String> {
    let Some(detail) =
        read_thread_version(store, &input.thread_id, &input.artifact_id, input.version)?
    else {
        let (thread, cwd) = thread_and_root(store, &input.thread_id)?;
        return domovoi_model::artifacts::detail(
            &discover(&thread, &cwd),
            &input.artifact_id,
            input.version,
        )
        .ok_or_else(|| format!("Artifact `{}` not found.", input.artifact_id));
    };
    let versions: Vec<_> = detail
        .versions
        .into_iter()
        .map(|version| GalleryVersion {
            version: version.version,
            summary: version.summary.unwrap_or_default(),
            item_id: version.turn_item_id.unwrap_or_default(),
        })
        .collect();
    let item_id = versions
        .iter()
        .find(|version| version.version == detail.artifact.latest_version)
        .map(|version| version.item_id.clone())
        .unwrap_or_default();
    let path = detail.artifact.source_path;
    let hosted_url = detail.artifact.hosted_url;
    Ok(GalleryDetail {
        artifact: GalleryArtifact {
            id: detail.artifact.id,
            title: detail.artifact.title,
            kind: detail.artifact.kind,
            language: detail.artifact.language.unwrap_or_default(),
            latest_version: detail.artifact.latest_version,
            version_count: versions.len() as u32,
            item_id,
            path: path.clone(),
            hosted_url: hosted_url.clone(),
            streaming: false,
        },
        version: detail.version,
        versions,
        source: detail.content,
        source_present: Some(true),
        path,
        hosted_url,
    })
}

async fn gallery_version(
    ctx: Arc<ConnCtx>,
    input: GalleryVersionInput,
) -> Result<GalleryDetail, RpcError> {
    gallery_read(move || read_gallery_version(&ctx.state.store, input)).await
}

pub fn register(r: Router<ConnCtx>) -> Router<ConnCtx> {
    r.unary("artifacts.list", list)
        .unary("artifacts.read", read)
        .unary("artifacts.gallery", gallery)
        .unary("artifacts.galleryVersion", gallery_version)
        .unary("artifacts.presence", presence)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gallery_cursor_binds_to_thread_and_ordered_metadata() {
        let input = |thread_id: &str, cursor| GalleryInput {
            thread_id: thread_id.into(),
            cursor,
            limit: Some(1),
        };
        let row = |id: &str| GalleryArtifact {
            id: id.into(),
            ..GalleryArtifact::default()
        };
        let items = vec![row("a"), row("b")];
        let first = gallery_page(input("t1", None), items.clone()).expect("first page");
        assert_eq!(first.artifacts[0].id, "a");
        let second = gallery_page(input("t1", first.next_cursor.clone()), items.clone())
            .expect("second page");
        assert_eq!(second.artifacts[0].id, "b");
        assert!(second.next_cursor.is_none());
        assert!(gallery_page(input("t2", first.next_cursor.clone()), items).is_err());
        assert!(
            gallery_page(
                input("t1", first.next_cursor),
                vec![row("new"), row("a"), row("b")]
            )
            .is_err()
        );
    }
    #[test]
    fn presence_agrees_with_what_the_gallery_discovers() {
        use crate::orchestration::events::Origin;
        use crate::test_records::{append, assistant_item, thread};

        let store = crate::store::Store::new(crate::db::Db::open_in_memory().expect("db"));
        let origin = Origin::default();
        append(&store, "t1", "thread.created", thread("t1", "p1"), &origin).expect("thread");
        assert!(!has_artifacts(&store, "t1").expect("empty thread"));

        let item = assistant_item(
            "t1",
            "entry-1",
            "message-1",
            0,
            "```html\n<html><title>A page</title></html>\n```",
            false,
        );
        append(&store, "t1", "turn-item.updated", item, &origin).expect("artifact entry");
        assert!(has_artifacts(&store, "t1").expect("artifact thread"));
        assert!(
            store.artifact_presence().get("t1", 2).is_some(),
            "discovery result should populate presence cache at latest sequence"
        );
    }

    #[test]
    fn presence_short_circuits_on_durable_artifact_row() {
        use crate::artifacts::{UpsertInput, upsert};
        use crate::orchestration::events::Origin;
        use crate::test_records::{append, thread};

        let store = crate::store::Store::new(crate::db::Db::open_in_memory().expect("db"));
        let origin = Origin::default();
        append(&store, "t1", "thread.created", thread("t1", "p1"), &origin).expect("thread");
        assert!(!has_artifacts(&store, "t1").expect("empty"));

        upsert(
            &store,
            UpsertInput {
                id: Some("art-1"),
                thread_id: "t1",
                project_id: "p1",
                title: "Chart",
                kind: "html",
                language: Some("html"),
                source_path: None,
                hosted_url: None,
                run_id: None,
                turn_item_id: None,
                summary: None,
                content: "<h1>ok</h1>",
            },
        )
        .expect("store artifact");
        assert!(has_artifacts(&store, "t1").expect("durable artifact short-circuit"));
    }

    #[test]
    #[ignore = "prints gallery latency and cumulative allocation on a synthetic large thread"]
    fn perf_gallery_page_for_two_thousand_artifacts() {
        use crate::orchestration::events::Origin;
        use crate::test_records::{append, assistant_item, thread};

        let store = crate::store::Store::new(crate::db::Db::open_in_memory().expect("db"));
        let origin = Origin::default();
        append(&store, "t1", "thread.created", thread("t1", "p1"), &origin).expect("thread");
        let body = "data ".repeat(400);
        for ordinal in 0..2000 {
            let item = assistant_item(
                "t1",
                &format!("entry-{ordinal}"),
                &format!("message-{ordinal}"),
                ordinal,
                &format!("```html\n<html><title>Artifact {ordinal}</title>{body}</html>\n```"),
                false,
            );
            append(&store, "t1", "turn-item.updated", item, &origin).expect("artifact entry");
        }
        let mut elapsed = Vec::new();
        let mut allocations = Vec::new();
        for _ in 0..5 {
            let start = std::time::Instant::now();
            let before = crate::perf_tests::allocated_bytes();
            let artifacts = gallery_artifacts(&store, "t1").expect("discovery");
            let page = gallery_page(
                GalleryInput {
                    thread_id: "t1".into(),
                    cursor: None,
                    limit: None,
                },
                artifacts,
            )
            .expect("first page");
            let wire = serde_json::to_vec(&page).expect("page JSON");
            allocations.push(crate::perf_tests::allocated_bytes() - before);
            elapsed.push(start.elapsed());
            assert_eq!(page.total, 2000);
            assert_eq!(page.artifacts.len(), 20);
            std::hint::black_box(wire);
        }
        elapsed.sort_unstable();
        allocations.sort_unstable();
        println!(
            "gallery first page: {:?} median, {} bytes cumulatively allocated (2000 artifacts)",
            elapsed[2], allocations[2]
        );
    }
}
