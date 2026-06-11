use std::collections::HashMap;
use std::path::Path;

use jiff::Timestamp;
use sqlx::sqlite::{SqlitePoolOptions, SqliteRow};
use sqlx::{Row, SqlitePool};

use sonar_common::query::{
    AreaMatch, AreaParentMatch, AreaPredicate, AreaQuery, DateMatch, Query, RelMatch,
    SonarPredicate, SonarQuery, StateMatch, StrMatch,
};
use sonar_common::{
    Area, AreaId, Id, OriginId, Sonar, SonarClosedSubstate, SonarHistory, SonarId,
    SonarOpenSubstate, SonarState,
};

use crate::error::{Error, Result};
use crate::upstream::{Blocker, Related};

// A fully relational schema: every queryable field is its own column, so the
// query engine (see `translate`) can push filtering down into SQLite rather
// than loading rows and evaluating in Rust. There is deliberately no JSON.
//
// Ids are (origin, local): `local` is a resource's own number within its
// origin; foreign references store the referenced number under a `_inner`
// column. State is split into a `state` discriminant (open/closed/archived)
// and a nullable `substate` (active/inactive/complete/incomplete). A sonar's
// state-change `history` lives in its own ordered child table.
const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS areas (
        origin TEXT NOT NULL,
        local INTEGER NOT NULL,
        parent_origin TEXT,
        parent_inner INTEGER,
        name TEXT NOT NULL,
        created INTEGER NOT NULL,
        updated INTEGER NOT NULL,
        archived INTEGER,
        PRIMARY KEY (origin, local));
    CREATE TABLE IF NOT EXISTS sonars (
        origin TEXT NOT NULL,
        local INTEGER NOT NULL,
        area_origin TEXT NOT NULL,
        area_inner INTEGER NOT NULL,
        parent_origin TEXT,
        parent_inner INTEGER,
        title TEXT NOT NULL,
        description TEXT NOT NULL,
        created INTEGER NOT NULL,
        updated INTEGER NOT NULL,
        show_on INTEGER,
        do_on INTEGER,
        due_on INTEGER,
        state TEXT NOT NULL,
        substate TEXT,
        PRIMARY KEY (origin, local));
    CREATE TABLE IF NOT EXISTS sonar_history (
        origin TEXT NOT NULL,
        local INTEGER NOT NULL,
        seq INTEGER NOT NULL,
        from_state TEXT,
        from_substate TEXT,
        to_state TEXT NOT NULL,
        to_substate TEXT,
        at INTEGER NOT NULL,
        PRIMARY KEY (origin, local, seq));
    CREATE TABLE IF NOT EXISTS relations (
        a_origin TEXT NOT NULL, a_inner INTEGER NOT NULL,
        b_origin TEXT NOT NULL, b_inner INTEGER NOT NULL,
        created INTEGER NOT NULL,
        PRIMARY KEY (a_origin, a_inner, b_origin, b_inner));
    CREATE TABLE IF NOT EXISTS blockers (
        blocked_origin TEXT NOT NULL, blocked_inner INTEGER NOT NULL,
        blocker_origin TEXT NOT NULL, blocker_inner INTEGER NOT NULL,
        created INTEGER NOT NULL,
        PRIMARY KEY (blocked_origin, blocked_inner, blocker_origin, blocker_inner));
";

const SONAR_COLS: &str = "s.origin, s.local, s.area_origin, s.area_inner, s.parent_origin, \
    s.parent_inner, s.title, s.description, s.created, s.updated, s.show_on, s.do_on, s.due_on, \
    s.state, s.substate";

const AREA_COLS: &str =
    "a.origin, a.local, a.parent_origin, a.parent_inner, a.name, a.created, a.updated, a.archived";

// Inclusive ancestor closure of every area: one (origin, local) -> (anc_origin,
// anc_local) row per area/ancestor pair (each area is its own ancestor). Lets
// `Under` predicates resolve area-tree containment entirely in SQL. Emitted
// only when a query actually needs it (see `Sql::needs_anc`).
const AREA_ANC_CTE: &str = "WITH RECURSIVE area_anc(origin, local, anc_origin, anc_local) AS (
    SELECT origin, local, origin, local FROM areas
    UNION ALL
    SELECT aa.origin, aa.local, ar.parent_origin, ar.parent_inner
    FROM area_anc aa
    JOIN areas ar ON ar.origin = aa.anc_origin AND ar.local = aa.anc_local
    WHERE ar.parent_origin IS NOT NULL
) ";

// Handles:
// - SQLite persistence (a column per queryable field; no JSON)
// - translating a `Query` AST into a SQL `WHERE` clause and running it
// - DB interfacing
pub(crate) struct Database {
    pool: SqlitePool,
    schema: tokio::sync::OnceCell<()>,
}

impl Database {
    /// Open (creating if absent) the SQLite-backed store at `path`. The pool is
    /// lazy; the schema is created on first use (`pool`).
    pub(crate) fn open(path: &Path) -> Result<Self> {
        let url = if path == Path::new(":memory:") {
            "sqlite::memory:".to_string()
        } else {
            format!("sqlite://{}?mode=rwc", path.display())
        };
        let pool = SqlitePoolOptions::new()
            // Keep a single connection so an in-memory DB persists for this pool.
            .max_connections(1)
            .connect_lazy(&url)?;
        Ok(Database {
            pool,
            schema: tokio::sync::OnceCell::new(),
        })
    }

    pub(crate) async fn healthcheck(&self) -> Result<()> {
        sqlx::query("SELECT 1").execute(self.pool().await?).await?;
        Ok(())
    }

