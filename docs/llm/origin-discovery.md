# Origin Discovery & Relation Routing
###### 2026-06-07 13:10 PDT

tl;dr — Relations can span origins, but an edge may only live on a server that knows *both* endpoints, and the natural home is the highest server descending from both. Picking that home requires each server to know which origins are reachable through each upstream — even origins that are not direct ancestors — which the static topology can't tell it. We solve this with a BGP-style reachability protocol: each server publishes the set of origins reachable upward through it, and learns its neighbors' sets. Discovery is an async distance-vector refresh — each `discover` call is a shallow read of an upstream's already-assembled cache, so a change propagates one hop per refresh (worst case `TTL × depth`). The DAG guarantees clean convergence (no count-to-infinity), loop detection is a local check, and the relation write-path treats the cache as a hint with a synchronous deep-pull fallback.

## Context

Servers form a DAG under the upstream relationship. Data flows so that descendants are a **superset** of their ancestors (a work server mirrors the family server, not vice versa). Sonars and areas cannot move between origins.

Relations (`Blocks`, `RelatedTo`) connect two sonars that may live on different origins. We store relations as edges in their own table — not as vecs on `Sonar` — so a relation has no single owning endpoint. The placement rule we want:

- An edge may only live on a server that knows **both** endpoints; a server rejects relations where it can't see both sides. This keeps "descendants are a superset of their ancestors" true for edges too.
- The natural home is the **highest** (most upstream) server that still descends from both endpoints, so the maximal set of descendants mirror it for free.

The flaw: to forward a relation toward that home, a server must know the *roughly correct origin to route to* — including origins that are **not direct ancestors**. Static topology (the list of direct upstreams) doesn't carry that information. This is a routing problem, and it needs a discovery protocol.

## Solution

A path-vector reachability protocol, in spirit like BGP, run as an asynchronous distance-vector refresh.

### Reachability model

Each server publishes one set: the origins reachable by going *up* through it.

```
published(S) = {S.origin} ∪ ⋃_{U ∈ upstreams(S)} cache_of(U)
```

`cache_of(U)` is the last set fetched from upstream `U`. `is_routable(origin)` is membership in a cached set — a sync read, no I/O. The networking analogy is exact: **upstream = interface, origin = host**, `published` = the routes learned, `is_routable` = "is there a route to this host out this interface?".

### Async refresh (distance-vector, not recursive pull)

In its default (`cache: true`) mode, `discover` does **not** trigger a recursive walk. A `discover` call from A→B is a shallow read of B's already-assembled `published` set into A's cache. Each server independently re-assembles its own `published` set on a jittered timer from its upstreams' caches. A change therefore advances one hop per refresh cycle.

`discover` also has a `cache: false` mode that performs the deep, synchronous pull: it recurses up through the upstreams to assemble a fresh set on demand rather than reading caches. This is the write-path fallback (see Consequences) — slower and able to hang on a misconfigured cycle, so it is used only when the cheap cached path is insufficient.

- **Worst-case propagation: `TTL × depth`** (each level may refresh just before its parent updates). With jitter the average is ~half that.
- This replaces synchronous recursive pull, which would fan out an RPC per query, risk hanging on a cycle, and require carrying a visited-path over the wire.

### Loop detection

At assembly time a server checks whether its own origin appears in any upstream's cached set; if so, there is a cycle and the server **dies fatally**. A cycle is a misconfiguration of what must be a DAG, not a runtime condition to route around — failing loud beats silently refusing one upstream and partitioning the graph. Because the check is local and the refresh is non-recursive, no over-the-wire path-vector is needed; a plain set suffices (any cycle is seen by every node on it).

### Relation routing

At server `S` handling relation `X–Y`:

