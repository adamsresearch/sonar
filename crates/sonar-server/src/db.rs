use std::path::Path;

use sonar_common::query::{AreaQuery, SonarQuery};
use sonar_common::{Area, AreaId, Sonar, SonarId};

use crate::error::Result;

// Handles:
// - SQLite serialization
// - query execution
// - DB interfacing
pub(crate) struct Database {}

impl Database {
    /// Open (creating if absent) the SQLite-backed store at `path`.
    pub(crate) fn open(path: &Path) -> Result<Self> {
        todo!()
    }

    /// Insert or overwrite a sonar (used for local creates/edits and for
    /// pushing reconciled upstream resources).
    pub(crate) async fn put_sonar(&self, sonar: Sonar) -> Result<()> {
        todo!()
    }

    pub(crate) async fn get_sonar(&self, id: &SonarId) -> Result<Sonar> {
        todo!()
    }

    pub(crate) async fn query_sonars(&self, query: &SonarQuery) -> Result<Vec<Sonar>> {
        todo!()
    }

    pub(crate) async fn put_area(&self, area: Area) -> Result<()> {
        todo!()
    }

    pub(crate) async fn get_area(&self, id: &AreaId) -> Result<Area> {
        todo!()
    }

    pub(crate) async fn query_areas(&self, query: &AreaQuery) -> Result<Vec<Area>> {
        todo!()
    }

    pub(crate) async fn relate(&self, a: &SonarId, b: &SonarId) -> Result<()> {
        todo!()
    }

    pub(crate) async fn unrelate(&self, a: &SonarId, b: &SonarId) -> Result<()> {
        todo!()
    }

    /// Record that `sonar` is blocked by `blocked_by`.
    pub(crate) async fn block(&self, sonar: &SonarId, blocked_by: &SonarId) -> Result<()> {
        todo!()
    }