    /// The connection pool, ensuring the schema has been created exactly once.
    async fn pool(&self) -> Result<&SqlitePool> {
        self.schema
            .get_or_try_init(|| async {
                sqlx::raw_sql(SCHEMA).execute(&self.pool).await?;
                Ok::<(), Error>(())
            })
            .await?;
        Ok(&self.pool)
    }

    /// Insert or overwrite a sonar — but only when the incoming `updated_on` is
    /// newer than the stored one (the monotonic guard from edit-propagation.md),
    /// enforced atomically by the `ON CONFLICT ... WHERE` upsert. The
    /// state-change history is rewritten in the same transaction, but only when
    /// the upsert actually took effect (so a stale write leaves history intact).
    pub(crate) async fn put_sonar(&self, sonar: Sonar) -> Result<()> {
        let pool = self.pool().await?;
        let (state, substate) = encode_state(sonar.state());
        let mut tx = pool.begin().await?;
        let res = sqlx::query(
            "INSERT INTO sonars (origin, local, area_origin, area_inner, parent_origin,
                 parent_inner, title, description, created, updated, show_on, do_on, due_on,
                 state, substate)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(origin, local) DO UPDATE SET
                 area_origin = excluded.area_origin, area_inner = excluded.area_inner,
                 parent_origin = excluded.parent_origin, parent_inner = excluded.parent_inner,
                 title = excluded.title, description = excluded.description,
                 created = excluded.created, updated = excluded.updated,
                 show_on = excluded.show_on, do_on = excluded.do_on, due_on = excluded.due_on,
                 state = excluded.state, substate = excluded.substate
             WHERE excluded.updated > sonars.updated",
        )
        .bind(sonar.id().origin.as_str())
        .bind(sonar.id().inner.cast_signed())
        .bind(sonar.area().origin.as_str())
        .bind(sonar.area().inner.cast_signed())
        .bind(sonar.parent().map(|p| p.origin.as_str()))
        .bind(sonar.parent().map(|p| p.inner.cast_signed()))
        .bind(sonar.title())
        .bind(sonar.description())
        .bind(nanos(sonar.created_on()))
        .bind(nanos(sonar.updated_on()))
        .bind(sonar.show_on().map(nanos))
        .bind(sonar.do_on().map(nanos))
        .bind(sonar.due_on().map(nanos))
        .bind(state)
        .bind(substate)
        .execute(&mut *tx)
        .await?;