1. If `X ∉ reachable(S)` or `Y ∉ reachable(S)` → **reject** (don't know both sides).
2. If some single upstream `U` has both `X, Y ∈ cache_of(U)` → **forward to `U`** (it descends from both and sits higher).
3. Otherwise the routes diverge here → **store at `S`**.

Case 3 is the normal termination, and it is a **positive, local** decision: both endpoints are reachable, they merely split across upstreams. It must **not** be treated as a failure or trigger a deep pull — otherwise every relation would deep-pull at its own join. Only case 1 (an endpoint reachable through *no* upstream) is a candidate for the `discover(cache: false)` fallback.

Forwarding climbs until the two paths split; that split point is the highest common descendant. Consequently **an edge takes the origin of the server where it lands**, not either endpoint's origin — this is the answer to "who owns a cross-origin edge." Diamonds in the DAG (an origin reachable via two upstreams) just offer a choice of `U`; edge dedup by `(from, to, kind)` handles the resulting double-mirroring.

### `Upstream` / `Core` shape

- `Upstream::discover(cache: bool)` — async. `cache: true` (default) fetches this upstream's published set into the local cache (shallow, single-flighted). `cache: false` performs the deep synchronous pull, recursing through upstreams to assemble a fresh set on demand.
- `Upstream::is_routable(origin)` — sync cache read.
- `Core::reachable_origins()` — `{self.origin} ∪ ⋃ upstream caches`; runs the cycle check and is what services discovery requests from descendants.
- A periodic refresh task drives `discover` across upstreams and republishes.

## Consequences

- **Loop safety is local and cheap.** Non-recursive refresh means nothing hangs; cycle detection is a one-line set check at assembly.
- **Clean withdrawal, no count-to-infinity.** Info flows strictly ancestor→descendant along an acyclic graph, so a node's stale advertisement can never echo back and re-inject a withdrawn origin. A removed origin drains from caches within `TTL × depth`. The acyclicity the loop check enforces is exactly what guarantees this.
- **Bounded staleness on the write path, but the deep pull stays rare.** `is_routable` can briefly say yes for an origin that's gone (post-withdrawal) or not-yet-learned (cold start). The cache is a *hint*, not authority — but the fallback is scoped narrowly to avoid paying for it on every relation:
  - **Case 3 (the join) trusts the cache, never deep-pulls.** Deciding "no single upstream covers both" off a stale cache can only place the edge *lower* than optimal — the storing server still descends from both, and `descendant ⊇ ancestor` still holds, so it is correct, merely under-shared. Verifying placement would mean a deep pull at every relation's join, so we don't.
  - **Case 1 (reject) is the only deep-pull trigger.** A false reject refuses a valid relation — user-visible breakage — so it is worth one `discover(cache: false)` to disambiguate before failing. It is rare: the originating leaf sees everything below it, and forwarding stops at the join before any endpoint can drop out, so case 1 only arises at the originating server on a cold/stale cache or a genuinely cross-partition relation.
- **No new information leak.** Advertising reachable origins to a descendant is strictly less than the data it already mirrors from that upstream, so discovery doesn't widen the access-control surface upstreams exist to provide.
- **One tunable knob.** Only `TTL` trades chatter against convergence; per-depth multiplication is the cost of the simple model.

## Future work

- **Convergence model.** Start with TTL-pull (eventually consistent). Push-based withdrawals would cut the `TTL × depth` window but add protocol complexity; deferred until scale demands it.
- **Cold-start warmup.** Optionally do one eager deep pull at boot to fill caches faster, then settle into shallow periodic refresh.
- **Best-path selection.** A plain set gives reachability only. If multiple routes to an origin ever need ranking, carry hop-distance or an ordered path (true path-vector).
- **Edge re-homing.** If topology changes — or if a stale cache stored an edge lower than its true join (see Consequences) — the optimal home moves but the edge stays put and stays under-shared. Do existing edges migrate to their join once caches warm, or stay where created? Current lean: stay put (edges aren't sonars/areas, so "can't move origin" needn't bind them) and dedup absorbs any re-propagation. Not yet decided.