    pub(crate) async fn unblock(&self, sonar: &SonarId, blocked_by: &SonarId) -> Result<()> {
        todo!()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use sonar_common::query::{
        AreaMatch, AreaParentMatch, AreaPredicate, DateMatch, Query, RelMatch, SonarPredicate,
        StateMatch, StrMatch,
    };
    use sonar_common::{SonarClosedSubstate, SonarOpenSubstate, SonarState};

    use crate::error::Error;
    use crate::testutil::*;

    // ----- sonar CRUD -----

    #[tokio::test]
    async fn put_then_get_sonar_roundtrips() {
        let db = mem_db();
        let s = SonarBuilder::new(sid("o", 1), aid("o", 1)).title("hello").build();
        db.put_sonar(s.clone()).await.unwrap();
        assert_eq!(db.get_sonar(s.id()).await.unwrap(), s);
    }

    #[tokio::test]
    async fn get_missing_sonar_is_not_found() {
        let db = mem_db();
        let err = db.get_sonar(&sid("o", 404)).await.unwrap_err();
        assert!(matches!(err, Error::SonarNotFound(_)));
    }

    #[tokio::test]
    async fn put_is_a_monotonic_upsert() {
        // edit-propagation.md: put overwrites only when `updated_on` is newer.
        let db = mem_db();
        let id = sid("o", 1);
        let v1 = SonarBuilder::new(id.clone(), aid("o", 1)).title("v1").updated(ts(100)).build();
        let v2 = SonarBuilder::new(id.clone(), aid("o", 1)).title("v2").updated(ts(200)).build();

        db.put_sonar(v1.clone()).await.unwrap();
        db.put_sonar(v2.clone()).await.unwrap();
        assert_eq!(db.get_sonar(&id).await.unwrap().title(), "v2", "newer wins");

        // Re-applying the stale version is a no-op.
        db.put_sonar(v1).await.unwrap();
        assert_eq!(db.get_sonar(&id).await.unwrap().title(), "v2", "stale write rejected");
    }

    // ----- area CRUD -----

    #[tokio::test]
    async fn put_then_get_area_roundtrips() {
        let db = mem_db();
        let a = AreaBuilder::new(aid("o", 1)).name("inbox").build();
        db.put_area(a.clone()).await.unwrap();
        assert_eq!(db.get_area(a.id()).await.unwrap(), a);
    }

    #[tokio::test]
    async fn get_missing_area_is_not_found() {
        let db = mem_db();
        let err = db.get_area(&aid("o", 404)).await.unwrap_err();
        assert!(matches!(err, Error::AreaNotFound(_)));
    }

    // ----- sonar queries -----

    #[tokio::test]
    async fn query_all_returns_everything() {
        let db = mem_db();
        let a = SonarBuilder::new(sid("o", 1), aid("o", 1)).build();
        let b = SonarBuilder::new(sid("o", 2), aid("o", 1)).build();
        db.put_sonar(a.clone()).await.unwrap();
        db.put_sonar(b.clone()).await.unwrap();
        let got = db.query_sonars(&Query::All).await.unwrap();
        assert_eq!(id_set(&got), HashSet::from([a.id().clone(), b.id().clone()]));
    }

    #[tokio::test]
    async fn query_title_contains() {
        let db = mem_db();
        let milk = SonarBuilder::new(sid("o", 1), aid("o", 1)).title("buy milk").build();
        let eggs = SonarBuilder::new(sid("o", 2), aid("o", 1)).title("buy eggs").build();
        let call = SonarBuilder::new(sid("o", 3), aid("o", 1)).title("call mom").build();
        for s in [&milk, &eggs, &call] {
            db.put_sonar(s.clone()).await.unwrap();
        }
        let q = Query::Predicate(SonarPredicate::Title(StrMatch::Contains("buy".into())));
        assert_eq!(
            id_set(&db.query_sonars(&q).await.unwrap()),
            HashSet::from([milk.id().clone(), eggs.id().clone()])
        );
    }

    #[tokio::test]
    async fn query_by_state() {
        let db = mem_db();
        let open = SonarBuilder::new(sid("o", 1), aid("o", 1))
            .state(SonarState::Open(SonarOpenSubstate::Active))
            .build();
        let closed = SonarBuilder::new(sid("o", 2), aid("o", 1))
            .state(SonarState::Closed(SonarClosedSubstate::Complete))
            .build();
        let archived =
            SonarBuilder::new(sid("o", 3), aid("o", 1)).state(SonarState::Archived).build();
        for s in [&open, &closed, &archived] {
            db.put_sonar(s.clone()).await.unwrap();
        }

        let q = |m| Query::Predicate(SonarPredicate::State(m));
        assert_eq!(
            id_set(&db.query_sonars(&q(StateMatch::IsOpen)).await.unwrap()),
            HashSet::from([open.id().clone()])
        );
        assert_eq!(
            id_set(&db.query_sonars(&q(StateMatch::IsClosed)).await.unwrap()),
            HashSet::from([closed.id().clone()])
        );
        assert_eq!(
            id_set(&db.query_sonars(&q(StateMatch::IsArchived)).await.unwrap()),
            HashSet::from([archived.id().clone()])
        );
    }

    #[tokio::test]
    async fn query_boolean_combinators() {
        let db = mem_db();
        let open = SonarState::Open(SonarOpenSubstate::Inactive);
        let buy_open =
            SonarBuilder::new(sid("o", 1), aid("o", 1)).title("buy milk").state(open.clone()).build();
        let buy_closed = SonarBuilder::new(sid("o", 2), aid("o", 1))
            .title("buy eggs")
            .state(SonarState::Closed(SonarClosedSubstate::Complete))
            .build();
        let call_open =
            SonarBuilder::new(sid("o", 3), aid("o", 1)).title("call mom").state(open.clone()).build();
        for s in [&buy_open, &buy_closed, &call_open] {
            db.put_sonar(s.clone()).await.unwrap();
        }

        let title_buy = Query::Predicate(SonarPredicate::Title(StrMatch::Contains("buy".into())));
        let is_open = Query::Predicate(SonarPredicate::State(StateMatch::IsOpen));

        // AND
        let and = Query::And(vec![title_buy.clone(), is_open.clone()]);
        assert_eq!(
            id_set(&db.query_sonars(&and).await.unwrap()),
            HashSet::from([buy_open.id().clone()])
        );
        // OR
        let or = Query::Or(vec![title_buy.clone(), is_open.clone()]);
        assert_eq!(
            id_set(&db.query_sonars(&or).await.unwrap()),
            HashSet::from([buy_open.id().clone(), buy_closed.id().clone(), call_open.id().clone()])
        );
        // NOT
        let not = Query::Not(Box::new(is_open));
        assert_eq!(
            id_set(&db.query_sonars(&not).await.unwrap()),
            HashSet::from([buy_closed.id().clone()])
        );
    }

    #[tokio::test]
    async fn query_by_origin() {
        let db = mem_db();
        let home = SonarBuilder::new(sid("home", 1), aid("home", 1)).build();
        let work = SonarBuilder::new(sid("work", 1), aid("work", 1)).build();
        db.put_sonar(home.clone()).await.unwrap();
        db.put_sonar(work.clone()).await.unwrap();
        let q = Query::Predicate(SonarPredicate::Origin(oid("home")));
        assert_eq!(id_set(&db.query_sonars(&q).await.unwrap()), HashSet::from([home.id().clone()]));
    }

    #[tokio::test]
    async fn query_by_area_is_and_under() {
        let db = mem_db();
        // area tree root(1) -> child(2) -> grandchild(3)
        let root = AreaBuilder::new(aid("o", 1)).name("root").build();
        let child = AreaBuilder::new(aid("o", 2)).name("child").parent(aid("o", 1)).build();
        let grand = AreaBuilder::new(aid("o", 3)).name("grand").parent(aid("o", 2)).build();
        for a in [&root, &child, &grand] {
            db.put_area(a.clone()).await.unwrap();
        }
        let s_root = SonarBuilder::new(sid("o", 1), aid("o", 1)).build();
        let s_child = SonarBuilder::new(sid("o", 2), aid("o", 2)).build();
        let s_grand = SonarBuilder::new(sid("o", 3), aid("o", 3)).build();
        for s in [&s_root, &s_child, &s_grand] {
            db.put_sonar(s.clone()).await.unwrap();
        }

        let is = Query::Predicate(SonarPredicate::Area(AreaMatch::Is(aid("o", 2))));
        assert_eq!(
            id_set(&db.query_sonars(&is).await.unwrap()),
            HashSet::from([s_child.id().clone()])
        );

        let under = Query::Predicate(SonarPredicate::Area(AreaMatch::Under(aid("o", 1))));
        assert_eq!(
            id_set(&db.query_sonars(&under).await.unwrap()),
            HashSet::from([s_root.id().clone(), s_child.id().clone(), s_grand.id().clone()])
        );
    }

    #[tokio::test]
    async fn query_by_date() {
        let db = mem_db();
        let early = SonarBuilder::new(sid("o", 1), aid("o", 1)).show(ts(100)).build();
        let late = SonarBuilder::new(sid("o", 2), aid("o", 1)).show(ts(300)).build();
        let undated = SonarBuilder::new(sid("o", 3), aid("o", 1)).build();
        for s in [&early, &late, &undated] {
            db.put_sonar(s.clone()).await.unwrap();
        }

        let before = Query::Predicate(SonarPredicate::Show(DateMatch::Before(ts(200))));
        assert_eq!(
            id_set(&db.query_sonars(&before).await.unwrap()),
            HashSet::from([early.id().clone()])
        );
        let set = Query::Predicate(SonarPredicate::Show(DateMatch::IsSet));
        assert_eq!(
            id_set(&db.query_sonars(&set).await.unwrap()),
            HashSet::from([early.id().clone(), late.id().clone()])
        );
        let unset = Query::Predicate(SonarPredicate::Show(DateMatch::IsUnset));
        assert_eq!(
            id_set(&db.query_sonars(&unset).await.unwrap()),
            HashSet::from([undated.id().clone()])
        );
    }

    #[tokio::test]
    async fn query_by_relations() {
        let db = mem_db();
        let parent = SonarBuilder::new(sid("o", 1), aid("o", 1)).build();
        let child = SonarBuilder::new(sid("o", 2), aid("o", 1)).parent(sid("o", 1)).build();
        let x = SonarBuilder::new(sid("o", 3), aid("o", 1)).build();
        let y = SonarBuilder::new(sid("o", 4), aid("o", 1)).build();
        for s in [&parent, &child, &x, &y] {
            db.put_sonar(s.clone()).await.unwrap();
        }
        db.relate(x.id(), y.id()).await.unwrap();
        db.block(x.id(), y.id()).await.unwrap(); // x is blocked by y

        let q = |m| Query::Predicate(SonarPredicate::Rel(m));
        assert_eq!(
            id_set(&db.query_sonars(&q(RelMatch::HasParent)).await.unwrap()),
            HashSet::from([child.id().clone()])
        );
        assert_eq!(
            id_set(&db.query_sonars(&q(RelMatch::HasChildren)).await.unwrap()),
            HashSet::from([parent.id().clone()])
        );
        assert_eq!(
            id_set(&db.query_sonars(&q(RelMatch::RelatedTo(x.id().clone()))).await.unwrap()),
            HashSet::from([y.id().clone()])
        );
        assert_eq!(
            id_set(&db.query_sonars(&q(RelMatch::IsBlocked)).await.unwrap()),
            HashSet::from([x.id().clone()])
        );
        assert_eq!(
            id_set(&db.query_sonars(&q(RelMatch::IsBlockedBy(y.id().clone()))).await.unwrap()),
            HashSet::from([x.id().clone()])
        );
        assert_eq!(
            id_set(&db.query_sonars(&q(RelMatch::Blocks(x.id().clone()))).await.unwrap()),
            HashSet::from([y.id().clone()])
        );
    }

    #[tokio::test]
    async fn unrelate_and_unblock_remove_edges() {
        let db = mem_db();
        let x = SonarBuilder::new(sid("o", 1), aid("o", 1)).build();
        let y = SonarBuilder::new(sid("o", 2), aid("o", 1)).build();
        db.put_sonar(x.clone()).await.unwrap();
        db.put_sonar(y.clone()).await.unwrap();

        db.relate(x.id(), y.id()).await.unwrap();
        db.unrelate(x.id(), y.id()).await.unwrap();
        let rel = Query::Predicate(SonarPredicate::Rel(RelMatch::RelatedTo(x.id().clone())));
        assert!(db.query_sonars(&rel).await.unwrap().is_empty());

        db.block(x.id(), y.id()).await.unwrap();
        db.unblock(x.id(), y.id()).await.unwrap();
        let blocked = Query::Predicate(SonarPredicate::Rel(RelMatch::IsBlocked));
        assert!(db.query_sonars(&blocked).await.unwrap().is_empty());
    }

    // ----- area queries -----

    #[tokio::test]
    async fn query_areas_by_parent_name_archived() {
        let db = mem_db();
        let root = AreaBuilder::new(aid("o", 1)).name("root").build();
        let child = AreaBuilder::new(aid("o", 2)).name("child").parent(aid("o", 1)).build();
        let archived =
            AreaBuilder::new(aid("o", 3)).name("old").parent(aid("o", 1)).archived(ts(50)).build();
        for a in [&root, &child, &archived] {
            db.put_area(a.clone()).await.unwrap();
        }

        let is_root = Query::Predicate(AreaPredicate::Parent(AreaParentMatch::IsRoot));
        assert_eq!(
            area_id_set(&db.query_areas(&is_root).await.unwrap()),
            HashSet::from([root.id().clone()])
        );
        let under_root = Query::Predicate(AreaPredicate::Parent(AreaParentMatch::ParentIs(aid("o", 1))));
        assert_eq!(
            area_id_set(&db.query_areas(&under_root).await.unwrap()),
            HashSet::from([child.id().clone(), archived.id().clone()])
        );
        let by_name = Query::Predicate(AreaPredicate::Name(StrMatch::Eq("child".into())));
        assert_eq!(
            area_id_set(&db.query_areas(&by_name).await.unwrap()),
            HashSet::from([child.id().clone()])
        );
        let is_archived = Query::Predicate(AreaPredicate::Archived(DateMatch::IsSet));
        assert_eq!(
            area_id_set(&db.query_areas(&is_archived).await.unwrap()),
            HashSet::from([archived.id().clone()])
        );
    }
}