        if res.rows_affected() > 0 {
            sqlx::query("DELETE FROM sonar_history WHERE origin = ? AND local = ?")
                .bind(sonar.id().origin.as_str())
                .bind(sonar.id().inner.cast_signed())
                .execute(&mut *tx)
                .await?;
            for (seq, h) in sonar.history().iter().enumerate() {
                let (to_state, to_substate) = encode_state(h.to_state());
                let (from_state, from_substate) = match h.from_state() {
                    Some(s) => {
                        let (st, sub) = encode_state(s);
                        (Some(st), sub)
                    }
                    None => (None, None),
                };
                sqlx::query(
                    "INSERT INTO sonar_history (origin, local, seq, from_state, from_substate,
                         to_state, to_substate, at)
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                )
                .bind(sonar.id().origin.as_str())
                .bind(sonar.id().inner.cast_signed())
                .bind(seq as i64)
                .bind(from_state)
                .bind(from_substate)
                .bind(to_state)
                .bind(to_substate)
                .bind(nanos(h.at()))
                .execute(&mut *tx)
                .await?;
            }
        }

        tx.commit().await?;
        Ok(())
    }

    pub(crate) async fn get_sonar(&self, id: &SonarId) -> Result<Sonar> {
        let pool = self.pool().await?;
        let row = sqlx::query(&format!(
            "SELECT {SONAR_COLS} FROM sonars s WHERE s.origin = ? AND s.local = ?"
        ))
        .bind(id.origin.as_str())
        .bind(id.inner.cast_signed())
        .fetch_optional(pool)
        .await?;
        match row {
            Some(r) => row_to_sonar(&r, load_history(pool, id).await?),
            None => Err(Error::SonarNotFound(id.clone())),
        }
    }

    pub(crate) async fn contains_sonar(&self, id: &SonarId) -> Result<bool> {
        let pool = self.pool().await?;
        let row: (i64,) =
            sqlx::query_as("SELECT EXISTS(SELECT 1 FROM sonars WHERE origin = ? AND local = ?)")
                .bind(id.origin.as_str())
                .bind(id.inner.cast_signed())
                .fetch_one(pool)
                .await?;
        Ok(row.0 != 0)
    }

    pub(crate) async fn query_sonars(&self, query: &SonarQuery) -> Result<Vec<Sonar>> {
        let pool = self.pool().await?;
        let mut sql = Sql::new();
        let where_clause = translate(query, &mut sql, &sonar_clause);
        let cte = if sql.needs_anc { AREA_ANC_CTE } else { "" };
        let stmt = format!("{cte}SELECT {SONAR_COLS} FROM sonars s WHERE {where_clause}");
        let rows = sql.bind(sqlx::query(&stmt)).fetch_all(pool).await?;

        // One query for the histories of every matched sonar (same translated
        // WHERE, bound a second time) rather than one query per row.
        let hist_stmt = format!(
            "{cte}SELECT h.origin, h.local, h.from_state, h.from_substate, h.to_state,
                 h.to_substate, h.at
             FROM sonar_history h JOIN sonars s ON s.origin = h.origin AND s.local = h.local
             WHERE {where_clause} ORDER BY h.origin, h.local, h.seq"
        );
        let hist_rows = sql.bind(sqlx::query(&hist_stmt)).fetch_all(pool).await?;
        let mut histories: HashMap<SonarId, Vec<SonarHistory>> = HashMap::new();
        for r in &hist_rows {
            let id: SonarId = id_at(r, "origin", "local")?;
            histories.entry(id).or_default().push(history_at(r)?);
        }

        let mut out = Vec::with_capacity(rows.len());
        for r in &rows {
            let id: SonarId = id_at(r, "origin", "local")?;
            let history = histories.remove(&id).unwrap_or_default();
            out.push(row_to_sonar(r, history)?);
        }
        Ok(out)
    }

    pub(crate) async fn put_area(&self, area: Area) -> Result<()> {
        let pool = self.pool().await?;
        sqlx::query(
            "INSERT INTO areas (origin, local, parent_origin, parent_inner, name, created,
                 updated, archived)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(origin, local) DO UPDATE SET
                 parent_origin = excluded.parent_origin, parent_inner = excluded.parent_inner,
                 name = excluded.name, created = excluded.created, updated = excluded.updated,
                 archived = excluded.archived
             WHERE excluded.updated > areas.updated",
        )
        .bind(area.id().origin.as_str())
        .bind(area.id().inner.cast_signed())
        .bind(area.parent().map(|p| p.origin.as_str()))
        .bind(area.parent().map(|p| p.inner.cast_signed()))
        .bind(area.name())
        .bind(nanos(area.created_on()))
        .bind(nanos(area.updated_on()))
        .bind(area.archived_on().map(nanos))
        .execute(pool)
        .await?;
        Ok(())
    }

    pub(crate) async fn get_area(&self, id: &AreaId) -> Result<Area> {
        let pool = self.pool().await?;
        let row = sqlx::query(&format!(
            "SELECT {AREA_COLS} FROM areas a WHERE a.origin = ? AND a.local = ?"
        ))
        .bind(id.origin.as_str())
        .bind(id.inner.cast_signed())
        .fetch_optional(pool)
        .await?;
        match row {
            Some(r) => Ok(row_to_area(&r)?),
            None => Err(Error::AreaNotFound(id.clone())),
        }
    }

    pub(crate) async fn contains_area(&self, id: &AreaId) -> Result<bool> {
        let pool = self.pool().await?;
        let row: (i64,) =
            sqlx::query_as("SELECT EXISTS(SELECT 1 FROM areas WHERE origin = ? AND local = ?)")
                .bind(id.origin.as_str())
                .bind(id.inner.cast_signed())
                .fetch_one(pool)
                .await?;
        Ok(row.0 != 0)
    }

    pub(crate) async fn query_areas(&self, query: &AreaQuery) -> Result<Vec<Area>> {
        let pool = self.pool().await?;
        let mut sql = Sql::new();
        let where_clause = translate(query, &mut sql, &area_clause);
        let cte = if sql.needs_anc { AREA_ANC_CTE } else { "" };
        let stmt = format!("{cte}SELECT {AREA_COLS} FROM areas a WHERE {where_clause}");
        let rows = sql.bind(sqlx::query(&stmt)).fetch_all(pool).await?;
        rows.iter().map(row_to_area).collect()
    }

    pub(crate) async fn relate(&self, a: &SonarId, b: &SonarId) -> Result<()> {
        let pool = self.pool().await?;
        let (lo, hi) = canon(a, b);
        sqlx::query(
            "INSERT OR IGNORE INTO relations (a_origin, a_inner, b_origin, b_inner, created)
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(lo.origin.as_str())
        .bind(lo.inner.cast_signed())
        .bind(hi.origin.as_str())
        .bind(hi.inner.cast_signed())
        .bind(nanos(Timestamp::now()))
        .execute(pool)
        .await?;
        Ok(())
    }

    pub(crate) async fn unrelate(&self, a: &SonarId, b: &SonarId) -> Result<()> {
        let pool = self.pool().await?;
        let (lo, hi) = canon(a, b);
        sqlx::query(
            "DELETE FROM relations WHERE a_origin = ? AND a_inner = ? AND b_origin = ? AND b_inner = ?",
        )
        .bind(lo.origin.as_str())
        .bind(lo.inner.cast_signed())
        .bind(hi.origin.as_str())
        .bind(hi.inner.cast_signed())
        .execute(pool)
        .await
        ?;
        Ok(())
    }

    /// Record that `sonar` is blocked by `blocked_by`.
    pub(crate) async fn block(&self, sonar: &SonarId, blocked_by: &SonarId) -> Result<()> {
        let pool = self.pool().await?;
        sqlx::query(
            "INSERT OR IGNORE INTO blockers (blocked_origin, blocked_inner, blocker_origin,
                 blocker_inner, created)
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(sonar.origin.as_str())
        .bind(sonar.inner.cast_signed())
        .bind(blocked_by.origin.as_str())
        .bind(blocked_by.inner.cast_signed())
        .bind(nanos(Timestamp::now()))
        .execute(pool)
        .await?;
        Ok(())
    }

    pub(crate) async fn unblock(&self, sonar: &SonarId, blocked_by: &SonarId) -> Result<()> {
        let pool = self.pool().await?;
        sqlx::query(
            "DELETE FROM blockers WHERE blocked_origin = ? AND blocked_inner = ?
                 AND blocker_origin = ? AND blocker_inner = ?",
        )
        .bind(sonar.origin.as_str())
        .bind(sonar.inner.cast_signed())
        .bind(blocked_by.origin.as_str())
        .bind(blocked_by.inner.cast_signed())
        .execute(pool)
        .await?;
        Ok(())
    }

    /// All blocking edges, for assembling an upstream snapshot.
    pub(crate) async fn blockers(&self) -> Result<Vec<Blocker>> {
        let pool = self.pool().await?;
        let rows = sqlx::query(
            "SELECT blocked_origin, blocked_inner, blocker_origin, blocker_inner, created
             FROM blockers",
        )
        .fetch_all(pool)
        .await?;
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            out.push(Blocker {
                blocked: id_at(&r, "blocked_origin", "blocked_inner")?,
                blocker: id_at(&r, "blocker_origin", "blocker_inner")?,
                created_on: from_nanos(r.try_get("created")?),
            });
        }
        Ok(out)
    }

    /// All relation edges, for assembling an upstream snapshot.
    pub(crate) async fn relations(&self) -> Result<Vec<Related>> {
        let pool = self.pool().await?;
        let rows =
            sqlx::query("SELECT a_origin, a_inner, b_origin, b_inner, created FROM relations")
                .fetch_all(pool)
                .await?;
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            out.push(Related {
                a: id_at(&r, "a_origin", "a_inner")?,
                b: id_at(&r, "b_origin", "b_inner")?,
                created_on: from_nanos(r.try_get("created")?),
            });
        }
        Ok(out)
    }
}

