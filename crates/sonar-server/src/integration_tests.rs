//! Multi-server topology tests.
//!
//! Each "server" is an `Arc<Mutex<Core>>` whose upstreams are wired with
//! `CoreTransport`, so an entire DAG runs in one process and exercises the real
//! synchronization (edit-propagation.md) and discovery (origin-discovery.md)
//! algorithms with no sockets.
//!
//! Convention: data flows *down* (descendants mirror ancestors), so an upstream
//! is an ancestor. "Time passes" only when servers `discover` + `refresh_all`,
//! so the helpers below tick those explicitly, top-down, several times to drive
//! convergence (worst case is one hop per round; see origin-discovery.md).

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Mutex;

use sonar_common::query::Query;
use sonar_common::{OriginId, SonarId};

use crate::core::{Core, NewArea, NewSonar, SonarEdit};
use crate::error::Error;
use crate::testutil::*;
use crate::transport::CoreTransport;
use crate::upstream::Upstream;

type Server = Arc<Mutex<Core>>;

const TTL: Duration = Duration::from_millis(1);

/// A standalone server (no upstreams) with the given origin.
fn server(origin: &str) -> Server {
    Arc::new(Mutex::new(Core::new(oid(origin), mem_db(), Vec::new())))
}

/// A server whose upstreams are the given `(remote, origin)` peers. Returns the
/// server plus a `CoreTransport` handle per upstream (for cutting links).
fn server_with(origin: &str, upstreams: &[(&Server, &str)]) -> (Server, Vec<CoreTransport>) {
    let mut ups = Vec::new();
    let mut handles = Vec::new();
    for (remote, up_origin) in upstreams {
        let ct = CoreTransport::new((*remote).clone());
        handles.push(ct.clone());
        ups.push(Upstream::new(oid(up_origin), TTL, Box::new(ct)));
    }
    (
        Arc::new(Mutex::new(Core::new(oid(origin), mem_db(), ups))),
        handles,
    )
}

/// Tick every server (top-down) `rounds` times: discover, then refresh.
async fn converge(servers: &[&Server], rounds: usize) {
    for _ in 0..rounds {
        for s in servers {
            let core = s.lock().await;
            core.discover(true).await.unwrap();
            core.refresh_all().await.unwrap();
        }
    }
}

/// Create an area + sonar with the given title on `server`, returning the
/// sonar's id.
async fn create(server: &Server, title: &str) -> SonarId {
    let core = server.lock().await;
    let area = core
        .create_area(NewArea {
            parent: None,
            name: format!("{title}-area"),
        })
        .await
        .unwrap();
    let sonar = core
        .create_sonar(NewSonar {
            area: area.id().clone(),
            parent: None,
            title: title.into(),
            description: String::new(),
            show_on: None,
            do_on: None,
            due_on: None,
        })
        .await
        .unwrap();
    sonar.id().clone()
}

/// The ids of all sonars currently visible on `server`.
async fn all_ids(server: &Server) -> HashSet<SonarId> {
    let core = server.lock().await;
    id_set(&core.query_sonars(&Query::All).await.unwrap())
}

// ---------------------------------------------------------------------------
// Linear chain: root <- mid <- leaf
// ---------------------------------------------------------------------------

#[tokio::test]
async fn downward_propagation_reaches_every_descendant() {
    let root = server("root");
    let (mid, _) = server_with("mid", &[(&root, "root")]);
    let (leaf, _) = server_with("leaf", &[(&mid, "mid")]);

    let s = create(&root, "from-root").await;
    converge(&[&root, &mid, &leaf], 4).await;

    assert!(all_ids(&mid).await.contains(&s), "mid should mirror root");
    assert!(
        all_ids(&leaf).await.contains(&s),
        "leaf should mirror root transitively"
    );
}

