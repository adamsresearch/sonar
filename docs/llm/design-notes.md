# Sonar Data Model — UI Design Notes
###### 2026-06-10

Reference material for designing a Sonar UI (input to a design tool, not a
decision record). Sonar is a client–server task management system: a Rust
server (`sonar-server`) exposes a JSON/HTTP API, and today the only client is a
CLI (`sonar-cli`). The UI would be a new client speaking the same user-facing
API. Two nouns dominate everything: **sonars** (tasks) and **areas**
(hierarchical categories). The distributed "origins/upstreams" layer mostly
surfaces in the UI as id formatting and a sync-status panel.

## Entities

### Sonar (a task)

The central noun — "everything is a sonar." Defined in
`crates/sonar-common/src/lib.rs`.

| Field | Type | Notes |
|---|---|---|
| `id` | SonarId | Canonical identity, immutable. See [IDs](#ids-and-origins). |
| `area` | AreaId | Required — every sonar belongs to exactly one area. Editable. |
| `parent` | SonarId? | Optional parent sonar (at most one ⇒ sonars form a forest). |
| `title` | string | |
| `description` | string | Plain text for now. |
| `created_on` | timestamp | Immutable. |
| `updated_on` | timestamp | Bumped on every field edit (not on relation-edge edits). |
| `show_on` | timestamp? | When the sonar should surface to the user. |
| `do_on` | timestamp? | When to work on it. |
| `due_on` | timestamp? | Deadline. |
| `state` | SonarState | See state machine below. |
| `history` | SonarHistory[] | Append-only log of state transitions: `{from_state?, to_state, at}`. |

Constraints the UI should respect:

- **Date order**: among the dates that are set, `show_on ≤ do_on ≤ due_on`.
  The server rejects violations with 400.
- **No deletion.** Sonars are never deleted — they are closed
  (complete/incomplete) or archived.
- Scheduling logic (recurrence, reminders) is explicitly out of scope of the
  data model; the dates are just data.

### Sonar state machine

State is a two-level enum:

```
Open
├── Inactive   (not being worked on right now — the initial state)
└── Active     (being worked on right now)
Closed
├── Complete   (done)
└── Incomplete (abandoned / no longer needed)
Archived
```

Any state can transition to any other; every user-visible transition appends a
`SonarHistory` entry. New sonars start as `Open(Inactive)`.

JSON shape (serde externally-tagged): `{"Open": "Inactive"}`,
`{"Closed": "Complete"}`, `"Archived"`.

### Area (a category)

A hierarchical categorization scheme. Conceptually: a sonar is something that
can be *completed*; an area is something that can't ("groceries", "homework").

| Field | Type | Notes |
|---|---|---|
| `id` | AreaId | Canonical identity, immutable. |
| `parent` | AreaId? | At most one parent ⇒ areas form a forest. |
| `name` | string | |
| `created_on` | timestamp | |
| `updated_on` | timestamp | |
| `archived_on` | timestamp? | Set ⇒ the area is archived. Areas, like sonars, are never deleted. |

### Relations between sonars

Three relation kinds:

1. **Parent/child** — stored on the sonar itself (`parent` field), at most one
   parent.
2. **Blocked-by / blocks** — directed edges stored separately from the sonar
   (edge = `{blocker, blocked, created_on}`).
3. **Related-to** — bidirectional edges stored separately (edge =
   `{a, b, created_on}`).

Block/relate edges are created and removed via sonar edits
(`Block`/`Unblock`/`Relate`/`Unrelate`) but do **not** bump the sonar's
`updated_on` and don't appear in the sonar's JSON — a UI must query for them
via relation predicates (see [Queries](#queries)). Edges cannot be edited,
only added/removed.

## IDs and origins

Every sonar and area id is a pair: `origin` (a short, globally unique string
naming the server that owns the resource) + 64 bits of random data rendered as
16 hex digits.

- Display form: `home:000000000000002a`
- URL path form: `home/000000000000002a`
- JSON form: `{"origin": "home", "inner": "000000000000002a"}`

The origin matters to users because a server can mirror other servers
("upstreams") one-way: e.g. a work server mirrors the family server, so work
clients see home tasks but not vice versa. From one client's perspective the
data is a single merged set; the origin on each id says which server owns it.
Edits to non-local resources are transparently forwarded to the owning server
— but they fail if that upstream is unreachable, so a UI should be prepared to
surface "couldn't reach the owning server" errors, and mirrored data may be up
to a refresh interval stale. Resources can never move between origins.

## Queries

Reads are served by a single query endpoint per entity kind, taking a boolean
tree (JSON-encoded AST from `crates/sonar-common/src/query.rs`):

```
Query = All | Predicate(P) | Not(Query) | And([Query]) | Or([Query])
```

Sonar predicates: `Title`/`Description` (string match: eq / contains /
starts-with / ends-with), `Origin`, `Area` (exactly this area, or this area
*and descendants*), `State` (specific state(s), or is-open / is-closed /
is-archived), `Show`/`Do`/`Due`/`Created`/`Updated` (before / after / between /
is-set / is-unset), and `Rel` (has-parent, parent-is, has-children, blocks X,
is-blocked-by X, is-blocked, related-to X).

Area predicates: `Name`, `Origin`, `Parent` (is-root / has-parent / parent-is /
under), `Created`, `Updated`, `Archived` (is-set ⇒ archived).

This is expressive enough to back most UI views directly: an inbox
(`State(IsOpen) ∧ Area(Under(x))`), a "today" view (`Do(Before(tonight))`),
a blocked-work view (`Rel(IsBlocked)`), etc.

**Saved queries** (`SavedQuery`: name + filter + sort keys + group-by) are
defined in the model — sortable by title/dates/state/area, groupable by
area/state/parent — but are *not yet persisted or served by the API*. A UI
should treat them as a client-side or near-future concept.

## API surface (user server)

JSON over HTTP, bearer-token auth (`Authorization: Bearer <api-key>`). Routes
from `crates/sonar-server/src/main.rs`:

| Route | Purpose |
|---|---|
| `POST /v1/sonars` | Create (area, parent?, title, description, show/do/due?) → Sonar |
| `GET /v1/sonars/{origin}/{inner}` | Fetch one sonar (includes history) |
| `POST /v1/sonars/{origin}/{inner}/edit` | Apply one edit: title, description, a date, parent, area, state, block/unblock, relate/unrelate |
| `POST /v1/sonars/query` | Query → Sonar[] |
| `POST /v1/areas`, `GET/POST /v1/areas/...` | Same shape for areas (edits: name, parent) |
| `GET /v1/sync/status` | This server's origin, discovered origin set, and per-upstream `{origin, dirty, last_refresh, ttl_seconds}` |
| `POST /v1/sync/discover`, `POST /v1/sync/refresh` | Manually trigger sync |
| `GET /healthz` | Unauthenticated health + sync summary |

Notable for UI design:

- Edits are **single-field**: one edit enum value per request. A form that
  changes several fields issues several requests (or batching becomes future
  API work).
- There is no list-children / list-blockers endpoint; those are query
  predicates.
- Errors are `{"error": "..."}` with conventional status codes (404 not found,
  400 invalid — e.g. date-order violations, 502 upstream unreachable).