// ----- query translation -----

/// A SQL value to bind. Every bound parameter in this module is either text (an
/// origin string, title, state name, …) or an integer (a local id or a
/// nanosecond timestamp) — never NULL, since NULL-ness is expressed in the SQL
/// itself (`IS NULL` / `IS NOT NULL`).
enum Val {
    Text(String),
    Int(i64),
}

/// Accumulates the bind parameters for a translated query, in `?`-placeholder
/// order, plus a flag for whether the area-ancestor CTE must be prepended.
struct Sql {
    params: Vec<Val>,
    needs_anc: bool,
}

impl Sql {
    fn new() -> Self {
        Sql {
            params: Vec::new(),
            needs_anc: false,
        }
    }

    fn text(&mut self, s: &str) {
        self.params.push(Val::Text(s.to_string()));
    }

    fn int(&mut self, i: i64) {
        self.params.push(Val::Int(i));
    }

    /// Bind the accumulated parameters onto a prepared query, in order.
    fn bind<'q>(
        &'q self,
        mut q: sqlx::query::Query<'q, sqlx::Sqlite, sqlx::sqlite::SqliteArguments<'q>>,
    ) -> sqlx::query::Query<'q, sqlx::Sqlite, sqlx::sqlite::SqliteArguments<'q>> {
        for v in &self.params {
            q = match v {
                Val::Text(s) => q.bind(s.as_str()),
                Val::Int(i) => q.bind(*i),
            };
        }
        q
    }
}

/// Translate a `Query` AST into a boolean SQL expression, pushing bind values
/// into `sql`. The `pred` closure renders a single (entity-specific) predicate.
/// Each predicate is parenthesized so it composes safely under `NOT`/`AND`/`OR`.
fn translate<P>(q: &Query<P>, sql: &mut Sql, pred: &impl Fn(&P, &mut Sql) -> String) -> String {
    match q {
        Query::All => "1".to_string(),
        Query::Predicate(p) => format!("({})", pred(p, sql)),
        Query::Not(b) => format!("(NOT {})", translate(b, sql, pred)),
        Query::And(v) => {
            if v.is_empty() {
                return "1".to_string();
            }
            let parts: Vec<_> = v.iter().map(|x| translate(x, sql, pred)).collect();
            format!("({})", parts.join(" AND "))
        }
        Query::Or(v) => {
            if v.is_empty() {
                return "0".to_string();
            }
            let parts: Vec<_> = v.iter().map(|x| translate(x, sql, pred)).collect();
            format!("({})", parts.join(" OR "))
        }
    }
}

/// Literal, case-sensitive string matching (mirrors Rust's `str` methods, not
/// SQL `LIKE`): `instr`/`substr` keep `%`/`_` and case significant.
fn str_clause(col: &str, m: &StrMatch, sql: &mut Sql) -> String {
    match m {
        StrMatch::Eq(x) => {
            sql.text(x);
            format!("{col} = ?")
        }
        StrMatch::Contains(x) => {
            sql.text(x);
            format!("instr({col}, ?) > 0")
        }
        StrMatch::StartsWith(x) => {
            sql.text(x);
            sql.text(x);
            format!("substr({col}, 1, length(?)) = ?")
        }
        StrMatch::EndsWith(x) => {
            sql.text(x);
            sql.text(x);
            format!("substr({col}, -length(?)) = ?")
        }
    }
}

/// Date matching against a (possibly NULL) nanosecond column. A bounded match
/// also requires the column be set, mirroring `Option::is_some_and`.
fn date_clause(col: &str, m: &DateMatch, sql: &mut Sql) -> String {
    match m {
        DateMatch::Before(t) => {
            sql.int(nanos(*t));
            format!("{col} IS NOT NULL AND {col} < ?")
        }
        DateMatch::After(t) => {
            sql.int(nanos(*t));
            format!("{col} IS NOT NULL AND {col} > ?")
        }
        DateMatch::Between(a, b) => {
            sql.int(nanos(*a));
            sql.int(nanos(*b));
            format!("{col} IS NOT NULL AND {col} >= ? AND {col} <= ?")
        }
        DateMatch::IsSet => format!("{col} IS NOT NULL"),
        DateMatch::IsUnset => format!("{col} IS NULL"),
    }
}