#[tokio::test]
async fn no_upward_leakage_to_ancestors() {
    let root = server("root");
    let (mid, _) = server_with("mid", &[(&root, "root")]);
    let (leaf, _) = server_with("leaf", &[(&mid, "mid")]);

    // A sonar minted at the leaf is owned by the leaf and must never flow up.
    let s = create(&leaf, "leaf-only").await;
    converge(&[&root, &mid, &leaf], 4).await;

    assert!(
        all_ids(&leaf).await.contains(&s),
        "leaf keeps its own sonar"
    );
    assert!(
        !all_ids(&mid).await.contains(&s),
        "mid (ancestor) must NOT see leaf data"
    );
    assert!(
        !all_ids(&root).await.contains(&s),
        "root (ancestor) must NOT see leaf data"
    );
}

#[tokio::test]
async fn edit_forwards_upward_and_reflects_back_down() {
    let root = server("root");
    let (mid, _) = server_with("mid", &[(&root, "root")]);
    let (leaf, _) = server_with("leaf", &[(&mid, "mid")]);

    let s = create(&root, "owned-by-root").await;
    converge(&[&root, &mid, &leaf], 4).await;

    // Editing a root-owned sonar at the leaf forwards up to the owner; the
    // confirmed result is applied back down the chain (read-your-writes).
    let edited = {
        let core = leaf.lock().await;
        core.edit_sonar(s.clone(), SonarEdit::Title("edited-at-leaf".into()))
            .await
            .unwrap()
    };
    assert_eq!(edited.title(), "edited-at-leaf");

    converge(&[&root, &mid, &leaf], 4).await;
    let on_root = {
        let core = root.lock().await;
        core.get_sonar(&s).await.unwrap()
    };
    assert_eq!(
        on_root.title(),
        "edited-at-leaf",
        "owner reflects the forwarded edit"
    );
}

#[tokio::test]
async fn discovery_sees_whole_ancestry() {
    let root = server("root");
    let (mid, _) = server_with("mid", &[(&root, "root")]);
    let (leaf, _) = server_with("leaf", &[(&mid, "mid")]);

    converge(&[&root, &mid, &leaf], 4).await;

    let origins = {
        let core = leaf.lock().await;
        core.discover(true).await.unwrap()
    };
    let ids: HashSet<OriginId> = origins.into_iter().map(|o| o.id).collect();
    assert!(ids.contains(&oid("leaf")));
    assert!(ids.contains(&oid("mid")));
    assert!(ids.contains(&oid("root")));
}

// ---------------------------------------------------------------------------
// Diamond: root <- a, root <- b, {a,b} <- leaf
// ---------------------------------------------------------------------------

#[tokio::test]
async fn diamond_dedups_to_a_single_copy() {
    let root = server("root");
    let (a, _) = server_with("a", &[(&root, "root")]);
    let (b, _) = server_with("b", &[(&root, "root")]);
    let (leaf, _) = server_with("leaf", &[(&a, "a"), (&b, "b")]);

    let s = create(&root, "shared").await;
    converge(&[&root, &a, &b, &leaf], 5).await;

    let leaf_core = leaf.lock().await;
    let sonars = leaf_core.query_sonars(&Query::All).await.unwrap();
    let copies = sonars.iter().filter(|x| x.id() == &s).count();
    assert_eq!(
        copies, 1,
        "root's sonar reaches leaf via two paths but dedups to one"
    );
}

#[tokio::test]
async fn diamond_routes_to_root_via_both_arms() {
    let root = server("root");
    let (a, _) = server_with("a", &[(&root, "root")]);
    let (b, _) = server_with("b", &[(&root, "root")]);
    let (leaf, _) = server_with("leaf", &[(&a, "a"), (&b, "b")]);

    converge(&[&root, &a, &b, &leaf], 5).await;

    // Both arms reach root; the leaf can route an edit to a root-owned sonar.
    let s = create(&root, "diamond-edit").await;
    converge(&[&root, &a, &b, &leaf], 5).await;
    let edited = {
        let core = leaf.lock().await;
        core.edit_sonar(s.clone(), SonarEdit::Title("via-diamond".into()))
            .await
            .unwrap()
    };
    assert_eq!(edited.title(), "via-diamond");
}

