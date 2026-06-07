# Edit Propagation
###### 2026-06-07 13:26 PDT

tl;dr — An edit is routed synchronously **up** the upstream chain to the resource's owning origin, the one server allowed to mutate it. The owner applies the edit authoritatively, advances `updated_on`, and returns the edited resource, which is applied **down** the same chain into every cache along the way. Each cache write is a conditional upsert — applied only if the incoming `updated_on` is strictly newer than the stored one — enforced atomically at the DB so a concurrent refresh can't clobber it. Because a resource is only ever mutated at its single owning origin, all of its timestamps come from one clock, making last-write-wins sound without any cross-node clock assumptions. Diamonds (a server mirroring one origin through two paths) need no special routing: the edit climbs one path, and a later stale refresh down the other is simply rejected as older.

## Context

Every resource has an owning origin; only that origin may mutate it, and descendants hold read-only mirrors. `Core::apply` already routes an edit to the local DB (if locally owned) or to the owning upstream via `Upstream::forward`, which returns the `EditOutcome` (the edited resource). What's left to pin down: how an edit reaches the owner across multiple hops, how the confirmed result gets back into the caches that mirror it, and how all of this stays correct under concurrent edits and refreshes.

The existing dirty/refresh mechanism (`docs/NOTES.md`) gives *eventual* convergence but neither read-your-writes nor a race-free cache update. This note defines the synchronous propagation path that sits alongside it.

## Solution

### Upward routing (synchronous)

For an edit on resource `R` owned by origin `O`, initiated at server `S`:

- If `O == S.origin`, apply locally — done.
- Otherwise pick an upstream `U` with `is_routable(O)` and call `U.forward(edit)`. The receiving server runs the same routing, so the edit climbs `S → … → O` hop by hop, synchronously.

`O` is the **serialization point**: it applies the edit, monotonically advances `updated_on`, and returns the edited resource as `EditOutcome`. Each hop forwards to exactly **one** upstream, so the edit reaches `O` exactly once even when multiple paths exist.

### Downward application & the monotonic guard

As the synchronous call stack unwinds (`O → … → S`), each server applies the returned resource to its own DB before returning to its caller. The upward path is by construction a chain of servers that all mirror `O`, so this updates exactly the caches that need it — no extra fan-out. Mirrors of `O` on *other* branches are not on this path; they converge later via the dirty/refresh mechanism (the forward marks the upstream dirty).

Every cache write — `put_sonar` / `put_area` — is a conditional upsert: overwrite only if `incoming.updated_on > stored.updated_on`, evaluated and committed **atomically in one DB statement** (compare-and-set). This is safe against a refresh racing the return path: whichever carries the newer version wins regardless of arrival order, and neither can read-modify-write over the other. Strict `>` means equal versions are not rewritten, so re-delivery is idempotent.

**Why last-write-wins is sound here.** LWW by wall-clock is normally unsafe under clock skew. It is sound in Sonar because a resource is mutated *only at its owning origin*, so every `updated_on` for a given resource is stamped by that one origin's clock and is strictly increasing (edits to one resource serialize at `O`). We never compare timestamps of resources from different origins, so cross-node skew never enters. This rests on the invariant that resources cannot move origins.

**No optimistic local apply.** `S` does not touch its cache until the confirmed resource returns. A failed edit (any hop errors) is therefore a clean no-op on every cache — the user sees an error and local state is unchanged. Partial propagation is impossible because caches are written only on the confirmed unwind.

### Diamonds

A diamond is a server `S` that mirrors origin `O` through two distinct upstream paths (e.g. `S→A→O` and `S→B→O`); `is_routable(O)` is true on both `A` and `B`.

- **Upward:** the router picks one upstream (deterministically, to avoid flapping). The edit climbs that single path to `O` once; the other path is unused. No double-apply going up.
- **Downward:** the return updates caches on the chosen path only (say `S` and `A`). The other path (`B`, and `S`'s mirror-of-`O`-via-`B`) is stale until `B` refreshes from `O`.
- **The race it creates:** `S` now holds `R` at version `v_new` (via `A`). On `S`'s next refresh of `B`, `B` may still serve `v_old`; applying it would clobber the fresh copy — except the monotonic guard rejects it (`v_old.updated_on < v_new.updated_on`). Once `B` catches up, its snapshot carries `v_new` and applying it is a no-op (equal timestamp).

So a diamond needs no special routing beyond "pick one path"; correctness falls out of the guard — the same guard that lets edge dedup tolerate double-mirroring in [origin-discovery.md](origin-discovery.md).

## Consequences

- **Read-your-writes on the initiating chain.** The synchronous return updates `S` and every server between `S` and `O` immediately, so the initiator sees its edit without waiting for a refresh cycle.
- **Monotonic, order-independent convergence.** With `O` as the single serialization point per resource and a strict-`>` guard, concurrent edits and out-of-order deliveries always settle on the highest `updated_on`. No anti-entropy reconciliation is needed beyond LWW.
- **Atomicity lives in the DB.** Correctness depends on the conditional upsert being one atomic statement; a read-then-write in application code would reintroduce the race. This is a hard requirement on `db.rs`, not a convenience.
- **Failure is clean.** Synchronous, no-optimistic-apply means a failed edit leaves all caches untouched.
- **Edits cost a full round-trip.** An edit is as slow as the round-trip to the owning origin (sum of hop latencies), unlike reads, which are local. Deep chains make edits proportionally slower.
- **Off-path branches lag.** Only the initiating chain updates synchronously; other mirrors converge at refresh cadence. This is intentional — synchronous fan-out to every mirror would couple unrelated branches.

## Future work

- **Edit batching / pipelining.** Each edit is an independent round-trip; batching edits bound for the same origin would amortize chain latency. Deferred.
- **Timestamp source.** Soundness assumes the owning origin advances `updated_on` strictly monotonically; a backwards clock could collide or invert two versions. A per-resource monotonic counter (or hybrid logical clock) at the owner would remove the wall-clock dependency. Deferred.
- **Cross-resource causality.** The guard orders versions *per resource*; it says nothing about ordering between resources (e.g. an edit vs. a relation change). Clients needing cross-resource causal consistency would require a separate mechanism.
- **Off-path push.** Other branches rely on dirty/refresh; if their lag becomes a problem, a targeted invalidation push could shorten it.