/// A single concrete state as a `(state = ? AND substate …)` test.
fn state_is(s: &SonarState, sql: &mut Sql) -> String {
    let (state, substate) = encode_state(s);
    sql.text(state);
    match substate {
        Some(sub) => {
            sql.text(sub);
            "s.state = ? AND s.substate = ?".to_string()
        }
        None => "s.state = ? AND s.substate IS NULL".to_string(),
    }
}

fn state_clause(m: &StateMatch, sql: &mut Sql) -> String {
    match m {
        StateMatch::Is(x) => state_is(x, sql),
        StateMatch::OneOf(xs) => {
            if xs.is_empty() {
                return "0".to_string();
            }
            let parts: Vec<_> = xs
                .iter()
                .map(|x| format!("({})", state_is(x, sql)))
                .collect();
            parts.join(" OR ")
        }
        StateMatch::IsOpen => {
            sql.text("open");
            "s.state = ?".to_string()
        }
        StateMatch::IsClosed => {
            sql.text("closed");
            "s.state = ?".to_string()
        }
        StateMatch::IsArchived => {
            sql.text("archived");
            "s.state = ?".to_string()
        }
    }
}

fn sonar_area_clause(m: &AreaMatch, sql: &mut Sql) -> String {
    match m {
        AreaMatch::Is(a) => {
            sql.text(a.origin.as_str());
            sql.int(a.inner.cast_signed());
            "s.area_origin = ? AND s.area_inner = ?".to_string()
        }
        AreaMatch::Under(a) => {
            sql.needs_anc = true;
            sql.text(a.origin.as_str());
            sql.int(a.inner.cast_signed());
            "EXISTS (SELECT 1 FROM area_anc t WHERE t.origin = s.area_origin
                 AND t.local = s.area_inner AND t.anc_origin = ? AND t.anc_local = ?)"
                .to_string()
        }
    }
}

fn rel_clause(m: &RelMatch, sql: &mut Sql) -> String {
    match m {
        RelMatch::HasParent => "s.parent_origin IS NOT NULL".to_string(),
        RelMatch::ParentIs(id) => {
            sql.text(id.origin.as_str());
            sql.int(id.inner.cast_signed());
            "s.parent_origin = ? AND s.parent_inner = ?".to_string()
        }
        RelMatch::HasChildren => "EXISTS (SELECT 1 FROM sonars c WHERE c.parent_origin = s.origin
                 AND c.parent_inner = s.local)"
            .to_string(),
        RelMatch::Blocks(t) => {
            sql.text(t.origin.as_str());
            sql.int(t.inner.cast_signed());
            "EXISTS (SELECT 1 FROM blockers b WHERE b.blocker_origin = s.origin
                 AND b.blocker_inner = s.local AND b.blocked_origin = ? AND b.blocked_inner = ?)"
                .to_string()
        }
        RelMatch::IsBlockedBy(o) => {
            sql.text(o.origin.as_str());
            sql.int(o.inner.cast_signed());
            "EXISTS (SELECT 1 FROM blockers b WHERE b.blocked_origin = s.origin
                 AND b.blocked_inner = s.local AND b.blocker_origin = ? AND b.blocker_inner = ?)"
                .to_string()
        }
        RelMatch::IsBlocked => "EXISTS (SELECT 1 FROM blockers b WHERE b.blocked_origin = s.origin
                 AND b.blocked_inner = s.local)"
            .to_string(),
        RelMatch::RelatedTo(o) => {
            sql.text(o.origin.as_str());
            sql.int(o.inner.cast_signed());
            sql.text(o.origin.as_str());
            sql.int(o.inner.cast_signed());
            "EXISTS (SELECT 1 FROM relations r WHERE
                 (r.a_origin = s.origin AND r.a_inner = s.local AND r.b_origin = ? AND r.b_inner = ?)
              OR (r.a_origin = ? AND r.a_inner = ? AND r.b_origin = s.origin AND r.b_inner = s.local))"
                .to_string()
        }
    }
}

fn sonar_clause(p: &SonarPredicate, sql: &mut Sql) -> String {
    match p {
        SonarPredicate::Title(m) => str_clause("s.title", m, sql),
        SonarPredicate::Description(m) => str_clause("s.description", m, sql),
        SonarPredicate::Origin(o) => {
            sql.text(o.as_str());
            "s.origin = ?".to_string()
        }
        SonarPredicate::Area(m) => sonar_area_clause(m, sql),
        SonarPredicate::State(m) => state_clause(m, sql),
        SonarPredicate::Show(m) => date_clause("s.show_on", m, sql),
        SonarPredicate::Do(m) => date_clause("s.do_on", m, sql),
        SonarPredicate::Due(m) => date_clause("s.due_on", m, sql),
        SonarPredicate::Created(m) => date_clause("s.created", m, sql),
        SonarPredicate::Updated(m) => date_clause("s.updated", m, sql),
        SonarPredicate::Rel(m) => rel_clause(m, sql),
    }
}