// ---------------------------------------------------------------------------
// Pathological: a cycle
// ---------------------------------------------------------------------------

#[tokio::test]
async fn cycle_is_rejected_by_discovery() {
    // a <-> b. Built post-hoc because a cycle can't be wired in dependency order.
    let a = server("a");
    let b = server("b");
    {
        let mut ga = a.lock().await;
        ga.add_upstream(Upstream::new(
            oid("b"),
            TTL,
            Box::new(CoreTransport::new(b.clone())),
        ));
    }
    {
        let mut gb = b.lock().await;
        gb.add_upstream(Upstream::new(
            oid("a"),
            TTL,
            Box::new(CoreTransport::new(a.clone())),
        ));
    }

    // Distance-vector discovery (origin-discovery.md): the loop surfaces once a
    // node finds its own origin in an upstream's published set, which takes a
    // couple of propagation rounds. This stays deadlock-free because each
    // `discover` is a one-hop read of a peer's cached set, never a recursion.
    let mut rejected = false;
    for _ in 0..5 {
        let ra = { a.lock().await.discover(true).await };
        let rb = { b.lock().await.discover(true).await };
        if ra.is_err() || rb.is_err() {
            rejected = true;
            break;
        }
    }
    assert!(rejected, "a cyclic topology must be rejected by discovery");
}

// ---------------------------------------------------------------------------
// Broken links
// ---------------------------------------------------------------------------

#[tokio::test]
async fn broken_link_surfaces_an_error() {
    let root = server("root");
    let (leaf, handles) = server_with("leaf", &[(&root, "root")]);
    let link = handles.into_iter().next().unwrap();

    // Healthy: refresh succeeds.
    {
        let core = leaf.lock().await;
        core.refresh(&oid("root")).await.unwrap();
    }

    // Cut the link: refresh of that upstream now errors.
    link.set_connected(false);
    let res = {
        let core = leaf.lock().await;
        core.refresh(&oid("root")).await
    };
    assert!(
        matches!(res, Err(Error::Transport(_))),
        "a dead link must report a transport error"
    );

    // Restore: refresh works again.
    link.set_connected(true);
    {
        let core = leaf.lock().await;
        core.refresh(&oid("root")).await.unwrap();
    }
}

#[tokio::test]
async fn refresh_all_attempts_every_upstream_despite_a_dead_link() {
    let a = server("a");
    let b = server("b");
    // Upstream order matters: the dead link (a) comes first, so the healthy
    // one (b) is only reached if refresh_all keeps going past the failure.
    let (leaf, handles) = server_with("leaf", &[(&a, "a"), (&b, "b")]);

    let s = create(&b, "from-b").await;
    handles[0].set_connected(false);

    let res = {
        let core = leaf.lock().await;
        core.refresh_all().await
    };
    assert!(
        matches!(res, Err(Error::Transport(_))),
        "the dead link is still reported"
    );
    assert!(
        all_ids(&leaf).await.contains(&s),
        "the healthy upstream must refresh despite the dead one"
    );
}

#[tokio::test]
async fn broken_link_does_not_lose_already_synced_data() {
    let root = server("root");
    let (leaf, handles) = server_with("leaf", &[(&root, "root")]);
    let link = handles.into_iter().next().unwrap();

    let s = create(&root, "before-outage").await;
    converge(&[&root, &leaf], 3).await;
    assert!(all_ids(&leaf).await.contains(&s));

    // Link drops; a refresh fails but the previously mirrored data survives.
    link.set_connected(false);
    let _ = {
        let core = leaf.lock().await;
        core.refresh(&oid("root")).await
    };
    assert!(
        all_ids(&leaf).await.contains(&s),
        "outage must not drop already-synced data"
    );
}
