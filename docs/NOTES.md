# Sonar

## Data Model

### IDs

Sonar use a random ID notation that _looks_ similar to a hash: 64 bits of random data, represented as 16 hex digits. It assumed that an ID is globally unique. For simplicity, only the canonical ID of a resource is used.

### Sonars

The central noun of Sonar is the sonar i.e. a single task. Like in Radar, "everything is a Sonar."

Sonars are related to other sonars by
1. Parent/child (at most one parent)
2. Blocking/blocked by
3. Related to (bidirectional)

Sonars belong to exactly one area.

Sonars have a title and description.

Sonars have show/do/due dates. Scheduling logic is out-of-scope, so the only constraint is that show/do/due are in increasing time order.

Sonars are canonically identified by an ID.

Sonars have a state + substate:
- Open
-- Inactive (not working on it right now)
-- Active (working on it right now)
- Closed
-- Complete (completed the task)
-- Incomplete (for whatever reason, no longer needed)
- Archived

State/substate transitions are recorded into a sonar's history.

Sonars store created on/last updated on datetimes.

Sonars cannot be deleted.

### Area

An area is a hierarchical categorization scheme. Conceptually, a sonar is for something that can be completed and an area is for something that can't. For example, an area might be "homework" or "groceries" and a sonar might be "HW7" or "Thursday Dinner."

An area has a name.

Areas are related to other areas by a parent/child relationship (at most one parent)

Areas must have the same origin as their parent

Areas store created on/last updated on/archived on datetimes.

Areas are canonically identified by an ID.

Areas cannot be deleted.

### Saved Queries

Sonar supports rich queries which can be saved and executed server-side as saved queries.

A query can of course still be executed ad-hoc.

### Upstreams

Upstreams are primarily meant for access control. They seperate a single "logical" sonar system into a multiple, possibly shared, physical sonar systems. For example, you might want to integrate Sonar with your employer's ticket system or otherwise keep IP in Sonar. At the same time, you want Sonar to be accessible and shared with your family. You'd want all your Sonar clients on your work devices to also see home tasks, but you'd also want none of the clients accessing Sonar from outside the corporate network to see the work tasks. Moreover, your employer wants you to keep your server in-network to stay compliant, but that would make it impossible for your family to access the server. This demands multiple servers. Luckily, you only need synchronization to be "one way": tasks on the family server should appear on the work server, but not the other way around (of course, the underlying data flow is bidirectional). The upstream system powers this.

Each server mirrors tasks from some number of upstreams.

To disambiguate between sonars from different servers, each server carries an origin ID. Origin IDs are short strings. They must be globally unique.

Areas and Sonars cannot be moved between origins.

## Upstream Sync

Servers store a complete copy of all their upstreams, refreshed periodically OR when dirty. Modifications to off-server resources are forwarded, and that uptstream is marked dirty when that request is complete.