fn area_parent_clause(m: &AreaParentMatch, sql: &mut Sql) -> String {
    match m {
        AreaParentMatch::IsRoot => "a.parent_origin IS NULL".to_string(),
        AreaParentMatch::HasParent => "a.parent_origin IS NOT NULL".to_string(),
        AreaParentMatch::ParentIs(id) => {
            sql.text(id.origin.as_str());
            sql.int(id.inner.cast_signed());
            "a.parent_origin = ? AND a.parent_inner = ?".to_string()
        }
        AreaParentMatch::Under(id) => {
            sql.needs_anc = true;
            sql.text(id.origin.as_str());
            sql.int(id.inner.cast_signed());
            // Strict ancestry: `id` is an ancestor of `a`, but not `a` itself.
            "EXISTS (SELECT 1 FROM area_anc t WHERE t.origin = a.origin AND t.local = a.local
                 AND t.anc_origin = ? AND t.anc_local = ?
                 AND NOT (t.origin = t.anc_origin AND t.local = t.anc_local))"
                .to_string()
        }
    }
}

fn area_clause(p: &AreaPredicate, sql: &mut Sql) -> String {
    match p {
        AreaPredicate::Name(m) => str_clause("a.name", m, sql),
        AreaPredicate::Origin(o) => {
            sql.text(o.as_str());
            "a.origin = ?".to_string()
        }
        AreaPredicate::Parent(m) => area_parent_clause(m, sql),
        AreaPredicate::Created(m) => date_clause("a.created", m, sql),
        AreaPredicate::Updated(m) => date_clause("a.updated", m, sql),
        AreaPredicate::Archived(m) => date_clause("a.archived", m, sql),
    }
}

// ----- row decoding -----

fn row_to_sonar(r: &SqliteRow, history: Vec<SonarHistory>) -> Result<Sonar> {
    let id: SonarId = id_at(r, "origin", "local")?;
    let area: AreaId = id_at(r, "area_origin", "area_inner")?;
    let parent: Option<SonarId> = opt_id_at(r, "parent_origin", "parent_inner")?;
    let title: String = r.try_get("title")?;
    let description: String = r.try_get("description")?;
    let created: i64 = r.try_get("created")?;
    let updated: i64 = r.try_get("updated")?;
    let show_on: Option<i64> = r.try_get("show_on")?;
    let do_on: Option<i64> = r.try_get("do_on")?;
    let due_on: Option<i64> = r.try_get("due_on")?;
    let state: String = r.try_get("state")?;
    let substate: Option<String> = r.try_get("substate")?;
    let state = decode_state(&state, substate.as_deref())?;
    Ok(Sonar::new(id, area, title, from_nanos(created))
        .with_parent(parent)
        .with_description(description)
        .with_updated_on(from_nanos(updated))
        .with_show_on(show_on.map(from_nanos))
        .with_do_on(do_on.map(from_nanos))
        .with_due_on(due_on.map(from_nanos))
        .with_state(state)
        .with_history(history))
}

/// Decode one `sonar_history` row.
fn history_at(r: &SqliteRow) -> Result<SonarHistory> {
    let from_state: Option<String> = r.try_get("from_state")?;
    let from_substate: Option<String> = r.try_get("from_substate")?;
    let to_state: String = r.try_get("to_state")?;
    let to_substate: Option<String> = r.try_get("to_substate")?;
    let at: i64 = r.try_get("at")?;
    let from = match from_state {
        Some(s) => Some(decode_state(&s, from_substate.as_deref())?),
        None => None,
    };
    let to = decode_state(&to_state, to_substate.as_deref())?;
    Ok(SonarHistory::new(from, to, from_nanos(at)))
}

/// The full history of a single sonar (for `get_sonar`; `query_sonars` fetches
/// histories for all matched sonars in one batch instead).
async fn load_history(pool: &SqlitePool, id: &SonarId) -> Result<Vec<SonarHistory>> {
    let rows = sqlx::query(
        "SELECT from_state, from_substate, to_state, to_substate, at
         FROM sonar_history WHERE origin = ? AND local = ? ORDER BY seq",
    )
    .bind(id.origin.as_str())
    .bind(id.inner.cast_signed())
    .fetch_all(pool)
    .await?;
    rows.iter().map(history_at).collect()
}

fn row_to_area(r: &SqliteRow) -> Result<Area> {
    let id: AreaId = id_at(r, "origin", "local")?;
    let parent: Option<AreaId> = opt_id_at(r, "parent_origin", "parent_inner")?;
    let name: String = r.try_get("name")?;
    let created: i64 = r.try_get("created")?;
    let updated: i64 = r.try_get("updated")?;
    let archived: Option<i64> = r.try_get("archived")?;
    Ok(Area::new(id, name, from_nanos(created))
        .with_parent(parent)
        .with_updated_on(from_nanos(updated))
        .with_archived_on(archived.map(from_nanos)))
}

// ----- helpers -----

fn nanos(t: Timestamp) -> i64 {
    t.as_nanosecond() as i64
}

fn from_nanos(n: i64) -> Timestamp {
    Timestamp::from_nanosecond(n as i128).expect("valid timestamp")
}

/// Read an `Id` (sonar or area, per the inferred kind) from an
/// (origin, local) column pair.
fn id_at<K>(r: &SqliteRow, origin: &str, inner: &str) -> Result<Id<K>> {
    let o: String = r.try_get(origin)?;
    let n: i64 = r.try_get(inner)?;
    Ok(Id::new(OriginId::new(o), n.cast_unsigned()))
}

/// Read an optional `Id` from a nullable (origin, local) column pair.
fn opt_id_at<K>(r: &SqliteRow, origin: &str, inner: &str) -> Result<Option<Id<K>>> {
    let o: Option<String> = r.try_get(origin)?;
    let n: Option<i64> = r.try_get(inner)?;
    Ok(match (o, n) {
        (Some(o), Some(n)) => Some(Id::new(OriginId::new(o), n.cast_unsigned())),
        _ => None,
    })
}

/// Split a `SonarState` into its `(state, substate)` column encoding.
fn encode_state(s: &SonarState) -> (&'static str, Option<&'static str>) {
    match s {
        SonarState::Open(SonarOpenSubstate::Active) => ("open", Some("active")),
        SonarState::Open(SonarOpenSubstate::Inactive) => ("open", Some("inactive")),
        SonarState::Closed(SonarClosedSubstate::Complete) => ("closed", Some("complete")),
        SonarState::Closed(SonarClosedSubstate::Incomplete) => ("closed", Some("incomplete")),
        SonarState::Archived => ("archived", None),
    }
}

fn decode_state(state: &str, substate: Option<&str>) -> Result<SonarState> {
    match (state, substate) {
        ("open", Some("active")) => Ok(SonarState::Open(SonarOpenSubstate::Active)),
        ("open", Some("inactive")) => Ok(SonarState::Open(SonarOpenSubstate::Inactive)),
        ("closed", Some("complete")) => Ok(SonarState::Closed(SonarClosedSubstate::Complete)),
        ("closed", Some("incomplete")) => Ok(SonarState::Closed(SonarClosedSubstate::Incomplete)),
        ("archived", _) => Ok(SonarState::Archived),
        _ => Err(Error::Storage(format!(
            "invalid state {state:?}/{substate:?}"
        ))),
    }
}

/// Canonical (ordered) pair, so an undirected relation has one row regardless
/// of argument order.
fn canon(a: &SonarId, b: &SonarId) -> (SonarId, SonarId) {
    if (a.origin.as_str(), a.inner) <= (b.origin.as_str(), b.inner) {
        (a.clone(), b.clone())
    } else {
        (b.clone(), a.clone())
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
        let s = SonarBuilder::new(sid("o", 1), aid("o", 1))
            .title("hello")
            .build();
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
        let v1 = SonarBuilder::new(id.clone(), aid("o", 1))
            .title("v1")
            .updated(ts(100))
            .build();
        let v2 = SonarBuilder::new(id.clone(), aid("o", 1))
            .title("v2")
            .updated(ts(200))
            .build();

        db.put_sonar(v1.clone()).await.unwrap();
        db.put_sonar(v2.clone()).await.unwrap();
        assert_eq!(db.get_sonar(&id).await.unwrap().title(), "v2", "newer wins");

        // Re-applying the stale version is a no-op.
        db.put_sonar(v1).await.unwrap();
        assert_eq!(
            db.get_sonar(&id).await.unwrap().title(),
            "v2",
            "stale write rejected"
        );
    }

    #[tokio::test]
    async fn query_sonars_returns_history() {
        let db = mem_db();
        let transitioned = SonarBuilder::new(sid("o", 1), aid("o", 1))
            .build()
            .with_state_transition(SonarState::Closed(SonarClosedSubstate::Complete), ts(10));
        let plain = SonarBuilder::new(sid("o", 2), aid("o", 1)).build();
        db.put_sonar(transitioned.clone()).await.unwrap();
        db.put_sonar(plain.clone()).await.unwrap();

        let got = db.query_sonars(&Query::All).await.unwrap();
        let got_transitioned = got.iter().find(|x| x.id() == transitioned.id()).unwrap();
        assert_eq!(
            got_transitioned, &transitioned,
            "history travels with query"
        );
        let got_plain = got.iter().find(|x| x.id() == plain.id()).unwrap();
        assert!(got_plain.history().is_empty());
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
        assert_eq!(
            id_set(&got),
            HashSet::from([a.id().clone(), b.id().clone()])
        );
    }

    #[tokio::test]
    async fn query_title_contains() {
        let db = mem_db();
        let milk = SonarBuilder::new(sid("o", 1), aid("o", 1))
            .title("buy milk")
            .build();
        let eggs = SonarBuilder::new(sid("o", 2), aid("o", 1))
            .title("buy eggs")
            .build();
        let call = SonarBuilder::new(sid("o", 3), aid("o", 1))
            .title("call mom")
            .build();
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
    async fn query_title_prefix_suffix_exact() {
        let db = mem_db();
        let milk = SonarBuilder::new(sid("o", 1), aid("o", 1))
            .title("buy milk")
            .build();
        let eggs = SonarBuilder::new(sid("o", 2), aid("o", 1))
            .title("buy eggs")
            .build();
        let call = SonarBuilder::new(sid("o", 3), aid("o", 1))
            .title("call mom")
            .build();
        for s in [&milk, &eggs, &call] {
            db.put_sonar(s.clone()).await.unwrap();
        }
        let starts = Query::Predicate(SonarPredicate::Title(StrMatch::StartsWith("buy".into())));
        assert_eq!(
            id_set(&db.query_sonars(&starts).await.unwrap()),
            HashSet::from([milk.id().clone(), eggs.id().clone()])
        );
        let ends = Query::Predicate(SonarPredicate::Title(StrMatch::EndsWith("milk".into())));
        assert_eq!(
            id_set(&db.query_sonars(&ends).await.unwrap()),
            HashSet::from([milk.id().clone()])
        );
        let exact = Query::Predicate(SonarPredicate::Title(StrMatch::Eq("call mom".into())));
        assert_eq!(
            id_set(&db.query_sonars(&exact).await.unwrap()),
            HashSet::from([call.id().clone()])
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
        let archived = SonarBuilder::new(sid("o", 3), aid("o", 1))
            .state(SonarState::Archived)
            .build();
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
        // Exact state and OneOf.
        assert_eq!(
            id_set(
                &db.query_sonars(&q(StateMatch::Is(SonarState::Open(
                    SonarOpenSubstate::Active
                ))))
                .await
                .unwrap()
            ),
            HashSet::from([open.id().clone()])
        );
        assert_eq!(
            id_set(
                &db.query_sonars(&q(StateMatch::OneOf(vec![
                    SonarState::Open(SonarOpenSubstate::Active),
                    SonarState::Archived
                ])))
                .await
                .unwrap()
            ),
            HashSet::from([open.id().clone(), archived.id().clone()])
        );
    }

    #[tokio::test]
    async fn query_boolean_combinators() {
        let db = mem_db();
        let open = SonarState::Open(SonarOpenSubstate::Inactive);
        let buy_open = SonarBuilder::new(sid("o", 1), aid("o", 1))
            .title("buy milk")
            .state(open.clone())
            .build();
        let buy_closed = SonarBuilder::new(sid("o", 2), aid("o", 1))
            .title("buy eggs")
            .state(SonarState::Closed(SonarClosedSubstate::Complete))
            .build();
        let call_open = SonarBuilder::new(sid("o", 3), aid("o", 1))
            .title("call mom")
            .state(open.clone())
            .build();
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
            HashSet::from([
                buy_open.id().clone(),
                buy_closed.id().clone(),
                call_open.id().clone()
            ])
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
        assert_eq!(
            id_set(&db.query_sonars(&q).await.unwrap()),
            HashSet::from([home.id().clone()])
        );
    }

    #[tokio::test]
    async fn query_by_area_is_and_under() {
        let db = mem_db();
        // area tree root(1) -> child(2) -> grandchild(3)
        let root = AreaBuilder::new(aid("o", 1)).name("root").build();
        let child = AreaBuilder::new(aid("o", 2))
            .name("child")
            .parent(aid("o", 1))
            .build();
        let grand = AreaBuilder::new(aid("o", 3))
            .name("grand")
            .parent(aid("o", 2))
            .build();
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
            HashSet::from([
                s_root.id().clone(),
                s_child.id().clone(),
                s_grand.id().clone()
            ])
        );
    }

    #[tokio::test]
    async fn query_by_date() {
        let db = mem_db();
        let early = SonarBuilder::new(sid("o", 1), aid("o", 1))
            .show(ts(100))
            .build();
        let late = SonarBuilder::new(sid("o", 2), aid("o", 1))
            .show(ts(300))
            .build();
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
        let child = SonarBuilder::new(sid("o", 2), aid("o", 1))
            .parent(sid("o", 1))
            .build();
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
            id_set(
                &db.query_sonars(&q(RelMatch::ParentIs(parent.id().clone())))
                    .await
                    .unwrap()
            ),
            HashSet::from([child.id().clone()])
        );
        assert_eq!(
            id_set(&db.query_sonars(&q(RelMatch::HasChildren)).await.unwrap()),
            HashSet::from([parent.id().clone()])
        );
        assert_eq!(
            id_set(
                &db.query_sonars(&q(RelMatch::RelatedTo(x.id().clone())))
                    .await
                    .unwrap()
            ),
            HashSet::from([y.id().clone()])
        );
        assert_eq!(
            id_set(&db.query_sonars(&q(RelMatch::IsBlocked)).await.unwrap()),
            HashSet::from([x.id().clone()])
        );
        assert_eq!(
            id_set(
                &db.query_sonars(&q(RelMatch::IsBlockedBy(y.id().clone())))
                    .await
                    .unwrap()
            ),
            HashSet::from([x.id().clone()])
        );
        assert_eq!(
            id_set(
                &db.query_sonars(&q(RelMatch::Blocks(x.id().clone())))
                    .await
                    .unwrap()
            ),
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
        let child = AreaBuilder::new(aid("o", 2))
            .name("child")
            .parent(aid("o", 1))
            .build();
        let archived = AreaBuilder::new(aid("o", 3))
            .name("old")
            .parent(aid("o", 1))
            .archived(ts(50))
            .build();
        for a in [&root, &child, &archived] {
            db.put_area(a.clone()).await.unwrap();
        }

        let is_root = Query::Predicate(AreaPredicate::Parent(AreaParentMatch::IsRoot));
        assert_eq!(
            area_id_set(&db.query_areas(&is_root).await.unwrap()),
            HashSet::from([root.id().clone()])
        );
        let under_root = Query::Predicate(AreaPredicate::Parent(AreaParentMatch::ParentIs(aid(
            "o", 1,
        ))));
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

    #[tokio::test]
    async fn query_areas_under_is_strict() {
        let db = mem_db();
        // root(1) -> child(2) -> grand(3)
        let root = AreaBuilder::new(aid("o", 1)).name("root").build();
        let child = AreaBuilder::new(aid("o", 2))
            .name("child")
            .parent(aid("o", 1))
            .build();
        let grand = AreaBuilder::new(aid("o", 3))
            .name("grand")
            .parent(aid("o", 2))
            .build();
        for a in [&root, &child, &grand] {
            db.put_area(a.clone()).await.unwrap();
        }
        // Under(root) is strict: child and grand, but not root itself.
        let under = Query::Predicate(AreaPredicate::Parent(AreaParentMatch::Under(aid("o", 1))));
        assert_eq!(
            area_id_set(&db.query_areas(&under).await.unwrap()),
            HashSet::from([child.id().clone(), grand.id().clone()])
        );
    }
}
